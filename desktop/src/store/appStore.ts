import { create } from "zustand";
import { emptyServingDiagnostics, updateServingDiagnostics, type ServingDiagnostics } from "../lib/servingDiagnostics";
import type {
  CatalogEntry,
  Decision,
  DownloadSnapshot,
  ExitEvent,
  IonDefaults,
  LocalModel,
  PlatformInfo,
  Preset,
  ReadinessGap,
  ServerConfig,
  ServerPhase,
  ServerState,
  ServerStatus,
} from "../api/tauri";

export type Page = "home" | "doctor" | "settings";

const PAGES: readonly string[] = ["home", "doctor", "settings"];

export interface LogLine {
  server_id?: number;
  ts: number;
  stream: "stdout" | "stderr";
  message: string;
  /** The backend's number for the line (`LogEvent.seq`): `appendLog` places a line by it and
   *  drops one it already holds. */
  seq?: number;
}

/** A Start's refusal that is not transient, or a save's, as the top card shows it. `key` is the
 *  configuration, paths and Settings it answered. A Start's refusal (`fromStart`) is the card's
 *  newest answer until an answer for "top" checked after it arrives: `after` is the `checkedAt`
 *  of the answer the card held when the refusal came, and `at` when it came. */
export interface StartRefusal {
  key: string;
  decision: Decision;
  after: number | null;
  at: number;
  fromStart: boolean;
}

/** What the top card's last Start, switch, save, stop or action left to show. It lives in the store,
 *  so Home opened again after a page change shows it: the error (for the card row `rowId`), the
 *  refusal, and, once a switch stopped something, the configuration that ran before it, with the
 *  decision of the last try to start that configuration again. */
export interface StartOutcome {
  rowId: string | null;
  error: string | null;
  /** The server whose failed stop `error` tells of: the error goes once that server has ended. */
  stopOf?: number | null;
  refusal: StartRefusal | null;
  previous: { config: ServerConfig; presetId: string | null; decision: Decision | null } | null;
  /** The row it answers, when it came while the card showed another one: its refusal shows only there. */
  late?: string;
}

export const NO_START_OUTCOME: StartOutcome = { rowId: null, error: null, refusal: null, previous: null };

export interface DownloadState {
  request_id: string;
  repo_id: string;
  current_file: string;
  file_index: number;
  total_files: number;
  bytes_done: number;
  bytes_total: number;
  overall_bytes_done: number;
  overall_bytes_total: number;
  status: "downloading" | "finished" | "error" | "cancelled";
  stage: "preparing" | "transferring";
  already_present?: boolean;
  /** What to know about files ion left in the model folder, or about a picture file a cancel left out. */
  note?: string;
  /** The picture file it fetched or found, by its path in the repository. */
  picture_file?: string;
  error?: string;
  /** Read from get_download_state rather than started here (this window was reloaded during it):
   *  no download_model answer will end it, only its events or a later read. */
  adopted?: boolean;
  /** cancel_download was called for it, as get_download_state reported. */
  cancel_requested?: boolean;
}

/** What the UI shows: ion's own server phase, its auto-start job's server,
 *  or a server ion does not manage. */
export type ServerDisplay = ServerPhase | "autostart" | "external";

export function serverDisplay(server: ServerState, status: ServerStatus | null): ServerDisplay {
  if (server.phase !== "stopped") return server.phase;
  if (!status?.running) return "stopped";
  return status.autostart ? "autostart" : "external";
}

/** host:port with IPv6 literals bracketed, as the backend formats endpoints. */
export function formatEndpoint(host: string, port: number): string {
  const bare = host.replace(/^\[(.*)\]$/, "$1");
  return bare.includes(":") ? `[${bare}]:${port}` : `${bare}:${port}`;
}

const MAX_LOG_LINES = 500;

/** `logs` with `line` placed by its number after the last line numbered below it, keeping the
 *  last `MAX_LOG_LINES`. Two reader threads can send their lines in another order than the backend
 *  numbered them. A line without a number goes at the end. `logs` itself comes back when the line
 *  is already there, or when it is older than every line of a full log. */
function placeLogLine(logs: LogLine[], line: LogLine): LogLine[] {
  let at = logs.length;
  if (line.seq !== undefined) {
    for (let prev = logs[at - 1]?.seq; prev !== undefined && prev > line.seq; prev = logs[at - 1]?.seq) at--;
    if (at > 0 && logs[at - 1].seq === line.seq) return logs;
    if (at === 0 && logs.length >= MAX_LOG_LINES) return logs;
    // A line placed before later ones takes no later time than theirs, so times never run backwards.
    if (at < logs.length && line.ts > logs[at].ts) line = { ...line, ts: logs[at].ts };
  }
  const next = [...logs.slice(0, at), line, ...logs.slice(at)];
  return next.length > MAX_LOG_LINES ? next.slice(-MAX_LOG_LINES) : next;
}

const PHASE_ORDER: Record<ServerPhase, number> = {
  starting: 0,
  ready: 1,
  stopping: 2,
  stopped: 3,
};

/** Where a starting server's readiness checks are: each attempt's checks, then their end without an
 *  answer, in the order they happen. A start's first checks carry no `readiness`. */
function readinessRank(s: ServerState): number {
  return s.readiness ? s.readiness.attempt * 2 + (s.readiness.unknown ? 1 : 0) : 2;
}

/** Server ids only grow, a server's phases only move forward, and while it starts its readiness
 *  checks only move forward too, so an update older than what we hold is a late event from a
 *  previous server (or a stale resync) and is ignored. */
function isStale(next: ServerState, cur: ServerState): boolean {
  if (next.id !== cur.id) return next.id < cur.id;
  if (next.phase !== cur.phase) return PHASE_ORDER[next.phase] < PHASE_ORDER[cur.phase];
  return next.phase === "starting" && readinessRank(next) < readinessRank(cur);
}

/** Why ion no longer knows whether ion's own starting server is ready, or null: it is not starting,
 *  or its readiness checks are still under way. Such a server is not ready. */
export function readinessUnknown(server: ServerState): ReadinessGap | null {
  return server.phase === "starting" ? server.readiness?.unknown ?? null : null;
}

/** Whether server `id` has ended, as far as `server` tells: it is stopped, or a later one is known. */
export function serverEnded(server: ServerState, id: number): boolean {
  return server.id > id || (server.id === id && server.phase === "stopped");
}

interface AppState {
  // Platform (OS + inference engine), loaded once at startup. Until then the
  // app shows a neutral loading screen; if it fails, platformError says why
  // and the pages use neutral labels.
  platform: PlatformInfo | null;
  platformError: string | null;
  setPlatform: (platform: PlatformInfo) => void;
  setPlatformError: (error: string) => void;

  // Navigation. A page this build no longer has opens Home.
  page: Page;
  setPage: (page: Page) => void;

  // Port poll (HTTP probe); only spots servers ion does not manage
  serverStatus: ServerStatus | null;
  setServerStatus: (status: ServerStatus | null) => void;
  // Bumped by clearServerStatus: a poll begun before it is dropped.
  statusEpoch: number;
  clearServerStatus: () => void;

  // Managed server lifecycle (get_server_state + server://* events).
  // The apply functions return false for stale updates.
  server: ServerState;
  applyServerState: (state: ServerState) => boolean;
  applyServerExit: (evt: ExitEvent) => boolean;

  // Server config (what we intend to launch)
  serverConfig: ServerConfig;
  setServerConfig: (patch: Partial<ServerConfig>) => void;

  // Models list
  models: LocalModel[];
  setModels: (models: LocalModel[], revision: number) => boolean;
  // A path change invalidates responses that began against the old locations.
  pathsRevision: number;
  pathsBusy: boolean;
  setPathsBusy: (busy: boolean) => void;
  invalidatePathData: () => number;
  // A Settings save can change a launch decision, so it keys Home's checks.
  settingsRevision: number;
  bumpSettingsRevision: () => void;
  // Which Settings launch defaults hold ion's shipped value, shared by the pages that show it.
  ionDefaults: IonDefaults | null;
  setIonDefaults: (defaults: IonDefaults | null) => void;
  /** A Keep or Use ion default action is in flight; Settings saves wait for it. */
  ionDefaultBusy: boolean;
  setIonDefaultBusy: (busy: boolean) => void;

  // Catalog + HF auth
  catalog: CatalogEntry[];
  setCatalog: (catalog: CatalogEntry[]) => void;
  hfAuthed: boolean;
  setHfAuthed: (v: boolean) => void;

  // Download state (one active download at a time)
  download: DownloadState | null;
  setDownload: (d: DownloadState | null) => void;
  patchDownload: (requestId: string | null, patch: Partial<Omit<DownloadState, "request_id">>) => void;
  /** Show the running download get_download_state reported, unless this window shows another that is
   *  still running: a download started here keeps its place. The same download only takes the newer
   *  progress, and a result already shown is never reopened. */
  adoptDownload: (snapshot: DownloadSnapshot | null) => void;

  // Presets
  presets: Preset[];
  defaultPresetId: string | null;
  setPresetStore: (presets: Preset[], defaultId: string | null, revision: number) => boolean;

  // Logs (bounded circular buffer)
  logs: LogLine[];
  servingDiagnostics: ServingDiagnostics;
  /** The highest number a `server://log-cleared` covered: a line numbered up to it that arrives
   *  after the clear is dropped. */
  logClearedThrough: number;
  appendLog: (line: LogLine) => void;
  /** With `through`, a clear from the backend: lines numbered above it were recorded after the
   *  clear and stay. Without, every line goes (a reset). */
  clearLogs: (through?: number) => void;

  // Runtime flags. serverBusy: a start, stop or preset launch is in flight.
  serverBusy: boolean;
  setServerBusy: (v: boolean) => void;
  startOutcome: StartOutcome;
  patchStartOutcome: (patch: Partial<StartOutcome>) => void;
}

export const useAppStore = create<AppState>((set, get) => ({
  platform: null,
  platformError: null,
  setPlatform: (platform) => set({ platform, platformError: null }),
  setPlatformError: (platformError) => set({ platformError }),

  page: "home",
  setPage: (page) => set({ page: PAGES.includes(page) ? page : "home" }),

  serverStatus: null,
  setServerStatus: (serverStatus) => set({ serverStatus }),
  statusEpoch: 0,
  clearServerStatus: () => set((s) => ({ serverStatus: null, statusEpoch: s.statusEpoch + 1 })),

  server: { id: 0, phase: "stopped", config: null, pid: null, stop_error: null },
  applyServerState: (server) => {
    if (isStale(server, get().server)) return false;
    const reset = server.id !== get().server.id || server.phase === "stopped";
    set((s) => ({
      server,
      servingDiagnostics: reset ? emptyServingDiagnostics() : s.servingDiagnostics,
      ...(s.startOutcome.stopOf != null && serverEnded(server, s.startOutcome.stopOf)
        ? { startOutcome: { ...s.startOutcome, error: null, stopOf: null } } : {}),
    }));
    return true;
  },
  applyServerExit: (evt) =>
    get().applyServerState({
      id: evt.id,
      phase: "stopped",
      config: null,
      pid: null,
      stop_error: null,
      stop_reason: evt.stop_reason ?? null,
    }),

  serverConfig: {
    model_path: "",
    host: "127.0.0.1",
    port: 8080,
  },
  setServerConfig: (patch) =>
    set((s) => ({ serverConfig: { ...s.serverConfig, ...patch } })),

  models: [],
  setModels: (models, revision) => {
    if (revision !== get().pathsRevision) return false;
    set({ models });
    return true;
  },
  pathsRevision: 0,
  settingsRevision: 0,
  bumpSettingsRevision: () => set((s) => ({ settingsRevision: s.settingsRevision + 1 })),
  ionDefaults: null,
  setIonDefaults: (ionDefaults) => set({ ionDefaults }),
  ionDefaultBusy: false,
  setIonDefaultBusy: (ionDefaultBusy) => set({ ionDefaultBusy }),
  pathsBusy: false,
  setPathsBusy: (pathsBusy) => set({ pathsBusy }),
  invalidatePathData: () => {
    set((s) => ({
      pathsRevision: s.pathsRevision + 1,
      models: [],
      presets: [],
      defaultPresetId: null,
      serverConfig: { ...s.serverConfig, model_path: "" },
      // What the last Start left names configurations on the old paths.
      startOutcome: NO_START_OUTCOME,
    }));
    return get().pathsRevision;
  },

  catalog: [],
  setCatalog: (catalog) => set({ catalog }),
  hfAuthed: false,
  setHfAuthed: (hfAuthed) => set({ hfAuthed }),

  download: null,
  setDownload: (download) => set({ download }),
  patchDownload: (requestId, patch) =>
    set((s) => {
      if (!requestId || s.download?.request_id !== requestId) return s;
      // Delayed progress must not reopen a completed request. A matching
      // terminal IPC response may fill in the result after its event.
      if (s.download.status !== "downloading" && patch.status !== s.download.status) return s;
      return { download: {
        ...s.download,
        ...patch,
        ...(patch.status === "finished" || patch.status === "cancelled" ? { error: undefined } : {}),
      } };
    }),
  adoptDownload: (snapshot) =>
    set((s) => {
      if (!snapshot?.request_id) return s;
      const { kind: _kind, request_id, ...progress } = snapshot;
      if (s.download?.request_id === request_id) {
        if (s.download.status !== "downloading") return s;
        return { download: { ...s.download, ...progress, cancel_requested: s.download.cancel_requested || progress.cancel_requested } };
      }
      if (s.download?.status === "downloading") return s;
      return { download: { request_id, ...progress, status: "downloading", adopted: true } };
    }),

  presets: [],
  defaultPresetId: null,
  setPresetStore: (presets, defaultPresetId, revision) => {
    if (revision !== get().pathsRevision) return false;
    set({ presets, defaultPresetId });
    return true;
  },

  logs: [],
  servingDiagnostics: emptyServingDiagnostics(),
  appendLog: (line) =>
    set((s) => {
      // Preparation notes have `id` null and never provide measurements.
      // Readers can drain final errors after exit; retain the current engine's
      // output, but never accept output from a replaced generation.
      if (line.server_id !== undefined && line.server_id !== s.server.id) return s;
      // Recorded before a clear that reached this window first.
      if (line.seq !== undefined && line.seq <= s.logClearedThrough) return s;
      const logs = placeLogLine(s.logs, line);
      if (logs === s.logs) return s;
      return { logs, servingDiagnostics:
        line.server_id !== undefined && s.server.phase !== "stopped" && s.platform?.engine === "llamacpp"
          ? updateServingDiagnostics(s.servingDiagnostics, line.message, line.ts)
          : s.servingDiagnostics };
    }),
  logClearedThrough: 0,
  clearLogs: (through) =>
    set((s) => (through === undefined
      ? { logs: [], logClearedThrough: 0 }
      : { logs: s.logs.filter((l) => l.seq !== undefined && l.seq > through), logClearedThrough: Math.max(s.logClearedThrough, through) })),

  serverBusy: false,
  setServerBusy: (serverBusy) => set({ serverBusy }),
  startOutcome: NO_START_OUTCOME,
  // An error set without a server is no failed stop's, and an outcome set without `late` came in time.
  patchStartOutcome: (patch) => set((s) => {
    const { late, ...kept } = s.startOutcome;
    return { startOutcome: { ...kept, ...(late !== undefined && !("rowId" in patch) ? { late } : {}), ...("error" in patch ? { stopOf: null } : {}), ...patch } };
  }),
}));

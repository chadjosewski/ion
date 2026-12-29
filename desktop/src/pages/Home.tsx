import { useCallback, useEffect, useLayoutEffect, useRef, useState, type JSX } from "react";
import {
  api,
  type ControlGroup,
  type LocalModel,
  type PresetStore,
  type ServerConfig,
  type ServerState,
  type ServerStatus,
  type SignInServer,
} from "../api/tauri";
import { useLaunchPolicyFeatures } from "../components/IonDefaults";
import { LogPanel, panelOpen } from "../components/LogPanel";
import { DownloadPanel } from "../components/DownloadPanel";
import { useRecheckRevision } from "../components/useLaunchCheck";
import { DELETE_UNDER_WAY, ModelList, type DeleteConfirmation } from "../components/home/ModelList";
import { PORT_FIELD_ID, TopCardContainer, type ServerTab } from "../components/home/TopCard";
import { FullText } from "../components/ui/FullText";
import { Splitter } from "../components/ui/Splitter";
import { createCheckQueue, type CheckQueue } from "../lib/checkQueue";
import { errorText } from "../lib/errorText";
import { loadControls } from "../lib/extensionControls";
import { serverPanelMin as panelMin, type PanelNeed } from "../lib/layout";
import { useShortWindow } from "../lib/shortWindow";
import { homeRows, setupBadges, slotHasServer, switchTarget, topCard, type HomeRow, type TopCard } from "../lib/homeModel";
import { presetConfig, stableKey } from "../lib/launchPolicy";
import { serverRevision } from "../lib/recheck";
import { rowState, type CheckAnswer, type RowView } from "../lib/rowState";
import { NO_START_OUTCOME, serverDisplay, useAppStore, type StartOutcome } from "../store/appStore";

/** How often Home asks whether the sign-in task's server is the one running, while ion's own
 *  server slot is empty: the status poll's period. */
export const SIGN_IN_POLL_MS = 3000;

/** The most height the server panel may keep from the log under it on Home's left side, in a short
 *  window (`useShortWindow`): a budget, not a measurement. The log can be dragged higher when the
 *  panel's content needs less. The window's minimum height, 696, is 37 (status bar) + 24 (Home's
 *  padding) + this + 4 (the divider) + 32 (the log's title bar). Every part of the server panel has a
 *  greatest height that fits in it at the narrowest panel (560 px), with at least 12 px to spare for
 *  other platforms' fonts: one notice line above the tabs, and in Fit check one notice and one panel
 *  at a time (a decision, or one row of the launch policy controls), each with its texts held to a
 *  few lines and its lists paged. A new part of the panel must be bounded the same way; the number is
 *  not raised to fit it. */
export const TOP_ROW_MIN = 599;

/** The same budget in a taller window, where the panel has its usual spacing. A window is tall from
 *  978 px: 37 + 24 + this + 4 + 120 (a usable log). */
export const TOP_ROW_TALL = 793;

/** Where new launches listen until Settings has been read, or when it cannot be. */
const FALLBACK_DEFAULTS = { host: "127.0.0.1", port: 8080 };

const EMPTY_STORE: PresetStore = { presets: [], default_id: null, last_used: null };

/** What Home's queue checks: the top card's configuration first, as `"top"`, then, when a launch
 *  policy provider checks launches, every row whose model file is there. A running card has no
 *  configuration to check; a row on a missing or incomplete file shows that file's reason instead. */
export function queueEntries(card: TopCard, rows: HomeRow[], checksLaunches: boolean): { id: string; config: ServerConfig }[] {
  const top = cardConfig(card);
  const entries: { id: string; config: ServerConfig }[] = top ? [{ id: "top", config: top }] : [];
  if (checksLaunches) for (const row of rows) if (!row.model?.incomplete) entries.push({ id: row.id, config: row.config });
  return entries;
}

/** The configuration the top card edits: a selected row's, or the running row's once Home gave the
 *  running card one (`withRunningConfig`). */
function cardConfig(card: TopCard): ServerConfig | null {
  return card.kind === "config" ? card.config : card.kind === "running" ? card.config ?? null : null;
}

/** What the panel's unsaved changes are counted from (`unsavedChanges`): the saved configuration of
 *  the preset a card names, or for a model the configuration the card came with. */
export function savedBaseline(card: TopCard, rows: HomeRow[]): ServerConfig | null {
  const config = cardConfig(card);
  if (config === null || card.kind === "empty" || card.rowId === null || !card.rowId.startsWith("setup:")) return config;
  return rows.find((r) => r.id === card.rowId)?.config ?? config;
}

/** The row whose configuration the top card edits, or null when it edits none. */
export function cardRow(card: TopCard): string | null {
  return cardConfig(card) !== null && card.kind !== "empty" ? card.rowId : null;
}

/** The running card with its row's configuration and preset name, so its tabs can edit them; any
 *  other card as it is. A running server Home matched to no row keeps Live only. */
export function withRunningConfig(card: TopCard, rows: HomeRow[]): TopCard {
  if (card.kind !== "running" || card.rowId === null) return card;
  const row = rows.find((r) => r.id === card.rowId);
  return row ? { ...card, config: row.config, setupName: row.preset?.name ?? null } : card;
}

/** Where a click takes the panel: a row, or back to the running server (`id` null). */
export interface Leave { id: string | null }

/** Whether a click to `to` waits on the panel's unsaved changes: they are on the row the panel
 *  shows, and the click leaves that row. */
export function leaveWaits(to: Leave, shownRow: string | null, unsaved: { rowId: string; changes: string[] } | null): boolean {
  return shownRow !== null && to.id !== shownRow && unsaved !== null && unsaved.rowId === shownRow && unsaved.changes.length > 0;
}

/** What the server panel holds: the selected row's content, or the download form + Download opened. */
export type PanelMode = "row" | "download";

/** What the server panel shows: the download form while it is open, unless the panel asks about
 *  something (`asks`: a delete's confirmation, a click waiting on unsaved changes, a question of the
 *  row's own such as the bind confirmation), which shows over it. */
export function shownPanel(mode: PanelMode, asks: boolean): PanelMode {
  return asks ? "row" : mode;
}

/** Whether Home's checks are previews of a switch: only while a server Home can switch from runs. */
export function previewing(server: ServerState, signIn: SignInServer | null): boolean {
  return switchTarget(server, signIn) !== null;
}

/** The sign-in task's server as Home keeps it: none while ion's own slot holds a server, which is
 *  the one a switch replaces. */
export function signInShown(server: ServerState, answer: SignInServer | null): SignInServer | null {
  return slotHasServer(server) ? null : answer;
}

/** The entries checked again when the window regains focus: those showing a setup problem, such
 *  as a port another program held, which can clear while the window is away. Rows are checked only
 *  when a provider checks launches. */
export function focusRechecks(
  answer: (id: string) => CheckAnswer | null,
  rows: HomeRow[],
  topKind: RowView["kind"] | null,
  opts: { checksLaunches: boolean; revision: string; now: number },
): string[] {
  const ids = topKind === "setup" ? ["top"] : [];
  if (opts.checksLaunches) {
    for (const row of rows) if (rowState(answer(row.id), opts).kind === "setup") ids.push(row.id);
  }
  return ids;
}

/** The trigger revision of Home's checks: the providers' recheck key, the hardware and ion's own
 *  server (`recheck`), a paths save, a Settings save, saved preset contents and the running server Home sees. */
export function homeRevision(recheck: string, pathsRevision: number, settingsRevision: number, server: string, presets: PresetStore["presets"] = []): string {
  return stableKey([recheck, pathsRevision, settingsRevision, server, presets]);
}

/** The running server as Home sees it: ion's own, the auto-start job's or another one on the
 *  polled port, and the sign-in task's server ion recognises, with its creation time, so one that
 *  restarts on the same endpoint counts as a change. */
export function serverKey(server: ServerState, status: ServerStatus | null, signIn: SignInServer | null): string {
  return JSON.stringify([serverDisplay(server, status), signIn ? [signIn.endpoint, signIn.since] : null]);
}

/** The selection once ion's server state moves from `prev` to `next`: cleared when a new server
 *  is under way, so the card shows it running; kept otherwise. A row other than `startedOn`, the one
 *  the card showed as the last Start began, was chosen since then and stays. */
export function selectionAfter(prev: ServerState, next: ServerState, selected: string | null, startedOn: string | null = selected): string | null {
  return next.id !== prev.id && next.phase !== "stopped" && selected === startedOn ? null : selected;
}

/** The row Home selects when it opens: the row of a Start that left an error, a refusal or the
 *  previous configuration to show, so the card shows that row again; else none. */
export function restoredSelection(outcome: StartOutcome): string | null {
  const shows = outcome.error !== null || outcome.refusal !== null || outcome.previous !== null;
  return shows && outcome.rowId !== null && outcome.rowId !== "running" && outcome.rowId !== "empty" ? outcome.rowId : null;
}

/** What the top card's last Start left once the user selects the row `rowId` (the running card's
 *  is "running"): selecting another row than the Start's clears it, so the card shows no refusal,
 *  error or offer from that Start, and Home opened again does not select the Start's row. */
export function outcomeAfterSelect(outcome: StartOutcome, rowId: string): StartOutcome {
  const shows = outcome.error !== null || outcome.refusal !== null || outcome.previous !== null;
  return shows && outcome.rowId !== rowId ? NO_START_OUTCOME : outcome;
}

/** Clears what the top card's last Start left when `rowId` is another row than the Start's. */
function selectRowOutcome(rowId: string): void {
  const st = useAppStore.getState();
  const next = outcomeAfterSelect(st.startOutcome, rowId);
  if (next !== st.startOutcome) st.patchStartOutcome(next);
}

/** The view the model list's setup banner compares with: the top card's check, when it holds a
 *  configuration. */
function topViewOf(card: TopCard, queue: CheckQueue, checksLaunches: boolean): RowView | null {
  if (card.kind !== "config") return null;
  return rowState(queue.answer("top"), { checksLaunches, revision: queue.revision(), now: Date.now(), pending: queue.pending("top") });
}

/** Home: the hardware line, the top card with what Start launches (or what runs), the model list
 *  with its setups and the server log. Every row is checked in the background, one launch at a
 *  time, through one check queue. */
export function Home(): JSX.Element {
  const server = useAppStore((s) => s.server);
  const status = useAppStore((s) => s.serverStatus);
  const models = useAppStore((s) => s.models);
  const logs = useAppStore((s) => s.logs);
  const download = useAppStore((s) => s.download);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const settingsRevision = useAppStore((s) => s.settingsRevision);
  const posix = useAppStore((s) => s.platform?.os) !== "windows";
  const setModels = useAppStore((s) => s.setModels);
  const setPresetStore = useAppStore((s) => s.setPresetStore);
  const setServerConfig = useAppStore((s) => s.setServerConfig);
  const setCatalog = useAppStore((s) => s.setCatalog);
  const setHfAuthed = useAppStore((s) => s.setHfAuthed);
  const serverBusy = useAppStore((s) => s.serverBusy);
  const features = useLaunchPolicyFeatures();
  const checksLaunches = features?.checks_launches === true;

  // One queue for Home's whole life. A queue cannot be restarted once stopped, so it is made in
  // the effect that stops it.
  const [queue, setQueue] = useState<CheckQueue | null>(null);
  useEffect(() => {
    const made = createCheckQueue({ check: (config, replacing) => api.checkLaunch(config, replacing) }, Date.now, "top");
    setQueue(made);
    return () => made.stop();
  }, []);
  // The banner and the focus recheck read the top card's answer: render again on each change.
  const [, setTick] = useState(0);
  useEffect(() => (queue ? queue.subscribe(() => setTick((n) => n + 1)) : undefined), [queue]);

  // Models, saved setups and the Settings defaults new launches listen on.
  const [store, setStore] = useState<PresetStore>(EMPTY_STORE);
  const [incomplete, setIncomplete] = useState<LocalModel[]>([]);
  const [defaults, setDefaults] = useState<{ host: string; port: number } | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [defaultsError, setDefaultsError] = useState<string | null>(null);
  const [catalogError, setCatalogError] = useState<string | null>(null);
  const loadRequest = useRef(0);

  /** Reads the models and the preset store again. An answer for older paths, or overtaken by a
   *  newer read, is dropped. Resolves to the preset store read, once Home holds it. */
  const reload = useCallback(async (): Promise<PresetStore | null> => {
    const st = useAppStore.getState();
    if (st.pathsBusy) return null;
    const revision = st.pathsRevision;
    const request = ++loadRequest.current;
    const [all, presets] = await Promise.allSettled([api.listAllModels(), api.listPresets()]);
    const latest = useAppStore.getState();
    if (request !== loadRequest.current || revision !== latest.pathsRevision || latest.pathsBusy) return null;
    const errors: string[] = [];
    if (all.status === "fulfilled") {
      // The store keeps loadable models only; incomplete ones are listed so they can be deleted.
      if (setModels(all.value.filter((m) => !m.incomplete), revision)) setIncomplete(all.value.filter((m) => m.incomplete));
    } else {
      errors.push(`ion could not list the models. ${errorText(all.reason, "Check the models folder in Settings.")}`);
    }
    let read: PresetStore | null = null;
    if (presets.status === "fulfilled") {
      const next = { ...presets.value, last_used: presets.value.last_used ?? null };
      if (setPresetStore(next.presets, next.default_id, revision)) {
        setStore(next);
        read = next;
      }
    } else {
      errors.push(`ion could not read the saved setups. ${errorText(presets.reason, "Check the presets file in Settings.")}`);
    }
    setLoadError(errors.length > 0 ? errors.join(" ") : null);
    setLoaded(true);
    return read;
  }, [setModels, setPresetStore]);

  // A paths save empties what was read from the old locations; Home reads them again once the
  // paths operation is over.
  useEffect(() => {
    setStore(EMPTY_STORE);
    setIncomplete([]);
  }, [pathsRevision]);
  useEffect(() => {
    void reload();
    return () => { loadRequest.current += 1; };
  }, [pathsRevision, pathsBusy, reload]);

  // Home stays mounted while another page shows; Settings can change the presets, the paths or the
  // auto-start task meanwhile, so Home reads its models, presets and the sign-in server again when it
  // shows again. The selection and the panel's edits stay.
  const page = useAppStore((s) => s.page);
  const pageShown = useRef(page);
  const readSignInRef = useRef<() => Promise<void>>(async () => {});
  useEffect(() => {
    if (page === "home" && pageShown.current !== "home") {
      void reload();
      void readSignInRef.current();
    }
    pageShown.current = page;
  }, [page, reload]);

  // A finished, failed or cancelled download can leave a new or incomplete model; a download that
  // starts marks the incomplete model it writes, whose Delete then waits.
  useEffect(() => {
    if (download?.status === "downloading" || download?.status === "finished" || download?.status === "error" || download?.status === "cancelled") void reload();
  }, [download?.status, reload]);

  // Settings give the host and port a model row launches on.
  useEffect(() => {
    let current = true;
    api.getSettings()
      .then((settings) => {
        if (!current) return;
        setDefaults({ host: settings.default_host, port: settings.default_port });
        setDefaultsError(null);
      })
      .catch((e) => {
        if (!current) return;
        setDefaults((known) => known ?? FALLBACK_DEFAULTS);
        setDefaultsError(`Default server address unavailable. ${errorText(e, "Check the address in Options before starting.")}`);
      });
    return () => { current = false; };
  }, [settingsRevision, pathsRevision]);

  // The download form's recommended models and token state, read again after a Settings save.
  useEffect(() => {
    let current = true;
    Promise.allSettled([api.listModelCatalog(), api.checkHfAuth()]).then(([catalog, authed]) => {
      if (!current) return;
      const errors: string[] = [];
      if (catalog.status === "fulfilled") setCatalog(catalog.value);
      else errors.push(`ion could not load the model catalog. ${errorText(catalog.reason, "Try again later.")}`);
      if (authed.status === "fulfilled") setHfAuthed(authed.value);
      else errors.push(`Hugging Face token status could not be read. ${errorText(authed.reason, "Check the token in Settings.")}`);
      setCatalogError(errors.length > 0 ? errors.join(" ") : null);
    });
    return () => { current = false; };
  }, [settingsRevision, setCatalog, setHfAuthed]);

  // The launch policy providers' controls, listed once: the Options fields and the setup badges.
  const [groups, setGroups] = useState<ControlGroup[]>([]);
  useEffect(() => {
    let current = true;
    loadControls("launch").then((next) => { if (current) setGroups(next); });
    return () => { current = false; };
  }, []);

  // The sign-in task's server ion recognises: read when Home opens, every SIGN_IN_POLL_MS while
  // ion's own slot is empty, after a server starts or stops, and when the top card asks. The next
  // poll waits for the previous answer, so a slow scheduler never stacks reads; an answer
  // overtaken by a newer read is dropped.
  const [signIn, setSignIn] = useState<SignInServer | null>(null);
  const signInRequest = useRef(0);
  const readSignIn = useCallback(async () => {
    const request = ++signInRequest.current;
    let answer: SignInServer | null = null;
    try {
      answer = await api.signInServer();
    } catch {
      // An unreadable sign-in record leaves its ownership unknown. Polling retries, and
      // the backend still checks server ownership and admission before acting.
    }
    if (request !== signInRequest.current) return;
    setSignIn(signInShown(useAppStore.getState().server, answer));
  }, []);
  readSignInRef.current = readSignIn;
  const slotBusy = slotHasServer(server);
  const ownServer = serverRevision(server);
  useEffect(() => {
    if (slotBusy) {
      signInRequest.current += 1;
      setSignIn(null);
      return;
    }
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const poll = async () => {
      await readSignIn();
      if (!cancelled) timer = setTimeout(() => void poll(), SIGN_IN_POLL_MS);
    };
    void poll();
    return () => {
      cancelled = true;
      signInRequest.current += 1;
      if (timer !== null) clearTimeout(timer);
    };
  }, [slotBusy, ownServer, readSignIn]);

  // The selection, and an Options edit the top card passed on for the row it holds.
  // A Home opened again while the top card's last Start left something to show (an error, a
  // refusal, the previous configuration offered back) selects that Start's row again.
  const [selected, setSelected] = useState<string | null>(() => restoredSelection(useAppStore.getState().startOutcome));
  const [edited, setEdited] = useState<{ rowId: string; config: ServerConfig } | null>(null);
  // The unsaved changes the top card reports for the row it shows, and a click waiting on them.
  const [unsaved, setUnsaved] = useState<{ rowId: string; changes: string[] } | null>(null);
  const unsavedRef = useRef(unsaved);
  unsavedRef.current = unsaved;
  const [pendingSelect, setPendingSelect] = useState<(Leave & { from: string }) | null>(null);
  const pendingRef = useRef(pendingSelect);
  pendingRef.current = pendingSelect;
  const panelBox = useRef<HTMLDivElement>(null);
  // The delete the models pane asks the server panel to confirm, and a row menu's Set as auto-start
  // default for the panel to run once it shows that row.
  const [deletion, setDeletion] = useState<DeleteConfirmation | null>(null);
  const [defaultRequest, setDefaultRequest] = useState<{ rowId: string; n: number } | null>(null);
  // What the server panel holds: the download form once + Download opens it, until its Close or a row is chosen.
  const [chosenPanel, setPanelMode] = useState<PanelMode>("row");
  // The row's content asks a question of its own (the bind confirmation): it shows over the form.
  const [cardAsks, setCardAsks] = useState(false);
  // The log panel's own toggle, given back to the panel when a new server is under way, so the
  // panel opens by itself as a start begins.
  const [userOpen, setUserOpen] = useState<boolean | null>(null);
  const previousServer = useRef(server);
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  // The row the card showed as the Start or Stop under way, or the last one, began.
  const startedOn = useRef<string | null | undefined>(undefined);
  useLayoutEffect(() => {
    const prev = previousServer.current;
    previousServer.current = server;
    if (server.id !== prev.id && server.phase !== "stopped") setUserOpen(null);
    // The panel's edits stay: a start launched what the panel showed, and the running card of the
    // same row keeps them listed until they are saved or discarded. Edits for another row never show.
    const next = selectionAfter(prev, server, selectedRef.current, startedOn.current);
    if (next !== selectedRef.current) setSelected(next);
  }, [server]);
  const selectionPaths = useRef(pathsRevision);
  useEffect(() => {
    if (selectionPaths.current === pathsRevision) return;
    selectionPaths.current = pathsRevision;
    setSelected(null);
    setEdited(null);
  }, [pathsRevision]);

  const rows = loaded && defaults !== null ? homeRows(models, store, defaults) : [];
  // Use another port: while a server ion does not manage holds the port, the card shows what it
  // would show without that server (the last used configuration, the auto-start default or the
  // first model), as that card.
  const external = serverDisplay(server, status) === "external";
  // Kept while Port is edited, even when the poll, which follows the card's port, stops seeing that
  // server; a row choice, Back or a start ends it.
  const [anotherPort, setAnotherPort] = useState(false);
  const cardStatus = anotherPort && external ? null : status;
  const shown = withRunningConfig(topCard(rows, store, server, cardStatus, selected, signIn, false, posix), rows);
  const card: TopCard = (shown.kind === "config" || shown.kind === "running") && cardConfig(shown) !== null && edited?.rowId === shown.rowId
    ? { ...shown, config: edited.config } : shown;
  const shownRow = cardRow(card);
  // What the unsaved changes are counted from: on a card that names a preset, that preset's saved
  // configuration, so Save to "name" writes exactly what the list names (a Last used card's launch
  // that differs from its preset is listed too); on a model's card, what the card arrived with.
  const savedConfig = savedBaseline(shown, rows);
  const target = switchTarget(server, signIn);
  const signInPreset = signIn ? store.presets.find((p) => p.id === signIn.preset_id) : undefined;
  const signInConfig = signInPreset ? presetConfig(signInPreset) : null;
  // The running server's row: the running card's, or, under a switch candidate, the one the
  // running card would show.
  const running = card.kind === "running" ? card : topCard(rows, store, server, status, null, signIn);
  const runningRowId = running.kind === "running" ? running.rowId : null;

  // The server panel's open tab, kept per card: a new card (another row, or the card turning into
  // the running server) opens on Basics, or on Live for the running server.
  const panel = card.kind === "running" ? `running:${card.rowId ?? ""}` : card.kind === "config" ? `config:${card.rowId}` : "empty";
  const [panelTab, setPanelTab] = useState<{ panel: string; tab: ServerTab } | null>(null);
  const [panelNeed, setPanelNeed] = useState<PanelNeed | null>(null);
  const onNeed = useCallback((need: PanelNeed | null) => setPanelNeed((known) =>
    (known !== null && need !== null && known.open === need.open && known.runtime === need.runtime ? known : need)), []);
  // The download form's own, kept apart: the row's content stays mounted under it.
  const [formNeed, setFormNeed] = useState<number | null>(null);
  const onFormNeed = useCallback((need: PanelNeed | null) => setFormNeed(need?.open ?? null), []);
  const tab: ServerTab = panelTab?.panel === panel ? panelTab.tab : card.kind === "running" ? "live" : "basics";

  // Use another port opens that card on Basics and focuses Port once it shows. Without a model to
  // start there is no such card, and no Use another port.
  const portCard = card.kind === "running" && card.owner === "external" ? topCard(rows, store, server, null, selected, signIn, false, posix) : null;
  const portRow = portCard?.kind === "config" ? portCard.rowId : null;
  const [portFocus, setPortFocus] = useState<string | null>(null);
  const onAnotherPort = portRow === null ? undefined : () => {
    setPanelTab({ panel: `config:${portRow}`, tab: "basics" });
    setPortFocus(portRow);
    setAnotherPort(true);
  };
  const portShown = portFocus !== null && card.kind === "config" && card.rowId === portFocus;
  useEffect(() => {
    if (!portShown) return;
    document.getElementById(PORT_FIELD_ID)?.focus();
    setPortFocus(null);
  }, [portShown]);

  // The queue's revision moves with every recheck trigger; rows are previews of a switch while a
  // server Home can switch from runs. The revision goes first, so the first checks use it.
  const recheck = useRecheckRevision(true);
  const revision = homeRevision(recheck, pathsRevision, settingsRevision, serverKey(server, status, signIn), store.presets);
  const replacing = previewing(server, signIn);
  // From a Start click until the server has started or the start has failed (and during a stop),
  // the queue starts no new check. The flag is the store's, so a Home opened again meanwhile holds
  // its new queue too.
  useLayoutEffect(() => {
    queue?.hold(serverBusy);
  }, [queue, serverBusy]);
  useLayoutEffect(() => {
    if (serverBusy) startedOn.current = cardRow(cardRef.current);
  }, [serverBusy]);
  useLayoutEffect(() => {
    queue?.setRevision(revision, replacing);
  }, [queue, revision, replacing]);

  // The top card's entry changes before the screen shows the new card, so no answer for the
  // previous configuration is ever painted beside it.
  const entries = queueEntries(card, rows, checksLaunches);
  const entriesKey = stableKey(entries);
  const entriesRef = useRef(entries);
  entriesRef.current = entries;
  useLayoutEffect(() => {
    queue?.setConfigs(entriesRef.current);
  }, [queue, entriesKey]);

  // App's port poll follows the configuration Start would launch, as it followed the launch form.
  const cardConfigKey = card.kind === "config" ? stableKey(card.config) : "";
  const cardRef = useRef(card);
  cardRef.current = card;
  useEffect(() => {
    const current = cardRef.current;
    if (current.kind === "config") setServerConfig({ advanced: null, ...current.config });
  }, [cardConfigKey, setServerConfig]);

  const topView = queue ? topViewOf(card, queue, checksLaunches) : null;
  const topViewRef = useRef(topView);
  topViewRef.current = topView;
  const rowsRef = useRef(rows);
  rowsRef.current = rows;
  const checksRef = useRef(checksLaunches);
  checksRef.current = checksLaunches;
  // A setup problem, such as a port another program holds, can clear while the window is away.
  useEffect(() => {
    if (!queue) return;
    const onFocus = () => {
      const ids = focusRechecks(queue.answer, rowsRef.current, topViewRef.current?.kind ?? null,
        { checksLaunches: checksRef.current, revision: queue.revision(), now: Date.now() });
      for (const id of ids) queue.recheck(id);
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [queue]);

  const onConfigChange = (config: ServerConfig) => {
    const current = cardRef.current;
    if ((current.kind !== "config" && current.kind !== "running") || cardConfig(current) === null || current.rowId === null || queue === null) return;
    queue.setConfigs(queueEntries({ ...current, config }, rowsRef.current, checksLaunches));
    setEdited({ rowId: current.rowId, config });
  };
  const selectRow = (id: string) => {
    selectRowOutcome(id);
    setAnotherPort(false);
    setPortFocus(null);
    if (cardRow(cardRef.current) !== id) setEdited(null);
    setSelected(id);
  };
  const clearSelection = () => {
    selectRowOutcome("running");
    setAnotherPort(false);
    setPortFocus(null);
    setSelected(null);
    setEdited(null);
  };
  /** After a start the card shows the server running: the selection clears, and the panel's edits,
   *  which the start launched, stay listed against the running row's preset. */
  const afterStart = () => {
    selectRowOutcome("running");
    setSelected(null);
    setAnotherPort(false);
  };
  const go = (to: Leave) => {
    setPendingSelect(null);
    if (to.id === null) clearSelection();
    else selectRow(to.id);
  };
  // A click that would drop unsaved changes waits for the panel's Save, Discard or Cancel; nothing
  // changes before that, not even what the last Start left.
  const leave = (to: Leave) => {
    setPanelMode("row");
    const from = cardRow(cardRef.current);
    if (leaveWaits(to, from, unsavedRef.current)) setPendingSelect({ ...to, from: from! });
    else go(to);
  };
  const onSelect = (id: string) => leave({ id });
  const onClearSelection = () => leave({ id: null });
  // Set as auto-start default from a row's menu selects the row, then the panel sets it; a selection
  // that waits on unsaved changes asks about them first, and sets nothing.
  const onSetDefault = (id: string) => {
    const to = { id };
    const waits = leaveWaits(to, cardRow(cardRef.current), unsavedRef.current);
    leave(to);
    if (!waits) setDefaultRequest((r) => ({ rowId: id, n: (r?.n ?? 0) + 1 }));
  };
  // A preset just made from the panel's configuration is selected once Home holds it, on the tab
  // the panel showed: the edits now live there, so nothing is left unsaved. A row other than `from`,
  // the one the save was made on, shown once the preset is saved or once it is read back stays, and so
  // does the panel when a click waits at either moment: it goes to its own row.
  const onCreated = (id: string, from: string) => {
    const shownTab = tab;
    const elsewhere = () => cardRow(cardRef.current) !== from || pendingRef.current !== null;
    const left = elsewhere();
    void reload().then((read) => {
      if (left || !read?.presets.some((p) => p.id === id) || elsewhere()) return;
      go({ id: `setup:${id}` });
      setPanelTab({ panel: `config:setup:${id}`, tab: shownTab });
    });
  };

  /** The waiting click goes on by itself, its edits saved. The panel is made anew for the clicked row,
   *  so keyboard focus in it (on the question, as a rule) goes to that row. */
  const onEditsSaved = () => {
    const to = pendingRef.current;
    if (!to) return;
    const focused = panelBox.current?.contains(document.activeElement) === true;
    go(to);
    if (!focused || to.id === null) return;
    const row = [...document.querySelectorAll<HTMLElement>("[data-row-id]")].find((el) => el.dataset.rowId === to.id);
    row?.querySelector<HTMLButtonElement>("button[aria-pressed]")?.focus();
  };

  // A waiting click shows only while the row it waits on is shown and still has unsaved changes.
  const unsavedShown = unsaved !== null && unsaved.rowId === shownRow && unsaved.changes.length > 0;
  const pendingShown = pendingSelect !== null && pendingSelect.from === shownRow && unsavedShown;
  useEffect(() => { if (pendingSelect !== null && !pendingShown) setPendingSelect(null); }, [pendingSelect, pendingShown]);
  const panelAsks = deletion !== null || pendingShown || cardAsks;
  const panelMode = shownPanel(chosenPanel, panelAsks);
  const downloadPreparing = download?.status === "downloading" && download.stage === "preparing";
  // + Download toggles the form. While the panel asks something (a delete, a click waiting on
  // unsaved changes, the bind confirmation) it is disabled and says why: the question is answered
  // first, and no form opens later on its own.
  const toggleDownload = () => {
    if (panelAsks) return;
    setPanelMode(panelMode === "download" ? "row" : "download");
  };
  // Why it waits: a delete under way asks nothing, so it says to wait; a question shown with it
  // (bind, unsaved) still says to answer.
  const downloadWait = !panelAsks ? null
    : deletion?.step === "deleting" && !pendingShown && !cardAsks ? DELETE_UNDER_WAY
    : "Answer the question in the server panel first.";

  const autostart = serverDisplay(server, status) === "autostart" || signIn !== null;
  const logOpen = panelOpen(server, logs.length, userOpen, autostart);
  const short = useShortWindow();
  // The height the server panel and the log share. Hidden under another page it reads 0: what it last was stands.
  const panes = useRef<HTMLDivElement>(null);
  const [panesHeight, setPanesHeight] = useState<number | null>(null);
  useLayoutEffect(() => {
    const el = panes.current;
    if (!el) return;
    const measure = () => {
      const { height } = el.getBoundingClientRect();
      if (height > 0) setPanesHeight(height);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  // The log may come up to the bottom of the server panel's content (`panelMin`), less the divider,
  // and never asks for more than the window's minimum holds.
  const need = panelMode !== "download" ? panelNeed : formNeed === null ? null : { open: formNeed, runtime: formNeed };
  const serverPanelMin = panelMin(need,
    panesHeight === null ? null : panesHeight - (logOpen ? 4 : 1), short ? TOP_ROW_MIN : TOP_ROW_TALL);
  const totalBytes = [...models, ...incomplete].reduce((sum, m) => sum + m.size_bytes, 0);
  const shownError = [loadError, defaultsError, catalogError].filter(Boolean).join(" ");

  // Two lines at most, whole on focus: the server panel under it keeps its least height. In a short
  // window, where that panel needs all the height, it stands over Your models, whose list scrolls.
  const errorBanner = shownError && (
    <div role="alert" className="shrink-0 bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3">
      <FullText lines={2} text={shownError} />
    </div>
  );
  const listReady = queue !== null && loaded && defaults !== null;

  return (
    <div className="flex h-full min-h-0 w-full min-w-0 flex-1 flex-col gap-3 px-4 py-3">
      {!short && errorBanner}
      <div ref={panes} className="min-h-0 flex-1">
        {/* The server panel over the log on the left; Your models the full height on the right. The log
            stays mounted while the models and presets are read. */}
        <Splitter id="home-main" direction="row" defaultSize={1100} minA={560} minB={300}>
          <Splitter id="home-log" direction="column" fixed="b" defaultSize={260} minA={serverPanelMin} minB={32} collapsedB={!logOpen}>
            {queue === null || !loaded || defaults === null ? (
              <p className="text-xs text-zinc-500">Loading…</p>
            ) : (
              <div className="h-full min-h-0 min-w-0 overflow-hidden pr-2">
                {/* The form stays mounted, hidden, while the panel asks something over it: its typed
                    repo, quant filter and whole-repo confirmation keep. Close or a row chosen ends it,
                    once the download it started is past preparing: the size check may still ask for
                    the whole repo's confirmation, which shows the form again. */}
                {(chosenPanel === "download" || downloadPreparing) && (
                  <div hidden={panelMode !== "download"} className="h-full min-h-0">
                    <DownloadPanel onClose={() => setPanelMode("row")} onAsk={() => setPanelMode("download")} onNeed={onFormNeed} />
                  </div>
                )}
                {/* The row's content stays mounted under the form: its drafts and a Start under way keep. */}
                <div hidden={panelMode === "download"} ref={panelBox} className="h-full min-h-0">
                  <TopCardContainer
                    card={card}
                    queue={queue}
                    groups={groups}
                    signIn={signIn}
                    signInConfig={signInConfig}
                    onConfigChange={onConfigChange}
                    onSaved={() => void reload()}
                    onCreated={onCreated}
                    onClearSelection={afterStart}
                    onBack={onClearSelection}
                    onAnotherPort={onAnotherPort}
                    saved={savedConfig}
                    onUnsaved={(rowId, changes) => setUnsaved({ rowId, changes })}
                    leaving={pendingShown ? {
                      onProceed: () => { const to = pendingRef.current; if (to) go(to); },
                      onCancel: () => setPendingSelect(null),
                      onEditsSaved,
                    } : null}
                    onServersChanged={() => void readSignIn()}
                    deletion={deletion}
                    onAsking={setCardAsks}
                    setDefault={defaultRequest}
                    tab={tab}
                    onTab={(next) => setPanelTab({ panel, tab: next })}
                    onNeed={onNeed}
                    menu={[]}
                  />
                </div>
              </div>
            )}
            <div className="h-full min-h-0 min-w-0 overflow-hidden pr-2">
              <LogPanel collapsed={!logOpen} onToggle={() => setUserOpen(!logOpen)} onPopOut={api.openLogWindow} autostart={autostart} shown={page === "home"} />
            </div>
          </Splitter>
          {(listReady || (short && errorBanner)) && (
            <div className="flex h-full min-h-0 min-w-0 flex-col gap-3 overflow-hidden pl-2">
              {short && errorBanner}
              {listReady && (
                <div className="min-h-0 flex-1">
                  <ModelList
                    rows={rows}
                    queue={queue}
                    checksLaunches={checksLaunches}
                    selected={card.kind === "config" ? card.rowId : null}
                    unsaved={shownRow !== null && shownRow.startsWith("setup:") && unsavedShown ? shownRow : null}
                    badges={setupBadges(rows, groups)}
                    topView={topView}
                    runningRowId={runningRowId}
                    switching={target !== null}
                    incomplete={incomplete}
                    totalBytes={totalBytes}
                    shownRow={shownRow}
                    onSelect={onSelect}
                    onSetDefault={onSetDefault}
                    onDeletion={setDeletion}
                    onChanged={() => void reload()}
                    onDownload={toggleDownload}
                    downloadOpen={panelMode === "download"}
                    downloadWait={downloadWait}
                  />
                </div>
              )}
            </div>
          )}
        </Splitter>
      </div>
    </div>
  );
}

import type {
  ControlGroup,
  LaunchOptions,
  LocalModel,
  Preset,
  PresetStore,
  ServerConfig,
  ServerState,
  ServerStatus,
  SignInServer,
} from "../api/tauri";
import { serverDisplay } from "../store/appStore";
import { badgeLabel } from "./extensionControls";
import { presetConfig } from "./launchPolicy";
import { withPresetKey } from "./unsaved";

/** The last part of a model path, on either separator. */
export function fileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

/** The name `Set as auto-start default` gives the preset it makes from a model row: the model
 *  file's name without `.gguf` (an MLX model is a folder, whose name keeps its dots). */
export function autoStartName(modelPath: string): string {
  return `${fileName(modelPath).replace(/\.gguf$/i, "")} · auto-start`;
}

/** The model's own auto-start preset: the first preset named `autoStartName(modelPath)` that loads
 *  that model file. Set as auto-start default writes over it, and a model row whose own preset is
 *  the default already offers no Set as auto-start default. */
export function ownAutoStartPreset(presets: Preset[], modelPath: string): Preset | undefined {
  const name = autoStartName(modelPath);
  return presets.find((p) => p.name === name && p.model_path === modelPath);
}

/** One line of Home's model list: a model, or a saved setup listed under its model. */
export interface HomeRow {
  /** `model:<path>` or `setup:<preset id>`. */
  id: string;
  kind: "model" | "setup";
  model: LocalModel;
  preset: Preset | null;
  /** What a check or a Start of this row launches. */
  config: ServerConfig;
  /** The setup is the auto-start default. */
  isDefault: boolean;
}

/** The saved setup a row stands for, or null for a model row. */
export function setupId(rowId: string): string | null {
  return rowId.startsWith("setup:") ? rowId.slice("setup:".length) : null;
}

/** What Home's top card shows: a running server, a configuration Start would launch, or nothing. */
export type TopCard =
  | {
      kind: "running"; owner: "managed" | "sign_in" | "autostart" | "external"; rowId: string | null;
      /** The running row's configuration and preset name, which Home gives the card so its tabs
       *  can edit them; `topCard` leaves them out. */
      config?: ServerConfig; setupName?: string | null;
    }
  | { kind: "config"; rowId: string; config: ServerConfig; label: "Last used" | "Auto-start default" | "Selected"; setupName: string | null }
  | { kind: "empty" };

/** Why a setup's model has no row of its own when no model file is there at all. */
const MISSING_MODEL = "model file not found";

/** `options` as a full launch of `model_path` on `host:port`; unset options are blank. */
function launchConfig(model_path: string, host: string, port: number, options: LaunchOptions | undefined): ServerConfig {
  return {
    model_path,
    host,
    port,
    ctx_size: options?.ctx_size ?? null,
    n_gpu_layers: options?.n_gpu_layers ?? null,
    threads: options?.threads ?? null,
    extra_args: options?.extra_args ?? null,
    ...(options?.advanced && Object.keys(options.advanced).length ? { advanced: options.advanced } : {}),
    extensions: options?.extensions ?? {},
  };
}

/** The model rows in list order, each followed by its setups sorted by name. Incomplete models
 *  get no row; setups whose model has none are listed last, under a row for their model path. */
export function homeRows(models: LocalModel[], store: PresetStore, defaults: { host: string; port: number }): HomeRow[] {
  const perModel = store.last_used?.per_model ?? {};
  const modelRow = (model: LocalModel): HomeRow => ({
    id: `model:${model.path}`,
    kind: "model",
    model,
    preset: null,
    config: launchConfig(model.path, defaults.host, defaults.port, perModel[model.path]),
    isDefault: false,
  });
  const setupRows = (model: LocalModel): HomeRow[] =>
    store.presets
      .filter((p) => p.model_path === model.path)
      .sort((a, b) => a.name.localeCompare(b.name))
      .map((p) => ({ id: `setup:${p.id}`, kind: "setup", model, preset: p, config: presetConfig(p), isDefault: store.default_id === p.id }));

  const complete = models.filter((m) => !m.incomplete);
  const listed = new Set(complete.map((m) => m.path));
  const rows = complete.flatMap((m) => [modelRow(m), ...setupRows(m)]);
  // A setup on a model that is still incomplete keeps that model's own reason.
  const missing = [...new Set(store.presets.map((p) => p.model_path).filter((path) => !listed.has(path)))];
  for (const path of missing) {
    const model = models.find((m) => m.path === path) ?? { name: path, path, size_bytes: 0, context_length: null, incomplete: MISSING_MODEL };
    rows.push(modelRow(model), ...setupRows(model));
  }
  return rows;
}

/** Equal JSON values, whatever the key order of their objects. */
function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const ak = Object.keys(a);
  const bk = Object.keys(b);
  return ak.length === bk.length && ak.every((k) => Object.hasOwn(b, k) && sameValue((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
}

/** Whether two configurations launch the same thing; unset options equal blank ones. */
function sameConfig(a: ServerConfig, b: ServerConfig): boolean {
  return sameValue(launchConfig(a.model_path, a.host, a.port, a), launchConfig(b.model_path, b.host, b.port, b));
}

/** The row ion's own running server was started from: the setup its launch names, which a save
 *  to that setup since does not change; else the setup last started when its row matches the
 *  running configuration, else the first row that does. */
function runningRow(rows: HomeRow[], store: PresetStore, config: ServerConfig | null): string | null {
  if (!config) return null;
  const launched = config.preset_id ? `setup:${config.preset_id}` : null;
  if (launched && rows.some((r) => r.id === launched)) return launched;
  const matching = rows.filter((r) => sameConfig(r.config, config));
  const lastSetup = store.last_used?.preset_id ? `setup:${store.last_used.preset_id}` : null;
  return (matching.find((r) => r.id === lastSetup) ?? matching[0])?.id ?? null;
}

type RunningCard = Extract<TopCard, { kind: "running" }>;

/** The running server Home shows, or null when none runs. */
function runningCard(rows: HomeRow[], store: PresetStore, server: ServerState, status: ServerStatus | null, signIn: SignInServer | null): RunningCard | null {
  const display = serverDisplay(server, status);
  if (slotHasServer(server)) return { kind: "running", owner: "managed", rowId: runningRow(rows, store, server.config) };
  if (signIn) {
    const id = `setup:${signIn.preset_id}`;
    return { kind: "running", owner: "sign_in", rowId: rows.some((r) => r.id === id) ? id : null };
  }
  // The probe reports no configuration, so no row can be matched to these servers.
  if (display === "autostart") return { kind: "running", owner: "autostart", rowId: null };
  if (display === "external") return { kind: "running", owner: "external", rowId: null };
  return null;
}

function configCard(row: HomeRow, label: "Last used" | "Auto-start default" | "Selected", config = row.config): TopCard {
  return { kind: "config", rowId: row.id, config, label, setupName: row.preset?.name ?? null };
}

/** What the top card shows. A selected row comes first unless it is the running server's row
 *  (while a server runs it is the switch candidate), then a running server, then the last
 *  started configuration while its model is listed, the auto-start default, the first model. The
 *  fallbacks skip a model file that is missing or incomplete, which no Start can load. `posix`:
 *  the launch splits Extra arguments as a POSIX shell does (Linux, macOS), not as on Windows. */
export function topCard(
  rows: HomeRow[],
  store: PresetStore,
  server: ServerState,
  status: ServerStatus | null,
  selected: string | null,
  signIn: SignInServer | null = null,
  editingPreset = false,
  posix = true,
): TopCard {
  const running = runningCard(rows, store, server, status, signIn);
  const chosen = selected === null ? undefined : rows.find((r) => r.id === selected);
  if (chosen && (running?.rowId !== chosen.id || (editingPreset && chosen.kind === "setup"))) return configCard(chosen, "Selected");
  if (running) return running;

  const last = store.last_used;
  const lastModel = last && rows.find((r) => r.kind === "model" && r.model.path === last.config.model_path && !r.model.incomplete);
  if (last && lastModel) {
    const setup = last.preset_id ? rows.find((r) => r.id === `setup:${last.preset_id}`) : undefined;
    const c = last.config;
    const config = launchConfig(c.model_path, c.host, c.port, c);
    if (setup?.preset) {
      config.preset_id = setup.preset.id;
      // The record lost any key the preset's Extra arguments hold; the card has it back.
      config.extra_args = withPresetKey(setup.preset.extra_args, config.extra_args, posix);
    }
    return configCard(setup ?? lastModel, "Last used", config);
  }
  const defaultRow = store.default_id ? rows.find((r) => r.id === `setup:${store.default_id}` && !r.model.incomplete) : undefined;
  if (defaultRow) return configCard(defaultRow, "Auto-start default");
  const first = rows.find((r) => r.kind === "model" && !r.model.incomplete);
  return first ? configCard(first, "Selected") : { kind: "empty" };
}

/** Whether ion's own server slot holds a server. */
export function slotHasServer(server: ServerState): boolean {
  return server.phase !== "stopped";
}

/** The server a Start on another configuration replaces: ion's own slot server first, then the
 *  sign-in task's server ion recognises; null when there is none Home can switch from. */
export function switchTarget(server: ServerState, signIn: SignInServer | null): "managed" | "sign_in" | null {
  if (slotHasServer(server)) return "managed";
  return signIn ? "sign_in" : null;
}

/** Each setup row's badge label, leaving out setups that have none. */
export function setupBadges(rows: HomeRow[], groups: ControlGroup[]): Record<string, string> {
  const badges: Record<string, string> = {};
  for (const row of rows) {
    if (row.kind !== "setup") continue;
    const label = badgeLabel(groups, row.config.extensions);
    if (label !== null) badges[row.id] = label;
  }
  return badges;
}

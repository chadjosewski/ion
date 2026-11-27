import type {
  Decision,
  LlamaOptions,
  Preset,
  DecisionAction,
  ExtensionValues,
  Provenance,
  ServerConfig,
} from "../api/tauri";

/** Where a value came from, as the Rust side words it (Provenance::label). */
export const PROVENANCE_LABEL: Record<Provenance, string> = {
  herd: "Herd",
  launch: "this launch",
  settings: "Settings",
  herd_default: "Herd default",
  recommended: "Recommended flags",
  extension: "launch policy extension",
  extra_args_settings: "Extra arguments in Settings",
  extra_args_launch: "Extra arguments",
  environment: "environment",
  config_ini: "config.ini",
  engine_default: "engine default",
};

const LAUNCH_FIELDS = ["model_path", "host", "port", "ctx_size", "n_gpu_layers", "threads", "extra_args"];
/** The launch fields an action may set, as Herd's decision validation allows them; Settings has no port. */
const PATCH_FIELDS = ["port", "ctx_size", "n_gpu_layers", "threads", "extra_args"];
const EXTENSION_PREFIX = "extensions/";
const SETTINGS_PREFIX = "settings/";

export function isRefused(value: unknown): value is { status: "refused"; decision: Decision } {
  return typeof value === "object" && value !== null
    && "status" in value && value.status === "refused"
    && "decision" in value && typeof value.decision === "object" && value.decision !== null;
}

/** Start is blocked by a refusal that is not transient. */
export function blocksStart(d: Decision | null | undefined): boolean {
  return d?.outcome === "refuse" && !d.transient;
}

/** How a decision's marks are styled: rose ("error") only for a refusal that is not transient. */
export function markTone(d: Decision | null | undefined): "error" | "note" {
  return blocksStart(d) ? "error" : "note";
}

export function blocksSave(d: Decision | null | undefined): boolean {
  return d?.outcome === "refuse" && d.blocks_save;
}

/** How the top card's Options show its decision. `startDecision` is a Start's or a save's own
 *  refusal; `check` is the card's live check, which is a preview of a switch when `replacing`.
 *  A preview marks no field as an error and blocks no save, because a save's own check counts no
 *  server as replaced; a Start's or a save's own refusal still marks the fields. */
export function optionsGate(startDecision: Decision | null, check: Decision | null, replacing: boolean): { tone: "error" | "note"; blocksSave: boolean } {
  return {
    tone: markTone(startDecision ?? (replacing ? null : check)),
    blocksSave: !replacing && blocksSave(check),
  };
}

export function showsDecision(d: Decision | null | undefined): boolean {
  return !!d && !(d.outcome === "admit" && d.headline === "" && d.findings.length === 0);
}

/** Each launch field's (or extension value's) first finding text. */
export function fieldMarks(d: Decision | null | undefined): Record<string, string> {
  const marks: Record<string, string> = {};
  for (const f of d?.findings ?? []) {
    if ((LAUNCH_FIELDS.includes(f.field) || f.field.startsWith(EXTENSION_PREFIX)) && !(f.field in marks)) {
      marks[f.field] = f.text;
    }
  }
  return marks;
}

/** A copy of `target` with the patches applied; other fields are ignored. */
export function applyPatches<T extends { extensions?: ExtensionValues }>(
  target: T,
  patch: DecisionAction["patch"],
): T {
  const out: T = { ...target };
  for (const { field, value } of patch) {
    if (field.startsWith(EXTENSION_PREFIX)) {
      const rest = field.slice(EXTENSION_PREFIX.length);
      const cut = rest.lastIndexOf("/");
      if (cut <= 0 || cut === rest.length - 1) continue;
      const id = rest.slice(0, cut);
      const key = rest.slice(cut + 1);
      const all: ExtensionValues = { ...out.extensions };
      const own = all[id];
      all[id] = { ...(typeof own === "object" && own !== null ? own : {}), [key]: value };
      out.extensions = all;
    } else if (PATCH_FIELDS.includes(field)) {
      (out as Record<string, unknown>)[field] = value;
    }
  }
  return out;
}

/** Applies an action: its launch patches to `config`, its Settings patches returned unprefixed.
 *  Settings patches keep only extension values and the fields Settings has: no port. */
export function applyAction(
  config: ServerConfig,
  action: DecisionAction,
): { config: ServerConfig; settings: DecisionAction["patch"] } {
  const settings = action.patch
    .filter((p) => p.field.startsWith(SETTINGS_PREFIX))
    .map((p) => ({ field: p.field.slice(SETTINGS_PREFIX.length), value: p.value }))
    .filter((p) => p.field.startsWith(EXTENSION_PREFIX) || (PATCH_FIELDS.includes(p.field) && p.field !== "port"));
  const own = action.patch.filter((p) => !p.field.startsWith(SETTINGS_PREFIX));
  return { config: applyPatches(config, own), settings };
}

/** JSON with keys sorted at every level, to compare values. */
export function stableKey(value: unknown): string {
  return JSON.stringify(value, (_k, v) =>
    v && typeof v === "object" && !Array.isArray(v)
      ? Object.fromEntries(Object.entries(v as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)))
      : v);
}

/** The preset form's fields. */
export interface PresetForm extends LlamaOptions {
  id: string | null; // null = create, otherwise edit
  name: string;
  model_path: string;
  host: string;
  port: number;
}

/** The launch config a stored preset stands for. */
export function presetConfig(p: Preset): ServerConfig {
  return {
    model_path: p.model_path,
    host: p.host,
    port: p.port,
    ctx_size: p.ctx_size ?? null,
    n_gpu_layers: p.n_gpu_layers ?? null,
    threads: p.threads ?? null,
    extra_args: p.extra_args ?? null,
    extensions: p.extensions ?? {},
  };
}

/** The form fields for editing a stored preset; extension values included. */
export function presetForm(p: Preset): PresetForm {
  return {
    id: p.id,
    name: p.name,
    model_path: p.model_path,
    host: p.host,
    port: p.port,
    ctx_size: p.ctx_size,
    n_gpu_layers: p.n_gpu_layers,
    threads: p.threads,
    extra_args: p.extra_args,
    extensions: p.extensions,
  };
}

/** The launch config the form describes (no id or name). */
export function formConfig(form: PresetForm): ServerConfig {
  const { id: _id, name: _name, ...config } = form;
  return config;
}

const REFUSED_PREFIX = "[herd] Refused before start: ";
const STARTED_PREFIX = "[herd] Engine started";

/** The launcher's last refusal in the auto-start log, or null when the engine started after it. */
export function lastLauncherRefusal(lines: string[]): string | null {
  for (let i = lines.length - 1; i >= 0; i--) {
    if (lines[i].startsWith(STARTED_PREFIX)) return null;
    if (lines[i].startsWith(REFUSED_PREFIX)) return lines[i].slice(REFUSED_PREFIX.length);
  }
  return null;
}

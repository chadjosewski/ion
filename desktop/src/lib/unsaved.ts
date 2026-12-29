import type { AdvancedOptions, ControlGroup, ServerConfig } from "../api/tauri";
import { ADVANCED_LABELS, generationKeys, MODEL_NAME_LABEL, PICTURE_FILE_LABEL, PLACEMENT_LABELS, placementKeys } from "./fieldLabels";

/** The server panel's tabs that hold a configuration's fields. */
export type FieldTab = "basics" | "runtime" | "generation" | "placement" | "fit";

/** What Fit check calls the launch policy extensions' controls. */
export const CONTROLS_LABEL = "Launch policy controls";

type BasicKey = "host" | "port" | "advanced-model_alias" | "advanced-mmproj" | "ctx_size" | "n_gpu_layers" | "threads" | "extra_args";

/** Basics' fields by the names they report under, in the order the tab shows them. */
const BASIC_LABELS: readonly (readonly [BasicKey, string])[] = [
  ["host", "Host"], ["port", "Port"], ["advanced-model_alias", MODEL_NAME_LABEL], ["advanced-mmproj", PICTURE_FILE_LABEL], ["ctx_size", "Context size"], ["n_gpu_layers", "GPU layers"], ["threads", "Threads"], ["extra_args", "Extra arguments"],
];

const ADVANCED_ORDER: readonly (readonly [keyof AdvancedOptions, string])[] = [
  ...ADVANCED_LABELS.filter(([key]) => !generationKeys.has(key)),
  ...ADVANCED_LABELS.filter(([key]) => generationKeys.has(key)),
  ...(Object.entries(PLACEMENT_LABELS) as [keyof AdvancedOptions, string][]),
];

function basicValue(config: ServerConfig, key: BasicKey) {
  if (key === "advanced-model_alias") return config.advanced?.model_alias;
  return key === "advanced-mmproj" ? config.advanced?.mmproj : config[key];
}

/** A field's value as a save stores it: blank, null, empty and absent are one. */
function stored(value: unknown): string {
  if (value === undefined || value === null || (typeof value === "string" && value.trim() === "") || (Array.isArray(value) && value.length === 0)) return "";
  return JSON.stringify(value);
}

/** Launch policy values without the blank ones, so a value set and cleared again is no change. */
function extensionValues(values: ServerConfig["extensions"]): string {
  const kept: [string, [string, string][]][] = [];
  for (const id of Object.keys(values ?? {}).sort()) {
    const own = (values?.[id] ?? {}) as Record<string, unknown>;
    const set = Object.keys(own).sort().map((key) => [key, stored(own[key])] as [string, string]).filter(([, value]) => value !== "");
    if (set.length > 0) kept.push([id, set]);
  }
  return JSON.stringify(kept);
}

/** The labels of the fields `current` changes from `saved`, in the order the panel's tabs show
 *  them: Basics, Runtime, Generation, Placement, then Fit check's launch policy controls. The model
 *  and the preset a configuration names are not fields of the panel. */
export function unsavedChanges(saved: ServerConfig, current: ServerConfig): string[] {
  const changed: string[] = [];
  for (const [key, label] of BASIC_LABELS) if (stored(basicValue(saved, key)) !== stored(basicValue(current, key))) changed.push(label);
  for (const [key, label] of ADVANCED_ORDER) if (stored(saved.advanced?.[key]) !== stored(current.advanced?.[key])) changed.push(label);
  if (extensionValues(saved.extensions) !== extensionValues(current.extensions)) changed.push(CONTROLS_LABEL);
  return changed;
}

/** Where the field an invalid value was reported for (its `onValidity` name) sits: its tab and
 *  label. Launch policy controls are named `ext:<extension>/<key>` and sit in Fit check. */
export function fieldPlace(name: string, groups: ControlGroup[] = []): { tab: FieldTab; label: string } {
  const basic = BASIC_LABELS.find(([key]) => key === name);
  if (basic) return { tab: "basics", label: basic[1] };
  if (name.startsWith("advanced-")) {
    const key = name.slice("advanced-".length) as keyof AdvancedOptions;
    const label = ADVANCED_ORDER.find(([k]) => k === key)?.[1] ?? key;
    return { tab: placementKeys.has(key) ? "placement" : generationKeys.has(key) ? "generation" : "runtime", label };
  }
  if (name.startsWith("ext:")) {
    const [extension, key] = name.slice("ext:".length).split("/");
    const control = groups.find((g) => g.extension_id === extension)?.controls.find((c) => c.key === key);
    return { tab: "fit", label: control?.label || key || CONTROLS_LABEL };
  }
  return { tab: "basics", label: name };
}

// The engine API key in Extra arguments. The last started configuration is recorded without it
// (`without_api_key` in ion-llm-core's presets.rs), so a Last used card that names a preset holding
// its own key arrives without that key. The functions below mirror the Rust rule exactly, with the
// launch's split (`split_words` in engine/arguments.rs): POSIX quoting on Linux and macOS, Windows
// quoting on Windows.

/** Rust's `char::is_whitespace`, the Unicode White_Space characters. JavaScript's `\s` differs. */
const WHITESPACE = /^[\t\n\v\f\r \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]$/;
const isWhitespace = (c: string) => WHITESPACE.test(c);

/** The flags ion sets itself, which Extra arguments may not (`MANAGED_FLAGS`). */
const MANAGED_FLAGS = ["--host", "--port", "-m", "--model"];

/** `split_posix`: words as a POSIX shell splits them, without expanding anything. Null for an
 *  unclosed quote or a trailing backslash. */
function splitPosix(value: string): string[] | null {
  const chars = [...value];
  let at = 0;
  const next = (): string | null => (at < chars.length ? chars[at++] : null);
  const words: string[] = [];
  let word: string | null = null;
  for (let c = next(); c !== null; c = next()) {
    if (c === "\\") {
      const escaped = next();
      if (escaped === null) return null;
      if (escaped !== "\n") word = (word ?? "") + escaped;
    } else if (c === "'") {
      word ??= "";
      for (let q = next(); q !== "'"; q = next()) {
        if (q === null) return null;
        word += q;
      }
    } else if (c === '"') {
      word ??= "";
      for (let q = next(); q !== '"'; q = next()) {
        if (q === null) return null;
        if (q !== "\\") {
          word += q;
          continue;
        }
        const escaped = next();
        if (escaped === null) return null;
        if (escaped === "$" || escaped === "`" || escaped === '"' || escaped === "\\") word += escaped;
        else if (escaped !== "\n") word += "\\" + escaped;
      }
    } else if (isWhitespace(c)) {
      if (word !== null) words.push(word);
      word = null;
    } else {
      word = (word ?? "") + c;
    }
  }
  if (word !== null) words.push(word);
  return words;
}

/** `split_windows`: words split at whitespace, with single or double quotes grouping them and
 *  removed; the backslash is kept as typed. Null for an unclosed quote. */
function splitWindows(value: string): string[] | null {
  const words: string[] = [];
  let word: string | null = null;
  let quote: string | null = null;
  for (const c of value) {
    if (quote !== null) {
      if (c === quote) quote = null;
      else word = (word ?? "") + c;
    } else if (c === '"' || c === "'") {
      quote = c;
      word ??= "";
    } else if (isWhitespace(c)) {
      if (word !== null) words.push(word);
      word = null;
    } else {
      word = (word ?? "") + c;
    }
  }
  if (quote !== null) return null;
  if (word !== null) words.push(word);
  return words;
}

const splitWords = (value: string, posix: boolean) => (posix ? splitPosix(value) : splitWindows(value));

/** `bare_json`: whether `value` has a `{` or `[` outside quotes followed by a `"`. */
function bareJson(value: string, posix: boolean): boolean {
  const chars = [...value];
  let single = false;
  let double = false;
  for (let at = 0; at < chars.length; at++) {
    const c = chars[at];
    if (c === "'" && !double) single = !single;
    else if (c === '"' && !single) double = !double;
    else if (c === "\\" && posix && !single) at++;
    else if ((c === "{" || c === "[") && !single && !double && chars[at + 1] === '"') return true;
  }
  return false;
}

/** `extra_args_words`: the words Start passes, or null for text the launch refuses. */
function extraArgsWords(value: string, posix: boolean): string[] | null {
  const words = splitWords(value, posix);
  if (words === null || bareJson(value, posix)) return null;
  const managed = words.some((word) => MANAGED_FLAGS.some((flag) => word.startsWith(flag) && (word.length === flag.length || word[flag.length] === "=")));
  return managed ? null : words;
}

/** `api_key_word`: true for the option alone (`--api-key`, `--api_key`), whose value is the next
 *  word; false for a word holding the key itself (`--api-key=<key>`, `--api-key<key>`); null for any
 *  other word, `--api-key-file` and `--api_key_file` included. */
function apiKeyWord(word: string): boolean | null {
  if (!word.startsWith("--")) return null;
  const read = word.slice(2).replaceAll("_", "-");
  const equals = read.indexOf("=");
  if ((equals < 0 ? read : read.slice(0, equals)) === "api-key-file") return null;
  if (!read.startsWith("api-key")) return null;
  return read.length === "api-key".length;
}

/** `text` taken apart as `without_api_key` takes it: `kept`, what it records (null when nothing is
 *  left), and `key`, the pieces of text that carry a key (an option alone with no value after it
 *  carries none). Text without a key is kept as it is. Null for text the launch refuses, or whose
 *  pieces do not split into its words, which the record holds as nothing. */
function splitApiKey(text: string, posix: boolean): { kept: string | null; key: string[] } | null {
  const words = extraArgsWords(text, posix);
  if (words === null) return null;
  if (!words.some((word) => apiKeyWord(word) !== null)) return { kept: text, key: [] };
  // Each argument's own text: it ends at the first whitespace where the text since its start
  // splits, so not inside quotes or after a backslash.
  const pieces: [string, string][] = [];
  let start = 0;
  let at = 0;
  for (const c of [...text, " "]) {
    const here = at;
    at += c.length;
    if (!isWhitespace(c)) continue;
    const split = splitWords(text.slice(start, here), posix);
    if (split === null) continue;
    if (split.length > 1) return null;
    if (split.length === 1) pieces.push([text.slice(start, here), split[0]]);
    start = here + c.length;
  }
  if (start < text.length || pieces.length !== words.length || pieces.some(([, word], i) => word !== words[i])) return null;
  const kept: string[] = [];
  const key: string[] = [];
  for (let i = 0; i < pieces.length; i++) {
    const [piece, word] = pieces[i];
    const alone = apiKeyWord(word);
    if (alone === true) {
      if (i + 1 < pieces.length) key.push(piece, pieces[++i][0]);
    } else if (alone === false) {
      key.push(piece);
    } else {
      kept.push(piece);
    }
  }
  return { kept: kept.length > 0 ? kept.join(" ") : null, key };
}

/** `without_api_key`: `extra` as the last started configuration records it, without the engine
 *  API key. `posix` is true where the launch splits Extra arguments as a POSIX shell does (Linux and
 *  macOS), false on Windows. */
export function withoutApiKey(extra: string | null | undefined, posix: boolean): string | null {
  if (extra === null || extra === undefined) return null;
  return splitApiKey(extra, posix)?.kept ?? null;
}

/** A preset's own Extra arguments `own` with what its last launch was recorded with, `recorded`.
 *  When `own` holds a key: `own` itself when the record without any key is `own` without its key, so
 *  the key's removal is no change; else the record, without any key of its own, behind the preset's
 *  key, so no save of it drops the key. A record written before keys were dropped may still hold
 *  one. When `own` holds no key, or text the launch refuses, the record as it is. */
export function withPresetKey(own: string | null | undefined, recorded: string | null | undefined, posix: boolean): string | null {
  const blank = (text: string | null | undefined) => (text === null || text === undefined || text.trim() === "" ? null : text);
  const split = own === null || own === undefined ? null : splitApiKey(own, posix);
  // Text without a key comes back as it is.
  if (split === null || split.kept === own) return recorded ?? null;
  const record = recorded === null || recorded === undefined ? null : splitApiKey(recorded, posix);
  const theirs = record === null ? recorded ?? null : record.kept;
  if (blank(split.kept) === blank(theirs)) return own!;
  if (split.key.length === 0) return recorded ?? null;
  return [...split.key, blank(theirs)].filter((part) => part !== null).join(" ");
}

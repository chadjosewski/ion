import { useEffect, useState } from "react";
import type { PictureFiles } from "../api/tauri";
import { PICTURE_FILE_LABEL } from "../lib/fieldLabels";
import { useAppStore } from "../store/appStore";
import type { AdvancedFieldsProps, AdvancedState } from "./AdvancedOptionsFields";
import { FieldRow } from "./FieldRow";
import { FullText } from "./ui/FullText";
import { ValueOrigin } from "./ValueOrigin";

const KEY = "mmproj";
const ID = `advanced-${KEY}`;

const HELP = "The second file of a model that can look at pictures, often named mmproj. With it, clients can send pictures. "
  + "The list has the files ion found near this model, and Path takes any other; ion never chooses one by itself and cannot tell how well a pair works. "
  + "It needs memory of its own. If Extra arguments name one with --mmproj, leave this at None.";

/** Why `path` is not a full path, which ion-llm-core refuses for the whole launch and not at this
 *  field (engine/picture_file.rs `check`), or null. */
function pathProblem(path: string, windows: boolean): string | null {
  return (windows ? /^([a-z]:[\\/]|[\\/]{2})/i : /^\//).test(path) ? null : "Enter the full path, starting with its drive or root.";
}

/** Each path's file name, with as many of its folders as tell it from the others. */
function shortNames(paths: string[]): Map<string, string> {
  const parts = paths.map((path) => path.split(/[\\/]/).filter(Boolean));
  const end = (of: string[], count: number) => of.slice(-count).join("/");
  return new Map(paths.map((path, at) => {
    let count = 1;
    while (count < parts[at].length && parts.some((other, i) => i !== at && end(other, count) === end(parts[at], count))) count += 1;
    return [path, end(parts[at], count) || path];
  }));
}

/** Where `path` is among the `found` ones, or -1. Windows takes a path with either slash and in any
 *  case, so there the same file may be saved in another spelling. */
function foundAt(found: string[], path: string, windows: boolean): number {
  const exact = found.indexOf(path);
  if (exact >= 0 || !windows) return exact;
  const plain = (each: string) => each.replaceAll("/", "\\").toLowerCase();
  return found.findIndex((each) => plain(each) === plain(path));
}

/** What the row says beside None: only what is there. Extra arguments, Settings' too, or the
 *  environment may pass a picture file without this field. */
function foundText({ files }: PictureFiles): string {
  if (files.length === 0) return "No file found near the model";
  return `${files.length} file${files.length === 1 ? "" : "s"} found`;
}

/** The picture file of the setup, on Basics, for llama.cpp: none, one of the files `found` for its
 *  model, or another one by its full path. An engine without the option has no row, unless a file is
 *  set, which can then only be cleared. A set file ion did not find stays in the list by its name. */
export function PictureFileField({ value, onValidity, disabled, preset, sourcePending, presetSelected, advanced, mark, tone = "error", found }: AdvancedFieldsProps & {
  advanced: AdvancedState;
  /** A launch check finding on this field; shown when the path has no problem of its own. */
  mark?: string;
  /** How `mark` is drawn (IntField). */
  tone?: "error" | "note";
  /** The files ion found for the model; absent while its model is not in the list. */
  found?: PictureFiles;
}) {
  const { capabilities, error, retry, change, reset } = advanced;
  const windows = useAppStore((s) => s.platform?.os === "windows");
  // What the user chose to see, which then takes the focus; null before that.
  const [view, setView] = useState<"list" | "path" | null>(null);
  const path = value?.[KEY] ?? "";
  const supported = capabilities !== null && Object.hasOwn(capabilities, KEY);
  const problem = supported && path.trim() !== "" ? pathProblem(path.trim(), windows) : null;

  useEffect(() => {
    if (problem === null) return;
    onValidity(ID, false);
    return () => onValidity(ID, true);
  }, [problem, onValidity]);

  if (capabilities !== null && !supported && path === "") return null;
  const refusal = problem ?? (capabilities !== null && !supported ? "This engine cannot use a picture file. Reset the field." : null);
  const failed = capabilities === null && error ? "Could not read the engine’s supported options." : null;
  const message = refusal ?? failed ?? mark ?? null;
  const marked = refusal !== null || (failed === null && !!mark && tone === "error");
  const action = "text-[11px] text-zinc-400 underline disabled:opacity-50";
  const typing = view === "path" && supported;
  const paths = (found?.files ?? []).map((file) => file.path);
  const guess = paths.indexOf(found?.guess ?? "");
  // The value as it is saved: the list shows it, and choosing nothing changes nothing.
  if (path !== "") {
    const at = foundAt(paths, path, windows);
    paths[at < 0 ? paths.length : at] = path;
  }
  const names = shortNames(paths);
  const control = {
    id: ID, title: path || undefined, disabled: disabled || !supported, "aria-invalid": marked, "aria-describedby": `${ID}-help`,
    className: `w-full bg-zinc-900 border rounded-lg px-3 py-2 short:py-1 text-xs disabled:opacity-50 ${marked ? "border-rose-500/50" : "border-zinc-800"}`,
  };
  return (
    <FieldRow label={PICTURE_FILE_LABEL} htmlFor={ID} wide={message !== null && !marked} help={HELP} descriptionId={`${ID}-help`}
      meta={path === "" ? found && <span>{foundText(found)}</span>
        : <ValueOrigin field={`advanced/${KEY}`} configured preset={preset} pending={sourcePending} presetSelected={presetSelected} />}
      reset={failed !== null ? <button type="button" onClick={retry} className={action}>Retry</button>
        : (supported || path !== "") && (
          <span className="flex gap-2">
            {/* Not a choice in the list: the arrow keys choose as they pass, and would take the list away. */}
            {supported && <button type="button" aria-label={typing ? `Choose ${PICTURE_FILE_LABEL} from the list` : `Enter the path of another ${PICTURE_FILE_LABEL}`}
              disabled={disabled} onClick={() => setView(typing ? "list" : "path")} className={action}>{typing ? "List" : "Path"}</button>}
            {path !== "" && <button type="button" aria-label={`Reset ${PICTURE_FILE_LABEL}`} disabled={disabled}
              onClick={() => { reset(KEY); if (typing) setView("list"); }} className={action}>Reset</button>}
          </span>
        )}>
      {typing ? (
        <input {...control} type="text" value={path} autoFocus spellCheck={false} placeholder="full path of the file"
          onChange={(e) => change(KEY, e.target.value || null)}
          onBlur={() => { if (path !== path.trim()) change(KEY, path.trim() || null); }}
          className={`${control.className} mono`} />
      ) : (
        // Held to a text field's height, so Basics keeps its own from 978 px up.
        <select {...control} value={path} autoFocus={view === "list"}
          onChange={(e) => change(KEY, e.target.value || null)}
          className={`${control.className} max-h-[30px]`}>
          <option value="">None</option>
          {paths.map((each, at) => (
            <option key={each} value={each} title={each}>{names.get(each)}{at === guess ? " (best guess)" : ""}</option>
          ))}
        </select>
      )}
      {message !== null && (
        <div data-field-alert={marked || undefined} className={marked ? "text-rose-400" : "text-zinc-400"}>
          <FullText text={message} stop="cut" />
        </div>
      )}
    </FieldRow>
  );
}

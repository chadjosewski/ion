import { useEffect, useState } from "react";
import { api, type WebPagesCheck } from "../api/tauri";
import { errorText } from "../lib/errorText";
import { useShortWindow } from "../lib/shortWindow";
import { FullText } from "./ui/FullText";

/** An instruction and no promise: an engine without the option answers every page, and Extra
 *  arguments, a variable or a config.ini can name others. */
export const WEB_PAGES_HINT = "Name any other page that may read the answers.";

/** The web pages that may read the engine's answers, as one line of addresses.
 *  The backend says why a value cannot be saved; when it fails to answer, the
 *  note says so and the save still checks. The explanation shares the label's
 *  line, so the field is as high as the ones beside it; a note about addresses
 *  that can be saved takes its place, as the page may show a save's conflicts
 *  meanwhile. Only a problem takes a line under it (up to two in a taller
 *  window), the whole text on focus. */
export function WebPagesField({ id, value, onChange, onValidity }: {
  id: string;
  value: string | null;
  onChange: (value: string | null) => void;
  /** Told when the field starts and stops holding something a save would refuse. */
  onValidity: (name: string, valid: boolean) => void;
}) {
  const text = value ?? "";
  const [checked, setChecked] = useState<{ text: string; check: WebPagesCheck } | null>(null);
  const short = useShortWindow();

  useEffect(() => {
    if (text.trim() === "") return;
    let current = true;
    api.checkWebPages(text)
      .then((check) => { if (current) setChecked({ text, check }); })
      .catch((e) => { if (current) setChecked({ text, check: { problem: null, note: `Not checked: ${errorText(e, "ion could not check these addresses.")}` } }); });
    return () => { current = false; };
  }, [text]);

  const check = text.trim() !== "" && checked?.text === text ? checked.check : null;
  const problem = check?.problem ?? null;
  const note = check?.note ?? null;
  useEffect(() => {
    if (problem === null) return;
    onValidity("allowed_web_pages", false);
    return () => onValidity("allowed_web_pages", true);
  }, [problem, onValidity]);

  return (
    <>
      <div className="mb-1.5 flex items-baseline gap-2 text-[11px] short:mb-0.5">
        <label htmlFor={id} className="shrink-0 text-zinc-400">Allowed web pages</label>
        <span id={`${id}-hint`} className={`min-w-0 text-[10px] ${note ? "text-orange-400" : "text-zinc-500"}`}><FullText stop="cut" text={note ?? WEB_PAGES_HINT} /></span>
      </div>
      <input
        id={id}
        type="text"
        value={text}
        placeholder="e.g. http://localhost:3000"
        spellCheck={false}
        onChange={(e) => onChange(e.target.value || null)}
        aria-invalid={problem !== null}
        aria-describedby={problem ? `${id}-hint ${id}-problem` : `${id}-hint`}
        className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 short:py-1 text-xs mono ${problem ? "border-rose-500/50" : "border-zinc-800"}`}
      />
      {problem && (
        <div id={`${id}-problem`} data-field-alert className="text-[10px] mt-1 short:mt-0.5 text-rose-400">
          <FullText lines={short ? 1 : 2} text={problem} />
        </div>
      )}
    </>
  );
}

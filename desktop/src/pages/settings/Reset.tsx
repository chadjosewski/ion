import { createRef, type JSX } from "react";
import type { AutostartAnswer, AutostartQuestion } from "../../api/tauri";
import { DelayedButton } from "../../components/ui/DelayedButton";
import { FullText } from "../../components/ui/FullText";
import { firstChoice, questionText } from "../../lib/autostartQuestion";
import { SectionCard } from "./SectionCard";

/** Delete all saved presets, confirmed by a second click, and by a third that says what happens to
 *  auto-start when it starts one of them. */
export function Reset({ pendingClearPresets, busy, question, onClearPresets, onAnswer, onCancel }: {
  pendingClearPresets: boolean;
  busy: boolean;
  /** What the backend asked before it cleared anything. */
  question: AutostartQuestion | null;
  /** The first click asks; the second deletes. */
  onClearPresets: () => void;
  onAnswer: (answer: AutostartAnswer) => void;
  onCancel: () => void;
}): JSX.Element {
  const choice = question && firstChoice(question);
  const stay = createRef<HTMLButtonElement>();
  return (
    <SectionCard title="Reset" danger>
      {question && choice ? (
        <div role="alert" className="flex items-center justify-between gap-4">
          <FullText lines={3} text={questionText(question, choice, "Clearing", "these presets")} className="text-xs text-orange-400" />
          <div className="flex shrink-0 items-center gap-2">
            <DelayedButton key={question.review} label={choice.choice === "remove" ? "Remove auto-start and clear" : "Clear anyway"} disabled={busy} cancel={stay}
              onClick={() => onAnswer({ ...choice, review: question.review })}
              className="px-3 py-1.5 text-xs rounded border font-semibold bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500 disabled:opacity-50" />
            <button ref={stay} type="button" onClick={onCancel}
              className="px-3 py-1.5 text-xs rounded border bg-zinc-800 hover:bg-zinc-700 text-zinc-300 border-zinc-700">Cancel</button>
          </div>
        </div>
      ) : (
        <div className="flex items-center justify-between">
          <div className="text-xs text-zinc-400">Delete all saved presets</div>
          <button
            onClick={onClearPresets}
            disabled={busy}
            className={`px-3 py-1.5 text-xs rounded border font-semibold disabled:opacity-50 ${
              pendingClearPresets
                ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500"
                : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
            }`}
          >
            {pendingClearPresets ? "Confirm clear" : "Clear all presets"}
          </button>
        </div>
      )}
    </SectionCard>
  );
}

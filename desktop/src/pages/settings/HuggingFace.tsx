import type { JSX } from "react";
import type { HfAuthStatus } from "../../api/tauri";
import { FullText } from "../../components/ui/FullText";
import { SectionCard } from "./SectionCard";

/** The Hugging Face access token: its state, Save token, and Clear token confirmed inline. */
export function HuggingFace({ hfStatus, authError, authNote, authBusy, tokenInput, pendingClearToken, onTokenInput, onSave, onClear,
  onRetry }: {
  hfStatus: HfAuthStatus | null;
  authError: string | null;
  authNote: string | null;
  authBusy: boolean;
  tokenInput: string;
  pendingClearToken: boolean;
  onTokenInput: (value: string) => void;
  onSave: () => void;
  /** The first click asks; the second clears. */
  onClear: () => void;
  onRetry: () => void;
}): JSX.Element {
  return (
    <SectionCard title="Hugging Face"
      help="Public models can be downloaded without a token. Save an access token here for gated or private models.">
      {hfStatus ? <div className="text-[11px] text-zinc-400 mb-3 space-y-1">
        <div>{hfStatus.configured ? "Token configured" : "No token configured"}{hfStatus.source && ` · ${hfStatus.source}`}</div>
        <div className="flex min-w-0 gap-1">
          <span className="shrink-0">Token file:</span>
          <FullText stop="cut" text={hfStatus.token_path} className="mono" />
        </div>
      </div> : <div className="text-xs text-zinc-500 mb-3">{authError ? "Token status unavailable." : "Loading token status…"}</div>}
      {hfStatus?.environment_override && <div className="text-[11px] text-orange-400 mb-3">
        An environment token overrides the saved token. Saving or clearing this file does not replace the environment token for this process.
      </div>}
      <label htmlFor="hf-access-token" className="text-[11px] text-zinc-400 block mb-1.5">Access token</label>
      <input id="hf-access-token" type="password" autoComplete="off" spellCheck={false}
        value={tokenInput} disabled={authBusy} placeholder="Paste a Hugging Face access token"
        onChange={(event) => onTokenInput(event.target.value)}
        className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50" />
      <div className="flex items-center gap-3 mt-3">
        <button onClick={onSave} disabled={authBusy || (!hfStatus && !authError) || !tokenInput.trim()}
          className="px-3 py-1.5 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded disabled:bg-zinc-800 disabled:text-zinc-500">
          {authBusy ? "Working…" : "Save token"}
        </button>
        <button
          onClick={onClear}
          disabled={authBusy || (!hfStatus && !authError)}
          className={`px-3 py-1.5 text-xs rounded border font-semibold ${
            pendingClearToken
              ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500"
              : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
          }`}
        >
          {pendingClearToken ? "Confirm clear" : "Clear token"}
        </button>
      </div>
      {pendingClearToken && <div className="text-[11px] text-orange-400 mt-2">Clear the saved token file? An environment token, if set, will remain active.</div>}
      {authError && <div className="text-xs text-rose-400 mt-2" role="alert"><FullText lines={2} text={authError} /></div>}
      {authNote && <div className="text-xs text-cyan-300 mt-2" role="status">{authNote}</div>}
      {!hfStatus && authError && <button onClick={onRetry} disabled={authBusy}
        className="text-xs text-sky-400 mt-2 disabled:opacity-50">Retry token status</button>}
    </SectionCard>
  );
}

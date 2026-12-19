import type { JSX } from "react";
import type { EnvironmentInfo, PathSettings } from "../../api/tauri";
import { UnusedEnginePathNotice } from "../../components/UnusedEnginePathNotice";
import { FullText } from "../../components/ui/FullText";
import { useShortWindow } from "../../lib/shortWindow";
import { SectionCard } from "./SectionCard";

/** The models folder, the engine path, the presets and settings files, and the log folder. The
 *  handlers and the drafts are Settings'; this section shows them. */
export function Paths({ paths, savedPaths, env, loggingStatus, isLlama, isMlx, engine, pathsBusy, savingDefaults, busy, agentInstalled,
  pathProblem, changePath, pathsInvalid, pathsChanged, pathBlockReason, confirmPaths, setConfirmPaths, pathError, pathNote, refreshFailed,
  unusedEngine, engineNote, confirmForget, forgetting, forgetError, handleSavePaths, handleUseStoredEnginePath,
  handleForgetStoredEnginePath, handleConfirmForget, handleCancelForget, retryPathRefresh }: {
  paths: PathSettings | null;
  savedPaths: PathSettings | null;
  env: EnvironmentInfo | null;
  /** Undefined while the first read is pending; null when it failed. */
  loggingStatus: Pick<EnvironmentInfo, "log_dir" | "file_log"> | null | undefined;
  isLlama: boolean;
  isMlx: boolean;
  engine: "mlx" | "llamacpp" | undefined;
  pathsBusy: boolean;
  savingDefaults: boolean;
  /** An auto-start action is under way. */
  busy: boolean;
  agentInstalled: boolean;
  pathProblem: (name: keyof PathSettings, value: string | null) => string | null;
  changePath: (name: keyof PathSettings, value: string) => void;
  pathsInvalid: boolean;
  pathsChanged: boolean;
  pathBlockReason: string | null;
  confirmPaths: PathSettings | null;
  setConfirmPaths: (paths: PathSettings | null) => void;
  pathError: string | null;
  pathNote: string | null;
  refreshFailed: boolean;
  unusedEngine: string | null;
  engineNote: string | null;
  confirmForget: boolean;
  forgetting: boolean;
  forgetError: string | null;
  handleSavePaths: () => Promise<boolean>;
  handleUseStoredEnginePath: () => void;
  handleForgetStoredEnginePath: () => void;
  handleConfirmForget: () => void;
  handleCancelForget: () => void;
  retryPathRefresh: () => void;
}): JSX.Element {
  const short = useShortWindow();
  return (
    <SectionCard title="Paths">
      {paths ? (
        // In a short window two fields share a line, and everything else takes a whole one.
        <div className="space-y-3 short:grid short:grid-cols-2 short:gap-x-3 short:gap-y-1.5 short:space-y-0">
          <PathField name="models_dir" label="Models folder" value={paths.models_dir}
            onChange={changePath} disabled={pathsBusy} error={pathProblem("models_dir", paths.models_dir)}
            hint="Model discovery and new downloads use this folder. Existing model files and preset model paths are not moved." />
          {isMlx && <PathField name="venv_path" label="Python venv folder" value={paths.venv_path ?? ""}
            onChange={changePath} disabled={pathsBusy} error={pathProblem("venv_path", paths.venv_path)}
            hint={`Leave blank for the default environment. Resolved folder: ${env?.venv_path ?? "unavailable"}. A custom folder must contain bin/python and MLX; changes take effect on the next start.`} />}
          {isLlama && <PathField name="llama_server_path" label="llama-server binary" value={paths.llama_server_path ?? ""}
            onChange={changePath} disabled={pathsBusy} error={pathProblem("llama_server_path", paths.llama_server_path)}
            hint={`Leave blank for auto-detection. Resolved binary: ${env?.llama_server_path ?? "not found"}. Changes take effect on the next start.`} />}
          {isLlama && <UnusedEnginePathNotice stored={unusedEngine} inEffect={savedPaths?.llama_server_path ?? null} note={engineNote} short={short}
            onUse={handleUseStoredEnginePath} confirmingForget={confirmForget} forgetting={forgetting} forgetError={forgetError}
            onForget={handleForgetStoredEnginePath} onConfirmForget={handleConfirmForget} onCancelForget={handleCancelForget}
            disabled={pathsInvalid || pathsBusy || savingDefaults || busy || forgetting || pathBlockReason !== null || !engine} />}
          <PathField name="presets_path" label="Presets file" value={paths.presets_path}
            onChange={changePath} disabled={pathsBusy} error={pathProblem("presets_path", paths.presets_path)}
            hint="Full path to the presets JSON file. A changed destination must not already exist." />
          <PathField name="settings_path" label="Settings file" value={paths.settings_path}
            onChange={changePath} disabled={pathsBusy} error={pathProblem("settings_path", paths.settings_path)}
            hint="Full path to the settings JSON file. A changed destination must not already exist." />
          {confirmPaths && <div className="text-xs text-orange-300 bg-orange-500/5 border border-orange-500/30 rounded-lg p-3 short:col-span-2 short:p-1.5" role="status">
            Copy the current settings or presets to the changed destinations above and use those copies?
            The originals remain in place. Existing model files and Python environments are not moved.
          </div>}
          {pathBlockReason && <div className="text-[11px] text-orange-400 short:col-span-2">{pathBlockReason}</div>}
          {agentInstalled && <div className="text-[11px] text-orange-400 short:col-span-2">
            Installed autostart can contain saved paths. Remove and reinstall it after changing paths; saving here does not update it.
          </div>}
          <div className="flex items-center gap-3 short:col-span-2">
            <button onClick={() => void handleSavePaths()}
              disabled={!pathsChanged || pathsInvalid || pathsBusy || savingDefaults || busy || pathBlockReason !== null || !engine}
              className={`px-4 py-2 short:py-1 text-xs font-semibold text-zinc-950 rounded-lg disabled:bg-zinc-800 disabled:text-zinc-500 ${confirmPaths ? "bg-orange-500 hover:bg-orange-400" : "bg-sky-500 hover:bg-sky-400"}`}>
              {pathsBusy ? "Saving…" : confirmPaths ? "Confirm copy and save paths" : "Save paths"}
            </button>
            {confirmPaths && <button disabled={pathsBusy} onClick={() => setConfirmPaths(null)}
              className="text-xs text-zinc-400 hover:text-zinc-200 disabled:opacity-50">Cancel confirmation</button>}
          </div>
        </div>
      ) : <div className="text-xs text-zinc-500">{pathError ? "Paths could not be loaded." : "Loading…"}</div>}
      {pathError && <div className="text-xs text-rose-400 mt-3 short:mt-1.5" role="alert"><FullText lines={2} text={pathError} /></div>}
      {pathNote && <div className="text-xs text-cyan-300 mt-3 short:mt-1.5" role="status"><FullText lines={2} text={pathNote} /></div>}
      {(refreshFailed || (!paths && pathError)) && <button disabled={pathsBusy} onClick={retryPathRefresh}
        className="text-xs text-sky-400 hover:text-sky-300 mt-2 short:mt-1.5 disabled:opacity-50">Retry refresh</button>}
      <div className="mt-4 border-t border-zinc-800/60 pt-3 space-y-1 short:mt-1.5 short:pt-1.5 short:space-y-0">
        {loggingStatus?.log_dir ? (
          <dl className="short:flex short:items-baseline short:gap-2">
            <dt className="text-[11px] text-zinc-400 shrink-0">Log folder</dt>
            <dd className="min-w-0 text-xs text-zinc-300 mono select-text"><FullText stop="cut" text={loggingStatus.log_dir} /></dd>
          </dl>
        ) : <div className="text-xs text-zinc-500">{loggingStatus === undefined ? "Loading log folder…"
          : loggingStatus === null ? "Log folder status could not be read." : "Log folder unavailable."}</div>}
        {loggingStatus?.file_log === false && (
          <div className="text-[11px] text-orange-400" role="status">File logging is unavailable for this session.</div>
        )}
      </div>
    </SectionCard>
  );
}

function PathField({ name, label, value, onChange, disabled, error, hint }: {
  name: keyof PathSettings;
  label: string;
  value: string;
  onChange: (name: keyof PathSettings, value: string) => void;
  disabled: boolean;
  error: string | null;
  hint: string;
}) {
  return (
    <div>
      <label htmlFor={`path-${name}`} className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">{label}</label>
      <input id={`path-${name}`} type="text" value={value} spellCheck={false}
        onChange={(event) => onChange(name, event.target.value)} disabled={disabled}
        aria-invalid={error !== null} aria-describedby={`path-${name}-hint`}
        className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 short:py-1 text-xs mono disabled:opacity-50 ${error ? "border-rose-500/50" : "border-zinc-800"}`} />
      <div id={`path-${name}-hint`} className={`text-[10px] mt-1 short:mt-0.5 ${error ? "text-rose-400" : "text-zinc-500"}`}>
        <FullText stop="cut" lines={2} text={error ?? hint} />
      </div>
    </div>
  );
}

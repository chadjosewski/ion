import { useId } from "react";
import type { Dispatch, JSX, ReactNode, SetStateAction } from "react";
import type { Settings as AppSettings } from "../../api/tauri";
import { NonLoopbackWarning } from "../../components/BindConfirmation";
import { ExtensionControls } from "../../components/ExtensionControls";
import { EXTRA_ARGS_EXAMPLE, ExtraArgsField } from "../../components/ExtraArgsField";
import { CTX_SIZE, GPU_LAYERS, IntField, PORT, THREADS } from "../../components/IntField";
import { IonDefaultControl, IonDefaultsNotice } from "../../components/IonDefaults";
import { MlxAccessNotice } from "../../components/MlxChatConnection";
import { MlxOptionsFields } from "../../components/MlxOptionsFields";
import { SettingsConflictNotice } from "../../components/SettingsConflictNotice";
import { WebPagesField } from "../../components/WebPagesField";
import { FullText } from "../../components/ui/FullText";
import { HelpTip } from "../../components/ui/HelpTip";
import type { FieldConflict } from "../../lib/settingsEdits";
import { SectionCard } from "./SectionCard";

/** A switch on the engine's heading line, with its help and an optional short hint after it. */
function HeadingSwitch({ label, on, onChange, hint, children }: {
  label: string;
  on: boolean;
  onChange: (on: boolean) => void;
  hint?: string;
  children: ReactNode;
}): JSX.Element {
  const hintId = useId();
  return (
    <div className="flex min-w-0 items-center gap-2">
      <div className="shrink-0 text-[11px] text-zinc-400">{label}</div>
      <HelpTip label={label}>{children}</HelpTip>
      <button
        type="button"
        role="switch"
        aria-checked={on}
        aria-label={label}
        aria-describedby={hint ? hintId : undefined}
        onClick={() => onChange(!on)}
        className={`relative flex-shrink-0 w-9 h-5 rounded-full border transition-colors ${
          on ? "bg-sky-500 border-sky-400" : "bg-zinc-800 border-zinc-700"
        }`}
      >
        <span
          className={`absolute top-0.5 left-0.5 w-3.5 h-3.5 rounded-full transition-transform ${
            on ? "translate-x-4 bg-zinc-950" : "bg-zinc-500"
          }`}
        />
      </button>
      {hint && <span id={hintId} className="min-w-0 text-[10px] text-zinc-500"><FullText stop="cut" text={hint} /></span>}
    </div>
  );
}

/** The host, port and engine options every launch starts from, and Save defaults. */
export function ServerDefaults({ settings, setSettings, isLlama, isMlx, savingDefaults, pathsBusy, ionDefaultBusy, hasInvalid,
  reportValidity, invalidFields, onSave, conflict, onChooseConflict, onIonDefault }: {
  settings: AppSettings | null;
  setSettings: Dispatch<SetStateAction<AppSettings | null>>;
  isLlama: boolean;
  isMlx: boolean;
  savingDefaults: boolean;
  pathsBusy: boolean;
  ionDefaultBusy: boolean;
  hasInvalid: boolean;
  reportValidity: (name: string, valid: boolean) => void;
  /** The invalid fields' names: the launch policy controls' picker marks the row holding one. */
  invalidFields: ReadonlySet<string>;
  onSave: () => void;
  /** The fields the last save left to choose for; Save defaults waits for every choice. */
  conflict: { open: FieldConflict[]; baseKnown: boolean } | null;
  onChooseConflict: (field: FieldConflict, choice: "theirs" | "mine") => void;
  /** Use ion default wrote `value` for `field`. */
  onIonDefault: (field: "ctx_size" | "n_gpu_layers", value: number) => void;
}): JSX.Element {
  return (
    <SectionCard title="Server defaults" action={settings && (
      <button
        onClick={onSave}
        disabled={hasInvalid || savingDefaults || pathsBusy || ionDefaultBusy || conflict !== null}
        className="px-4 py-2 short:py-1 text-xs bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded-lg"
      >
        {savingDefaults ? "Saving…" : "Save defaults"}
      </button>
    )}>
      {isLlama && <IonDefaultsNotice />}
      {settings ? (
        <div className="space-y-3 short:space-y-1.5">
          {conflict && <SettingsConflictNotice open={conflict.open} baseKnown={conflict.baseKnown}
            disabled={hasInvalid || savingDefaults || pathsBusy || ionDefaultBusy} onChoose={onChooseConflict} />}
          <div className="grid grid-cols-[2fr_1fr_4fr] gap-3">
            <div>
              <label className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">Host</label>
              <input
                type="text"
                value={settings.default_host}
                onChange={(e) =>
                  setSettings({ ...settings, default_host: e.target.value })
                }
                className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 short:py-1 text-xs mono"
              />
            </div>
            <div>
              <label className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">Port</label>
              <IntField
                name="default_port"
                bounds={PORT}
                value={settings.default_port}
                onChange={(port) => {
                  if (port !== null) setSettings({ ...settings, default_port: port });
                }}
                onValidity={reportValidity}
              />
            </div>
            <div className="min-w-0">
              <WebPagesField
                id="allowed-web-pages"
                value={settings.allowed_web_pages}
                onChange={(allowed_web_pages) => setSettings({ ...settings, allowed_web_pages })}
                onValidity={reportValidity}
              />
            </div>
          </div>
          <NonLoopbackWarning host={settings.default_host} isMlx={isMlx} />
          {isMlx && <MlxAccessNotice />}
          {isLlama && (
            <div className="pt-3 border-t border-zinc-800/60 space-y-3 short:pt-1.5 short:space-y-1.5">
              {/* The engine's heading shares its line with its switches, near it so their help opens inside the window. */}
              <div className="flex items-center gap-6">
                <div className="text-[11px] uppercase tracking-wider text-zinc-500">
                  llama.cpp
                </div>
                <HeadingSwitch label="Recommended flags" on={settings.recommended_flags}
                  onChange={(recommended_flags) => setSettings({ ...settings, recommended_flags })}>
                  Adds flash attention (<span className="mono">--flash-attn on</span>), mmap
                  off (<span className="mono">--load-mode none</span>, or{" "}
                  <span className="mono">--no-mmap</span> on older builds) and the log prefix
                  (<span className="mono">--log-prefix</span>), each in the form this
                  llama-server's <span className="mono">--help</span> lists. Off, ion adds
                  none of them; it still reads <span className="mono">--help</span> when it
                  needs this llama-server's option list, for example to check a server that
                  listens beyond this computer. Extra arguments come after them and win.
                </HeadingSwitch>
                <HeadingSwitch label="Usage figures" on={settings.metrics} hint="for monitoring tools, read with the API key"
                  onChange={(metrics) => setSettings({ ...settings, metrics })}>
                  Lets a monitoring tool such as Prometheus read how much the server is used
                  and how fast it answers, at <span className="mono">/metrics</span>. The tool
                  needs the API key: <span className="text-zinc-300">Copy API key</span> on
                  Home, while a server runs. The figures hold no text of the requests.
                  Passes <span className="mono">--metrics</span> from the next start, when this
                  llama-server's <span className="mono">--help</span> lists it.
                </HeadingSwitch>
              </div>
              <div className="grid grid-cols-3 gap-3">
                <div>
                  <label className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">Context size</label>
                  <IntField
                    name="ctx_size"
                    bounds={CTX_SIZE}
                    value={settings.ctx_size}
                    onChange={(ctx_size) => setSettings({ ...settings, ctx_size })}
                    onValidity={reportValidity}
                  />
                  <IonDefaultControl field="ctx_size" value={settings.ctx_size} disabled={savingDefaults || pathsBusy}
                    onValue={(ctx_size) => onIonDefault("ctx_size", ctx_size)} />
                </div>
                <div>
                  <label className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">GPU layers</label>
                  <IntField
                    name="n_gpu_layers"
                    bounds={GPU_LAYERS}
                    value={settings.n_gpu_layers}
                    onChange={(n_gpu_layers) => setSettings({ ...settings, n_gpu_layers })}
                    onValidity={reportValidity}
                  />
                  <IonDefaultControl field="n_gpu_layers" value={settings.n_gpu_layers} disabled={savingDefaults || pathsBusy}
                    onValue={(n_gpu_layers) => onIonDefault("n_gpu_layers", n_gpu_layers)} />
                </div>
                <div>
                  <label className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">Threads</label>
                  <IntField
                    name="threads"
                    bounds={THREADS}
                    value={settings.threads}
                    placeholder="auto"
                    onChange={(threads) => setSettings({ ...settings, threads })}
                    onValidity={reportValidity}
                  />
                </div>
              </div>
              <div>
                <label className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">Extra arguments</label>
                <ExtraArgsField
                  value={settings.extra_args}
                  placeholder={EXTRA_ARGS_EXAMPLE}
                  onChange={(extra_args) => setSettings({ ...settings, extra_args })}
                  onValidity={reportValidity}
                  clamp
                  everySetup
                />
              </div>
            </div>
          )}
          {isMlx && <MlxOptionsFields options={settings} onChange={(patch) => setSettings({ ...settings, ...patch })}
            onValidity={reportValidity} defaults />}
          <ExtensionControls
            scope="settings"
            values={settings.extensions}
            onChange={(extensions) => setSettings({ ...settings, extensions })}
            onValidity={reportValidity}
            bounded
            invalid={invalidFields}
          />
        </div>
      ) : (
        <div className="text-xs text-zinc-500">Loading…</div>
      )}
    </SectionCard>
  );
}

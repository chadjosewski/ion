import type { JSX } from "react";
import type { AutostartStatus, Decision, PolicyStopStatus, Preset, UnitState } from "../../api/tauri";
import { DecisionPanel } from "../../components/DecisionPanel";
import { PolicyStopNotice } from "../../components/PolicyStopNotice";
import { FullText } from "../../components/ui/FullText";
import { useShortWindow } from "../../lib/shortWindow";
import { SectionCard } from "./SectionCard";

/** The launcher's exit code for a launch refused before start (SDD-01 FR-16): by a launch policy, or
 *  again at every launch while a policy stop stands. */
const EXIT_REFUSED = 6;
/** The launcher's exit code for a preset ion refuses to start as it is: network access or options nobody
 *  confirmed, or a key ion does not allow (SDD-01 FR-16). */
const EXIT_PRESET_REFUSED = 4;
/** The launcher's exit code for a run a launch policy extension stopped (SDD-01 FR-16). */
const EXIT_POLICY_STOP = 7;

const ROSE_NOTE = "text-[11px] text-rose-400 bg-rose-500/5 border border-rose-500/20 rounded p-2 mb-2 short:mb-1.5 short:p-1.5";
const ORANGE_NOTE = "text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 short:p-1.5";

const REBIND_BUTTON = "shrink-0 px-2 py-0.5 text-[11px] bg-orange-500/10 hover:bg-orange-500/20 text-orange-300 border border-orange-500/30 rounded disabled:opacity-50";

/** Login auto-start: install or remove it, its state, and why it failed or waits. Each note is held
 *  to a few lines, fewer in a short window, its whole text on focus, so the section is as high for long
 *  texts as for short, and holds every note at once. */
export function Autostart({ agent, unread, busy, pathsBusy, presetsLoaded, presetError, presets, defaultPreset, pendingInstall, installNote,
  rebindNote, installDecision, launcherRefusal, policyStop, policyStopError, acknowledgeError, policyStopRefreshing, acknowledging,
  onInstall, onRemove, onRecovery, onTaskStatus, onRebind, onAcknowledge, onRefreshPolicyStop, onRetryPresets }: {
  agent: AutostartStatus | null;
  /** The status could not be read: the page's error says why, or the note of a refused install. */
  unread: boolean;
  busy: boolean;
  pathsBusy: boolean;
  presetsLoaded: boolean;
  presetError: string | null;
  /** The saved presets: the bound preset is named by its current name. */
  presets: Preset[];
  defaultPreset: Preset | undefined;
  pendingInstall: boolean;
  installNote: string | null;
  rebindNote: string | null;
  installDecision: Decision | null;
  launcherRefusal: string | null;
  policyStop: PolicyStopStatus | null;
  policyStopError: string | null;
  acknowledgeError: string | null;
  policyStopRefreshing: boolean;
  acknowledging: boolean;
  onInstall: () => void;
  onRemove: () => void;
  onRecovery: (enabled: boolean) => void;
  onTaskStatus: (stop?: boolean) => void;
  onRebind: () => void;
  onAcknowledge: () => void;
  onRefreshPolicyStop: () => void;
  onRetryPresets: () => void;
}): JSX.Element {
  const lines = useShortWindow() ? 1 : 2;
  const help = agent && agent.kind !== "unsupported" && (
    <>
      {agent.kind === "scheduledtask" ? "Task Scheduler" : agent.kind === "systemd" ? "systemd" : "launchd"} runs
      the saved preset without an ion window. Service state does not establish model readiness.
      Remove stops the owned service and disables future sign-in starts.
    </>
  );
  // Why the installed systemd unit is failing, and what to do about it.
  const failure =
    agent?.installed && agent.unit && isFailing(agent.unit)
      ? describeFailure(agent, agent.unit, launcherRefusal)
      : null;
  const unconfirmed = agent?.installed && agent.unconfirmed_options?.length ? unconfirmedNote(agent, presets, agent.unconfirmed_options) : null;
  // The last install's refusal or note, or Stop's. It shows even when the status could not be read.
  const installAnswer = (
    <>
      {installDecision && <div className="mb-4 short:mb-1.5"><DecisionPanel decision={installDecision} /></div>}
      {installNote && (
        <div className="text-[11px] text-cyan-300 bg-cyan-500/5 border border-cyan-500/20 rounded p-2 mb-2 short:mb-1.5 short:p-1.5">
          <FullText lines={lines} text={installNote} />
        </div>
      )}
    </>
  );

  return (
    <SectionCard title="Auto-start on login" help={help}>
      {agent ? (
        <>
          <div className="flex items-center justify-between gap-4 mb-3 short:mb-1.5">
            <div className="min-w-0">
              <div className="text-sm">
                {agent.installed ? (
                  <span className="text-cyan-400">Installed</span>
                ) : (
                  <span className="text-zinc-500">Not installed</span>
                )}
                {agent.installed && agent.kind === "systemd" && (
                  <UnitBadge unit={agent.unit} />
                )}
                {agent.installed && (agent.kind === "scheduledtask" || agent.kind === "launchagent") && (
                  <TaskBadge agent={agent} />
                )}
              </div>
              <div className="text-[11px] text-zinc-500 mt-0.5">
                <FullText stop="cut" text={agent.installed
                  ? `Bound to preset: ${boundName(agent, presets)}`
                  : agent.kind === "systemd"
                  ? "Installs a systemd user unit that starts your default preset on login"
                  : agent.kind === "launchagent"
                  ? "Installs a macOS LaunchAgent that starts your default preset on login"
                  : agent.kind === "scheduledtask"
                  ? "Installs a Windows scheduled task that starts your default preset at sign-in"
                  : "Auto-start is not supported on this platform"} />
              </div>
            </div>
            {agent.installed ? (
              <button
                onClick={onRemove}
                disabled={busy || pathsBusy}
                className="shrink-0 px-3 py-1.5 short:py-1 text-xs bg-rose-500/10 hover:bg-rose-500/20 text-rose-400 rounded border border-rose-500/30 disabled:opacity-50"
              >
                {busy ? "Removing…" : "Remove"}
              </button>
            ) : (
              <button
                onClick={onInstall}
                disabled={busy || pathsBusy || !presetsLoaded || !defaultPreset || agent.kind === "unsupported" || agent.problem === "not_ions"}
                className={`shrink-0 px-3 py-1.5 short:py-1 text-xs disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded ${
                  pendingInstall
                    ? "bg-orange-500 hover:bg-orange-400"
                    : "bg-sky-500 hover:bg-sky-400"
                }`}
              >
                {busy ? "Installing…" : pendingInstall ? "Confirm install" : "Install"}
              </button>
            )}
          </div>
          {agent.installed && (
            <label className="flex items-center gap-2 text-xs text-zinc-300 mb-3 short:mb-1.5">
              <input type="checkbox" checked={agent.recovery} disabled={busy || pathsBusy}
                onChange={(e) => onRecovery(e.currentTarget.checked)}
                className="accent-sky-500" />
              Restart the server after a crash
            </label>
          )}
          {agent.kind !== "unsupported" && (
            <div className="flex gap-2 mb-3 short:mb-1.5">
              <button type="button" onClick={() => onTaskStatus()} disabled={busy || pathsBusy}
                className="px-3 py-1.5 short:py-1 text-xs bg-zinc-800 hover:bg-zinc-700 border border-zinc-700 rounded disabled:opacity-50">
                Refresh status
              </button>
              {agent.installed && (
                <button type="button" onClick={() => onTaskStatus(true)} disabled={busy || pathsBusy}
                  className="px-3 py-1.5 short:py-1 text-xs text-rose-400 bg-rose-500/10 hover:bg-rose-500/20 border border-rose-500/30 rounded disabled:opacity-50">
                  {agent.kind === "scheduledtask" ? "Stop task" : "Stop service"}
                </button>
              )}
            </div>
          )}
          {agent.problem === "not_ions" && (
            <div role="alert" className={`${ORANGE_NOTE} mb-2 short:mb-1.5`}>
              <FullText lines={3} text={`The task "${agent.label}" in Task Scheduler is not the one ion installed, so ion does not change it. To use auto-start, delete that task in Task Scheduler (choose Export there first to keep a copy), choose Refresh status, then Install.`} />
            </div>
          )}
          {agent.problem === "missing" && (
            <div role="alert" className={`${ORANGE_NOTE} mb-2 short:mb-1.5 flex items-start gap-2`}>
              <FullText lines={3} text={`Auto-start was installed, but its task "${agent.label}" is no longer in Task Scheduler, so no server starts at sign-in. ${presetsLoaded && !defaultPreset ? "Set a default preset, then choose" : "Choose"} Install to register it again, or Keep off to clear ion's record of it.`} />
              <button type="button" onClick={onRemove} disabled={busy || pathsBusy}
                className="shrink-0 px-2 py-0.5 text-[11px] bg-orange-500/10 hover:bg-orange-500/20 text-orange-300 border border-orange-500/30 rounded disabled:opacity-50">
                Keep off
              </button>
            </div>
          )}
          {agent.installed && agent.unit && waitsForFiles(agent.unit) && (
            <div className={`${ORANGE_NOTE} mb-2 short:mb-1.5`}>
              <FullText lines={3} text={waitNote(agent, agent.unit)}>
                {waitNote(agent, agent.unit, true)}
              </FullText>
            </div>
          )}
          {unconfirmed !== null && (
            <div role="alert" data-autostart-unconfirmed className={`${ORANGE_NOTE} mb-2 short:mb-1.5`}>
              <FullText lines={3} text={unconfirmed} />
            </div>
          )}
          {lastRunFailed(agent) && !(unconfirmed !== null && agent.failed_exit_code === EXIT_PRESET_REFUSED) && (
            <div className={ROSE_NOTE}>
              <FullText lines={2} text={failedRunNote(agent.failed_exit_code!)} />
            </div>
          )}
          {failure && (
            <div className={ROSE_NOTE}>
              <FullText lines={3} text={`${failure.what} See journalctl --user -u ${agent.label}, ${failure.todo}.`}>
                {failure.what} See{" "}
                <span className="mono">journalctl --user -u {agent.label}</span>, {failure.todo}.
              </FullText>
            </div>
          )}
          {agent.conflict && (
            <div className={`${ORANGE_NOTE} mb-2 short:mb-1.5`}>
              <FullText lines={lines} text={`${agent.conflict}${!agent.installed && pendingInstall ? " Click Confirm install to install ion's unit anyway." : ""}`} />
            </div>
          )}
          <PolicyStopNotice
            stop={policyStop}
            error={policyStopError}
            acknowledgeError={acknowledgeError}
            refreshing={policyStopRefreshing || pathsBusy}
            onRefresh={onRefreshPolicyStop}
            busy={acknowledging}
            onAcknowledge={onAcknowledge}
          />
          {installAnswer}
          {presetError ? (
            <div role="alert" className="flex items-start gap-2 text-[11px] text-rose-400 bg-rose-500/5 border border-rose-500/20 rounded p-2 short:p-1.5">
              <FullText lines={lines} text={`Could not load saved presets: ${presetError}`} />
              <button type="button" onClick={onRetryPresets} disabled={pathsBusy}
                className="shrink-0 underline disabled:opacity-50">Retry presets</button>
            </div>
          ) : !presetsLoaded ? (
            <div role="status" className="text-[11px] text-zinc-500">Loading saved presets…</div>
          ) : !defaultPreset && !agent.installed && !agent.problem && (
            <div className={ORANGE_NOTE}>
              Set a default preset first — auto-start needs to know which model to load at
              login.
            </div>
          )}
          {presetsLoaded && !presetError && isOrphan(agent, presets) ? (
            <div data-autostart-orphan className={`${ORANGE_NOTE} mt-2 short:mt-1.5 flex items-start gap-2`}>
              <FullText lines={3} text={`Auto-start is bound to "${boundName(agent, presets)}", a preset that no longer exists, so it will not start a server. ${defaultPreset ? `Re-bind it to the default, "${defaultPreset.name}", or remove it.` : "Set a default preset to re-bind it, or remove it."}`} />
              {defaultPreset && (
                <button type="button" onClick={onRebind} disabled={busy || pathsBusy} className={REBIND_BUTTON}>Re-bind to default</button>
              )}
              <button type="button" onClick={onRemove} disabled={busy || pathsBusy}
                className="shrink-0 px-2 py-0.5 text-[11px] bg-rose-500/10 hover:bg-rose-500/20 text-rose-400 border border-rose-500/30 rounded disabled:opacity-50">
                Remove
              </button>
            </div>
          ) : presetsLoaded && agent.installed && defaultPreset && !boundToDefault(agent, defaultPreset) && (
            <div className={`${ORANGE_NOTE} mt-2 short:mt-1.5 flex items-start gap-2`}>
              <FullText lines={3} text={`${mismatch(agent, presets, defaultPreset)} If the auto-start server is running, stop it first, then choose Re-bind to default.`} />
              <button type="button" onClick={onRebind} disabled={busy || pathsBusy} className={REBIND_BUTTON}>Re-bind to default</button>
            </div>
          )}
          {rebindNote && (
            <div role="status" className={`${ORANGE_NOTE} mt-2 short:mt-1.5`}>
              <FullText lines={lines} text={rebindNote} />
            </div>
          )}
          <div className="mt-3 text-[10px] text-zinc-600 mono short:mt-1.5">
            <FullText stop="cut" text={agent.path} />
          </div>
        </>
      ) : unread ? (
        <>
          {installAnswer}
          <div className="flex items-center justify-between gap-4 text-xs text-zinc-500">
            The auto-start status could not be read.
            <button type="button" onClick={() => onTaskStatus()} disabled={busy || pathsBusy}
              className="px-3 py-1.5 short:py-1 text-xs text-zinc-100 bg-zinc-800 hover:bg-zinc-700 border border-zinc-700 rounded disabled:opacity-50">
              Refresh status
            </button>
          </div>
        </>
      ) : (
        <div className="text-xs text-zinc-500">Loading…</div>
      )}
    </SectionCard>
  );
}

/** Whether auto-start serves the default preset. The binding keeps the preset's name from when it was
 *  bound, so the ids are compared; a status without an id (an older binding) falls back to the name. */
function boundToDefault(agent: AutostartStatus, preset: Preset): boolean {
  return agent.bound_preset_id != null ? agent.bound_preset_id === preset.id : agent.bound_preset_name === preset.name;
}

/** Whether the installed auto-start is bound to a preset none of the loaded `presets` is: deleted, or
 *  left behind when another presets file was chosen. A status without an id cannot tell. */
function isOrphan(agent: AutostartStatus, presets: Preset[]): boolean {
  return agent.installed && agent.bound_preset_id != null && !presets.some((p) => p.id === agent.bound_preset_id);
}

/** The bound preset's name now: the binding stores the name from when it was bound, so a preset renamed
 *  since is found by its id. Without that preset (deleted, or an older binding without an id) the stored
 *  name stands. */
function boundName(agent: AutostartStatus, presets: Preset[]): string {
  const bound = agent.bound_preset_id != null ? presets.find((p) => p.id === agent.bound_preset_id) : undefined;
  return bound?.name ?? agent.bound_preset_name ?? "unknown";
}

/** Which preset auto-start is bound to, by its current name as the "Bound to preset" line shows it,
 *  against the default; two presets can share a name. */
function mismatch(agent: AutostartStatus, presets: Preset[], preset: Preset): string {
  const name = boundName(agent, presets);
  return name === preset.name
    ? `Auto-start is bound to another preset named "${preset.name}", not the default.`
    : `Auto-start is bound to "${name}" but the default preset is now "${preset.name}".`;
}

/** Why the bound preset does not start at sign-in, and how to put that right: once, as the answer is
 *  kept with the preset. */
function unconfirmedNote(agent: AutostartStatus, presets: Preset[], options: string[]): string {
  return `ion does not start "${boundName(agent, presets)}" at sign-in: it turns on ${options.join(", ")}, and nobody has confirmed that. `
    + "Choose it on Home, press Start and confirm once.";
}

/** What a failed scheduled-task or LaunchAgent run means for the next sign-in. A launch a launch policy
 *  refused or stopped is no failure that a sign-in clears: the launcher refuses it again until the policy
 *  allows it, the stop is acknowledged or the configuration changes. */
function failedRunNote(code: number): string {
  if (code === EXIT_POLICY_STOP) {
    return `A launch policy stopped the last auto-start run (exit code ${code}). Auto-start refuses that launch, at sign-in too, until you acknowledge the stop or change the preset; Fit check on Home shows what the policy allows.`;
  }
  if (code === EXIT_REFUSED) {
    return `A launch policy refused the last auto-start run before it started (exit code ${code}). Sign-in launches are refused the same way while the policy refuses this preset or a policy stop stands; Fit check on Home shows what the policy allows, and ion's log records why.`;
  }
  if (code === EXIT_PRESET_REFUSED) {
    return `ion refused the last auto-start run before it started (exit code ${code}), and refuses it at sign-in too until the preset is put right. Start it on Home to see what it needs; ion's log records why.`;
  }
  return `The last auto-start run failed (exit code ${code}) and the server stays stopped until your next sign-in. ion's log records why.`;
}

/** Why ion's unit waits, and for how long; `marked` sets the journalctl command in mono. */
function waitNote(agent: AutostartStatus, unit: UnitState, marked: true): JSX.Element;
function waitNote(agent: AutostartStatus, unit: UnitState, marked?: false): string;
function waitNote(agent: AutostartStatus, unit: UnitState, marked = false): string | JSX.Element {
  const why = unit.sub_state === "start-pre"
    ? "The unit is waiting for llama-server and the model to appear, e.g. for their drive to be mounted, and starts the server once they are there."
    : startGaveUp(unit)
    ? "llama-server or the model did not appear in time, so systemd starts the unit again in a moment."
    : `The unit's last start ended (${unit.result}) before llama-server ran, so systemd starts it again in a moment.`;
  const wait = `Each start waits up to ${waitTime(agent)}, and systemd tries a few starts before it gives up.`;
  const command = `journalctl --user -u ${agent.label}`;
  if (!marked) return `${why} ${wait} See ${command}.`;
  return <>{why} {wait} See <span className="mono">{command}</span>.</>;
}

/** ion's unit waits for llama-server and the model: in ExecStartPre, or for its next start
 *  after one that ended before llama-server ran, e.g. one that gave up on them. */
function waitsForFiles(unit: UnitState): boolean {
  return unit.sub_state === "start-pre" || (unit.sub_state === "auto-restart" && !unit.main_started);
}

/** ion's unit failed before llama-server ran: its last start gave up waiting for llama-server
 *  and the model. */
function gaveUpOnFiles(unit: UnitState): boolean {
  return unit.active_state === "failed" && startGaveUp(unit);
}

/** How a start that gave up on its files ends: the wait ran out (exit-code) or systemd's start
 *  timeout cut it short (timeout). A start the start limit refuses keeps the previous start's
 *  result (exit-code after give-ups, signal after a stop), so start-limit-hit is only listed for
 *  completeness. */
const GAVE_UP_RESULTS = ["exit-code", "timeout", "start-limit-hit"];

/** The latest start gave up on llama-server and the model before llama-server ran (as
 *  UnitState::start_gave_up in settings.rs). A stop during the wait (systemctl --user stop) also
 *  ends a start before llama-server runs, with "signal"; that is no give-up. */
function startGaveUp(unit: UnitState): boolean {
  return !unit.main_started && GAVE_UP_RESULTS.includes(unit.result);
}

/** Failed for good, or restarting after the server exited. */
export function isFailing(unit: UnitState): boolean {
  return unit.active_state === "failed" || (unit.sub_state === "auto-restart" && unit.main_started);
}

/** What a failing unit's note says happened, and what to do about it. */
function describeFailure(
  agent: AutostartStatus,
  unit: UnitState,
  refusal: string | null,
): { what: string; todo: string } {
  if (refusal !== null) {
    return {
      what: `Auto-start refused this launch before starting it: ${refusal}`,
      todo: "fix what it names; the unit does not retry a refusal",
    };
  }
  const fixServer = "fix the preset or the binary, then remove and re-install";
  if (unit.active_state !== "failed") {
    return {
      what: `The server exited (${unit.result}) and the unit is restarting it.`,
      todo: fixServer,
    };
  }
  if (gaveUpOnFiles(unit)) {
    return {
      what: `The unit gave up (${unit.result}): llama-server or the model did not appear within ${waitTime(agent)} of its starts.`,
      todo: "mount their drive or point the default preset at a model that exists, then remove and re-install",
    };
  }
  if (unit.main_started) return { what: `The unit failed (${unit.result}).`, todo: fixServer };
  const how =
    unit.result === "signal" ? ": its wait for llama-server and the model was stopped or killed" : "";
  return {
    what: `The unit failed (${unit.result}) before llama-server started${how}.`,
    todo: `then clear its start limit and start it again (systemctl --user reset-failed ${agent.label} && systemctl --user start --no-block ${agent.label}) or remove and re-install`,
  };
}

/** How long each start of the unit waits for its files, e.g. "5 minutes". */
function waitTime(agent: AutostartStatus): string {
  if (agent.file_wait_secs === null) return "a few minutes";
  const minutes = Math.round(agent.file_wait_secs / 60);
  return minutes === 1 ? "1 minute" : `${minutes} minutes`;
}

const BADGE_TONES = {
  cyan: "text-cyan-400 bg-cyan-500/10 border-cyan-500/30",
  orange: "text-orange-400 bg-orange-500/10 border-orange-500/30",
  rose: "text-rose-400 bg-rose-500/10 border-rose-500/30",
  zinc: "text-zinc-400 bg-zinc-800 border-zinc-700",
};

/** The scheduled task's or LaunchAgent's last run failed and it is not running now. */
function lastRunFailed(agent: AutostartStatus): boolean {
  return agent.installed && agent.task_running === false && agent.failed_exit_code != null;
}

/** The scheduled task's or LaunchAgent's state: running, failed (its last run), or not running. */
function TaskBadge({ agent }: { agent: AutostartStatus }) {
  const [label, tone]: [string, keyof typeof BADGE_TONES] =
    agent.task_running == null
      ? ["status unknown", "zinc"]
      : agent.task_running
      ? ["running", "cyan"]
      : lastRunFailed(agent)
      ? [`failed (exit ${agent.failed_exit_code})`, "rose"]
      : ["not running", "zinc"];
  return (
    <span className={`ml-2 text-[10px] uppercase tracking-wider rounded px-1.5 py-0.5 border ${BADGE_TONES[tone]}`}>
      {label}
    </span>
  );
}

/** The systemd unit's real state, from systemctl --user show. */
function UnitBadge({ unit }: { unit: UnitState | null }) {
  const [label, tone]: [string, keyof typeof BADGE_TONES] = !unit
    ? ["state unknown", "zinc"]
    : unit.load_state !== "loaded"
    ? ["not loaded", "orange"]
    : unit.active_state === "failed"
    ? [gaveUpOnFiles(unit) ? "files missing" : "failed", "rose"]
    : waitsForFiles(unit)
    ? ["waiting for files", "orange"]
    : unit.sub_state === "auto-restart"
    ? ["restarting", "orange"]
    : unit.active_state === "active"
    ? ["running", "cyan"]
    : unit.active_state === "activating"
    ? ["starting", "cyan"]
    : unit.unit_file_state.startsWith("enabled")
    ? ["starts at login", "zinc"]
    : [`${unit.active_state}, not enabled`, "orange"];
  return (
    <span
      className={`ml-2 text-[10px] uppercase tracking-wider border rounded px-1.5 py-0.5 ${BADGE_TONES[tone]}`}
    >
      {label}
    </span>
  );
}

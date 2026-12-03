import { formatError } from "../lib/errorText";
import { useEffect, useState } from "react";
import { api, type HerdDefaults, type LaunchPolicyFeatures } from "../api/tauri";
import { HERD_DEFAULT_LABEL, herdDefaultState, showsDefaultsNotice, type HerdDefaultState } from "../lib/fieldStates";
import { useAppStore } from "../store/appStore";

let featuresRequest: Promise<LaunchPolicyFeatures | null> | null = null;
let featuresValue: LaunchPolicyFeatures | null | undefined;

/** Capabilities are fixed for the app's run. Cache the first successful answer. */
export function loadLaunchPolicyFeatures(): Promise<LaunchPolicyFeatures | null> {
  featuresRequest ??= api.getLaunchPolicyFeatures().then((value) => {
    featuresValue = value;
    return value;
  }, () => {
    // Unknown capabilities hide optional hints. Backend launch and save checks still apply.
    // Let a later mount retry the lookup.
    featuresRequest = null;
    return null;
  });
  return featuresRequest;
}

export function useLaunchPolicyFeatures(): LaunchPolicyFeatures | null {
  const [features, setFeatures] = useState<LaunchPolicyFeatures | null>(() => featuresValue ?? null);
  useEffect(() => {
    let current = true;
    loadLaunchPolicyFeatures().then((value) => { if (current) setFeatures(value); });
    return () => { current = false; };
  }, []);
  return features;
}

let defaultsRead: { settingsRevision: number; pathsRevision: number } | null = null;

/** Notice and controls share a pending read for the current Settings and paths revision. */
export function useHerdDefaults(enabled: boolean) {
  const defaults = useAppStore((s) => s.herdDefaults);
  const settingsRevision = useAppStore((s) => s.settingsRevision);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  useEffect(() => {
    if (!enabled || (defaultsRead?.settingsRevision === settingsRevision && defaultsRead.pathsRevision === pathsRevision)) return;
    const request = { settingsRevision, pathsRevision };
    defaultsRead = request;
    const previous = useAppStore.getState().herdDefaults;

    const finish = (value: HerdDefaults | null) => {
      if (defaultsRead !== request) return;
      defaultsRead = null;
      const state = useAppStore.getState();
      if (state.settingsRevision !== settingsRevision || state.pathsRevision !== pathsRevision) return;
      // An action such as Dismiss can publish verified defaults while the read is pending.
      if (state.herdDefaults !== previous) return;
      // A failed read clears origin hints until another read verifies them.
      state.setHerdDefaults(value);
    };
    void api.getHerdDefaults().then(finish, () => finish(null));
  }, [enabled, settingsRevision, pathsRevision]);
  return defaults;
}

type SetDefaults = (defaults: HerdDefaults | null) => void;

/** Keep: the field's value becomes the user's; the value itself does not change. */
export async function keepHerdDefault(field: string, setDefaults: SetDefaults): Promise<void> {
  setDefaults(await api.keepSettingValue(field));
}

/** Use Herd default: Settings takes the shipped value again, which the form then shows. */
export async function restoreHerdDefault(field: string, shipped: number, setDefaults: SetDefaults,
  onValue: (value: number) => void): Promise<void> {
  setDefaults(await api.restoreHerdDefault(field));
  onValue(shipped);
}

/** Dismiss: Herd records that the notice was shown. */
export async function dismissDefaultsNotice(setDefaults: SetDefaults): Promise<void> {
  setDefaults(await api.dismissDefaultsNotice());
}

export function HerdDefaultsNoticeView({ busy, error, onDismiss }: {
  busy: boolean;
  error: string | null;
  onDismiss: () => void;
}) {
  return (
    <div className="bg-cyan-500/10 border border-cyan-500/30 text-cyan-300 text-xs rounded-lg p-3 mb-4" role="status">
      <div className="font-semibold">Herd now marks its own defaults</div>
      <div className="mt-1">
        Settings values that still hold the value Herd ships are marked {HERD_DEFAULT_LABEL}. A launch
        policy extension may choose another value for them at launch; nothing stored changes. Choose
        Keep on a field in Settings to make its value yours.
      </div>
      {error && <div className="mt-1 text-rose-400">{error}</div>}
      <button type="button" onClick={onDismiss} disabled={busy}
        className="mt-2 px-3 py-1.5 text-xs rounded-lg border border-current disabled:opacity-50">
        Dismiss
      </button>
    </div>
  );
}

/** The one-time notice that Herd recorded which launch defaults still hold its shipped values.
 *  Shown only when a registered advisor may replace them; Dismiss records that it was shown. */
export function HerdDefaultsNotice() {
  const features = useLaunchPolicyFeatures();
  const defaults = useHerdDefaults(features?.replaces_herd_defaults === true);
  const setDefaults = useAppStore((s) => s.setHerdDefaults);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!showsDefaultsNotice(defaults, features)) return null;
  const dismiss = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await dismissDefaultsNotice(setDefaults);
      setError(null);
    } catch (e) {
      setError(formatError(e, "Herd could not update defaults. Try again."));
    } finally {
      setBusy(false);
    }
  };
  return <HerdDefaultsNoticeView busy={busy} error={error} onDismiss={dismiss} />;
}

/** A field's Herd-default mark with Keep, or Use Herd default, confirmed inline since it
 *  replaces the value. */
export function HerdDefaultControlView({ state, confirming, busy, error, disabled, onKeep, onAsk, onConfirm, onCancel }: {
  state: HerdDefaultState;
  confirming: boolean;
  busy: boolean;
  error: string | null;
  disabled?: boolean;
  onKeep: () => void;
  onAsk: () => void;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const button = "px-2 py-0.5 text-[10px] rounded border disabled:opacity-50";
  return (
    <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[10px]">
      {state.kind === "herd_default" ? (
        <>
          <span className="px-1.5 py-0.5 rounded border border-cyan-500/30 bg-cyan-500/10 text-cyan-300">
            {HERD_DEFAULT_LABEL}
          </span>
          <button type="button" className={`${button} border-zinc-700 text-zinc-300 hover:bg-zinc-800`}
            disabled={disabled || busy} onClick={onKeep}
            title="Make this value yours: a launch policy extension then leaves it as it is.">
            Keep
          </button>
        </>
      ) : confirming ? (
        <>
          <span className="text-orange-300">Replace this value with {state.shipped.toLocaleString()}?</span>
          <button type="button" className={`${button} border-orange-500/40 text-orange-300 hover:bg-orange-500/10`}
            disabled={disabled || busy} onClick={onConfirm}>
            Confirm
          </button>
          <button type="button" className={`${button} border-zinc-700 text-zinc-300 hover:bg-zinc-800`}
            disabled={busy} onClick={onCancel}>
            Cancel
          </button>
        </>
      ) : (
        <button type="button" className={`${button} border-zinc-700 text-zinc-400 hover:bg-zinc-800`}
          disabled={disabled || busy} onClick={onAsk}>
          Use {HERD_DEFAULT_LABEL} ({state.shipped.toLocaleString()})
        </button>
      )}
      {error && <span className="text-rose-400">{error}</span>}
    </div>
  );
}

/** A Settings launch default's Herd-default mark, with Keep (one click: the value does not
 *  change) or Use Herd default (confirmed inline, since it replaces the value). Shown only when
 *  a registered advisor may replace Herd defaults. `onValue` receives a restored value. */
export function HerdDefaultControl({ field, value, disabled, onValue }: {
  field: string;
  value: number | null;
  disabled?: boolean;
  onValue: (value: number) => void;
}) {
  const features = useLaunchPolicyFeatures();
  const defaults = useHerdDefaults(features?.replaces_herd_defaults === true);
  const setDefaults = useAppStore((s) => s.setHerdDefaults);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const state = herdDefaultState(field, value, defaults, features);
  useEffect(() => { setConfirming(false); }, [value]);
  if (!state) return null;
  const run = async (action: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    useAppStore.getState().setHerdDefaultBusy(true);
    try {
      await action();
      useAppStore.getState().bumpSettingsRevision();
      setError(null);
    } catch (e) {
      setError(formatError(e, "Herd could not update defaults. Try again."));
    } finally {
      useAppStore.getState().setHerdDefaultBusy(false);
      setBusy(false);
      setConfirming(false);
    }
  };
  return (
    <HerdDefaultControlView state={state} confirming={confirming} busy={busy} error={error} disabled={disabled}
      onKeep={() => run(() => keepHerdDefault(field, setDefaults))}
      onAsk={() => setConfirming(true)}
      onConfirm={() => { if (state.kind === "user") run(() => restoreHerdDefault(field, state.shipped, setDefaults, onValue)); }}
      onCancel={() => setConfirming(false)} />
  );
}

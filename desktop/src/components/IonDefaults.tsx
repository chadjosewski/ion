import { formatError } from "../lib/errorText";
import { useEffect, useState } from "react";
import { api, type IonDefaults, type LaunchPolicyFeatures } from "../api/tauri";
import { ION_DEFAULT_LABEL, ionDefaultState, showsDefaultsNotice, type IonDefaultState } from "../lib/fieldStates";
import { useShortWindow } from "../lib/shortWindow";
import { useAppStore } from "../store/appStore";
import { FullText } from "./ui/FullText";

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
export function useIonDefaults(enabled: boolean) {
  const defaults = useAppStore((s) => s.ionDefaults);
  const settingsRevision = useAppStore((s) => s.settingsRevision);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  useEffect(() => {
    if (!enabled || (defaultsRead?.settingsRevision === settingsRevision && defaultsRead.pathsRevision === pathsRevision)) return;
    const request = { settingsRevision, pathsRevision };
    defaultsRead = request;
    const previous = useAppStore.getState().ionDefaults;

    const finish = (value: IonDefaults | null) => {
      if (defaultsRead !== request) return;
      defaultsRead = null;
      const state = useAppStore.getState();
      if (state.settingsRevision !== settingsRevision || state.pathsRevision !== pathsRevision) return;
      // An action such as Dismiss can publish verified defaults while the read is pending.
      if (state.ionDefaults !== previous) return;
      // A failed read clears origin hints until another read verifies them.
      state.setIonDefaults(value);
    };
    void api.getIonDefaults().then(finish, () => finish(null));
  }, [enabled, settingsRevision, pathsRevision]);
  return defaults;
}

type SetDefaults = (defaults: IonDefaults | null) => void;

/** Keep: the field's value becomes the user's; the value itself does not change. */
export async function keepIonDefault(field: string, setDefaults: SetDefaults): Promise<void> {
  setDefaults(await api.keepSettingValue(field));
}

/** Use ion default: Settings takes the shipped value again, which the form then shows. */
export async function restoreIonDefault(field: string, shipped: number, setDefaults: SetDefaults,
  onValue: (value: number) => void): Promise<void> {
  setDefaults(await api.restoreIonDefault(field));
  onValue(shipped);
}

/** Dismiss: ion records that the notice was shown. */
export async function dismissDefaultsNotice(setDefaults: SetDefaults): Promise<void> {
  setDefaults(await api.dismissDefaultsNotice());
}

const NOTICE_BODY = `Settings values that still hold the value ion ships are marked ${ION_DEFAULT_LABEL}. A launch \
policy extension may choose another value for them at launch; nothing stored changes. Choose \
Keep on a field in Settings to make its value yours.`;

export function IonDefaultsNoticeView({ busy, error, onDismiss, short = false }: {
  busy: boolean;
  error: string | null;
  onDismiss: () => void;
  /** The window is short (`useShortWindow`). */
  short?: boolean;
}) {
  return (
    <div className="bg-cyan-500/10 border border-cyan-500/30 text-cyan-300 text-xs rounded-lg p-3 mb-4 flex items-start gap-3 short:mb-1.5 short:items-center short:p-1.5" role="status">
      {/* Dismiss sits beside the text, the body is held to two lines and a Dismiss error to the rest of
          the title's line, so the notice is as high with an error as without. In a short window the
          body is held to the title's line too, after the error. */}
      <div className="min-w-0 flex-1">
        <div className="flex min-w-0 items-baseline gap-2">
          <div className="shrink-0 font-semibold">ion now marks its own defaults</div>
          {error && <FullText lines={1} className="text-rose-400" text={error} />}
          {short && <FullText lines={1} text={NOTICE_BODY} />}
        </div>
        {!short && (
          <div className="mt-1">
            <FullText lines={2} text={NOTICE_BODY} />
          </div>
        )}
      </div>
      <button type="button" onClick={onDismiss} disabled={busy}
        className="shrink-0 px-3 py-1.5 short:py-1 text-xs rounded-lg border border-current disabled:opacity-50">
        Dismiss
      </button>
    </div>
  );
}

/** The one-time notice that ion recorded which launch defaults still hold its shipped values.
 *  Shown only when a registered advisor may replace them; Dismiss records that it was shown. */
export function IonDefaultsNotice() {
  const features = useLaunchPolicyFeatures();
  const defaults = useIonDefaults(features?.replaces_ion_defaults === true);
  const setDefaults = useAppStore((s) => s.setIonDefaults);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const short = useShortWindow();
  if (!showsDefaultsNotice(defaults, features)) return null;
  const dismiss = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await dismissDefaultsNotice(setDefaults);
      setError(null);
    } catch (e) {
      setError(formatError(e, "ion could not update defaults. Try again."));
    } finally {
      setBusy(false);
    }
  };
  return <IonDefaultsNoticeView busy={busy} error={error} onDismiss={dismiss} short={short} />;
}

/** A field's ion-default mark with Keep, or Use ion default, confirmed inline since it
 *  replaces the value. */
export function IonDefaultControlView({ state, confirming, busy, error, disabled, onKeep, onAsk, onConfirm, onCancel }: {
  state: IonDefaultState;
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
    // One line whatever it shows: the question and an error are cut short there, whole on focus.
    <div className="mt-1 flex min-w-0 items-center gap-1.5 text-[10px] [&>button]:shrink-0">
      {state.kind === "ion_default" ? (
        <>
          <span className="shrink-0 px-1.5 py-0.5 rounded border border-cyan-500/30 bg-cyan-500/10 text-cyan-300">
            {ION_DEFAULT_LABEL}
          </span>
          <button type="button" className={`${button} border-zinc-700 text-zinc-300 hover:bg-zinc-800`}
            disabled={disabled || busy} onClick={onKeep}
            title="Make this value yours: a launch policy extension then leaves it as it is.">
            Keep
          </button>
        </>
      ) : confirming ? (
        <>
          <FullText lines={1} className="text-orange-300" text={`Replace this value with ${state.shipped.toLocaleString()}?`} />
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
          Use {ION_DEFAULT_LABEL} ({state.shipped.toLocaleString()})
        </button>
      )}
      {error && <FullText lines={1} className="text-rose-400" text={error} />}
    </div>
  );
}

/** A Settings launch default's ion-default mark, with Keep (one click: the value does not
 *  change) or Use ion default (confirmed inline, since it replaces the value). Shown only when
 *  a registered advisor may replace ion defaults. `onValue` receives a restored value. */
export function IonDefaultControl({ field, value, disabled, onValue }: {
  field: string;
  value: number | null;
  disabled?: boolean;
  onValue: (value: number) => void;
}) {
  const features = useLaunchPolicyFeatures();
  const defaults = useIonDefaults(features?.replaces_ion_defaults === true);
  const setDefaults = useAppStore((s) => s.setIonDefaults);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const state = ionDefaultState(field, value, defaults, features);
  useEffect(() => { setConfirming(false); }, [value]);
  if (!state) return null;
  const run = async (action: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    useAppStore.getState().setIonDefaultBusy(true);
    try {
      await action();
      useAppStore.getState().bumpSettingsRevision();
      setError(null);
    } catch (e) {
      setError(formatError(e, "ion could not update defaults. Try again."));
    } finally {
      useAppStore.getState().setIonDefaultBusy(false);
      setBusy(false);
      setConfirming(false);
    }
  };
  return (
    <IonDefaultControlView state={state} confirming={confirming} busy={busy} error={error} disabled={disabled}
      onKeep={() => run(() => keepIonDefault(field, setDefaults))}
      onAsk={() => setConfirming(true)}
      onConfirm={() => { if (state.kind === "user") run(() => restoreIonDefault(field, state.shipped, setDefaults, onValue)); }}
      onCancel={() => setConfirming(false)} />
  );
}

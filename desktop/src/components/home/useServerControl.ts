import { useEffect, useRef, useState } from "react";
import { api, events, type ServerConfig, type SignInServer } from "../../api/tauri";
import { bindNotStartedText, bindPreviousNotStartedText } from "../BindConfirmation";
import { isLoopbackHost } from "../../lib/bindGuard";
import { giveUpOf, refusedText, type GiveUp } from "../../lib/cardCheck";
import type { CheckQueue } from "../../lib/checkQueue";
import { errorText } from "../../lib/errorText";
import { fileName, setupId, switchTarget, type TopCard } from "../../lib/homeModel";
import { launchPreset, startPreviousConfig, type PresetLaunchOutcome } from "../../lib/presetLaunch";
import { NO_START_OUTCOME, readinessUnknown, useAppStore } from "../../store/appStore";
import { exitView, startStage } from "./StartProgress";
import type { useBindConfirmation } from "./useBindConfirmation";
import type { CardOutcome } from "./useCardOutcome";

async function clearLogBeforeLaunch(): Promise<void> {
  try {
    await api.clearServerLog();
  } catch {
    // Log lines are scoped by server generation and sequence. A failed clear can leave old
    // history visible, and the new launch still records its own lines.
  }
}

/** The panel's Start (a switch while a server Home can switch from runs), Start the previous
 *  configuration and Stop, one at a time, and what they leave to show: the switch's check and stop
 *  (`switchCheck`, `stopping`), the stop's note, the start's `stage` and the last server's exit. Each
 *  works with the configuration, row and callbacks of its click, and what comes of it belongs to that
 *  row (`useCardOutcome`): on another row chosen since, it asks nothing and clears nothing. */
export function useServerControl({
  card, current, currentKey, name, decisionKey, startable, running, signIn, signInConfig, queue, bind,
  outcome: cardOutcome, showGiveUp, clearGiveUp, onSaved, onClearSelection, onServersChanged,
}: {
  card: TopCard;
  /** The panel's configuration and its `stableKey`, of `useConfigDraft`. */
  current: ServerConfig | null;
  currentKey: string;
  /** What the user knows the row by. */
  name: string;
  /** What a kept refusal answers, and whether Start may run, from `cardCheck`. */
  decisionKey: string;
  startable: boolean;
  /** The server the card shows as running, which Stop ends. */
  running: { owner: "managed" | "sign_in" | "autostart" | "external" } | null;
  signIn: SignInServer | null;
  signInConfig: ServerConfig | null;
  queue: CheckQueue;
  bind: ReturnType<typeof useBindConfirmation>;
  outcome: CardOutcome;
  showGiveUp(giveUp: GiveUp): void;
  clearGiveUp(): void;
  /** The card's own `onSaved`, `onClearSelection` and `onServersChanged`. */
  onSaved(): void;
  onClearSelection(): void;
  onServersChanged(): void;
}) {
  const { setError, setStopError, patchOutcome, report, tell, startsHere, elsewhere, moved, endOutcome } = cardOutcome;
  const server = useAppStore((s) => s.server);
  const setServerBusy = useAppStore((s) => s.setServerBusy);
  const clearServerStatus = useAppStore((s) => s.clearServerStatus);
  const inFlight = useRef(false);
  const [switchCheck, setSwitchCheck] = useState<{ headline: string } | null>(null);
  const [stopping, setStopping] = useState<string | null>(null);
  const [request, setRequest] = useState<"checking" | "starting" | null>(null);
  // ion's own server a switch replaces, while the switch runs: its phase is not the start's.
  const replacedId = useRef<number | null>(null);
  const [stopNote, setStopNote] = useState<string | null>(null);
  // A new server under way ends what the last Start left: the card shows that server starting.
  // The server a switch replaces stopping is no new server.
  const seenServer = useRef(server.id);
  // `endOutcome` of the click that is making a server: a row chosen since keeps what it said itself.
  const endOfStart = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (server.phase === "stopped" || server.id === seenServer.current) return;
    seenServer.current = server.id;
    setRequest(null);
    if (endOfStart.current !== null) endOfStart.current();
    else patchOutcome(NO_START_OUTCOME);
    endOfStart.current = null;
  }, [server.id, server.phase, patchOutcome]);

  // The exit of the server ion last stopped, or started, as the card shows it.
  const stopRequested = useRef<number | null>(null);
  const [exit, setExit] = useState<{ id: number; view: ReturnType<typeof exitView> } | null>(null);
  const [exitError, setExitError] = useState<string | null>(null);
  useEffect(() => {
    let disposed = false;
    const subscription = events.onExited((evt) => {
      if (disposed) return;
      // A switch's own stop ends the server it replaces: the Start's steps go on.
      if (!inFlight.current) setRequest(null);
      setExit({ id: evt.id, view: exitView(evt, stopRequested.current === evt.id) });
    });
    void subscription.catch((e) => {
      if (!disposed) setExitError(errorText(e, "Open Home again to reconnect."));
    });
    return () => {
      disposed = true;
      void subscription.then((unlisten) => unlisten()).catch(() => {
        // Setup already reports registration failures. Late callbacks are ignored after disposal.
      });
    };
  }, []);

  /** After a start: the selection clears so the card shows Running, unless another row was chosen
   *  since, and the preset store, which the start wrote the last used into, is read again. */
  const onStarted = () => {
    endOutcome();
    bind.clearOwn();
    onSaved();
    if (!elsewhere()) onClearSelection();
    onServersChanged();
  };

  const handleStart = async (confirmed = false) => {
    if (card.kind !== "config" || current === null) return;
    const st = useAppStore.getState();
    // A server that is stopping is no switch target yet, and not stopped either.
    if (st.serverBusy || st.pathsBusy || inFlight.current || st.server.phase === "stopping") return;
    if (confirmed ? bind.current?.action !== "start" : !startable) return;
    const config = current;
    const key = decisionKey;
    const configKey = currentKey;
    const presetId = setupId(card.rowId);
    const asked = confirmed ? bind.current?.question ?? null : null;
    const switching = switchTarget(st.server, signIn);
    const runningId = switching === "managed" ? st.server.id : null;
    const idBefore = st.server.id;
    inFlight.current = true;
    endOfStart.current = endOutcome;
    replacedId.current = runningId;
    let started = false;
    let recheckTop = false;
    patchOutcome(NO_START_OUTCOME);
    clearGiveUp();
    setExit(null);
    setServerBusy(true);
    setRequest(switching ? "checking" : "starting");
    queue.hold(true);
    try {
      await queue.idle();
      // A Start that asks first starts nothing yet, so the last server's log stays.
      const asks = !isLoopbackHost(config.host) || queue.answer("top")?.check?.question != null;
      if ((confirmed || !asks) && !switching) await clearLogBeforeLaunch();
      const outcome: PresetLaunchOutcome = await launchPreset(api, config, {
        confirmed,
        asked,
        loopback: isLoopbackHost(config.host),
        runningId,
        signIn: switching === "sign_in",
        previous: switching === "managed" ? st.server.config : switching === "sign_in" ? signInConfig : null,
        presetId,
        onChecking: (headline) => {
          setStopping(null);
          setSwitchCheck({ headline });
        },
        onStopping: () => {
          setSwitchCheck(null);
          setStopping(switching === "sign_in" ? "Stopping the sign-in server…" : "Stopping the running server…");
          if (runningId !== null) stopRequested.current = runningId;
          void clearLogBeforeLaunch();
        },
        onStarting: () => {
          setStopping(null);
          setRequest("starting");
        },
      });
      setSwitchCheck(null);
      setStopping(null);
      if (switching) onServersChanged();
      const previousId = switching === "sign_in" && signIn ? signIn.preset_id : null;
      const offered = (config: ServerConfig | null) => (config ? { config, presetId: previousId, decision: null } : null);
      switch (outcome.kind) {
        case "confirm":
          if (outcome.previous) report({ previous: offered(outcome.previous) });
          if (startsHere()) bind.ask({ action: "start", config: { ...config }, save: null, question: outcome.question, revision: st.pathsRevision });
          else tell("not-started", "Not started", bindNotStartedText(config.host, config.port, outcome.question, name));
          break;
        case "started":
          started = true;
          onStarted();
          break;
        case "refused": {
          bind.clearOwn();
          const after = queue.answer("top")?.checkedAt ?? null;
          const says = refusedText("The server was not started", outcome.decision);
          if (outcome.decision.transient) {
            // A plain Start's transient refusal is younger than 30 s, so the card is Checking; a
            // switch that used up its window shows Can't check, until the recheck answers.
            if (startsHere()) showGiveUp(giveUpOf(outcome.decision, after, configKey, switching !== null));
            else setError(says);
          } else {
            report({ refusal: { key, decision: outcome.decision, after, at: Date.now(), fromStart: true } }, says);
          }
          // The kept answer that enabled the click is no longer the newest: check "top" again.
          recheckTop = true;
          if (outcome.previous) report({ previous: offered(outcome.previous) });
          break;
        }
        case "check_failed":
          report({ error: ["ion could not check the switch, so nothing was stopped.", outcome.error].filter(Boolean).join(" ") });
          break;
        case "stop_failed": {
          const text = `ion could not stop the running server, so nothing was started: ${outcome.error}`;
          if (runningId !== null) setStopError(runningId, text);
          else report({ error: text });
          break;
        }
        case "start_failed":
          report({ error: outcome.error, previous: offered(outcome.previous) });
          break;
      }
    } catch (e) {
      report({ error: errorText(e, "The server could not be started.") });
    } finally {
      queue.hold(false);
      if (recheckTop) queue.recheck("top");
      replacedId.current = null;
      setSwitchCheck(null);
      setStopping(null);
      // A started server shows "Starting engine" until it reports itself.
      if (!started || useAppStore.getState().server.id !== idBefore) setRequest(null);
      setServerBusy(false);
      inFlight.current = false;
      if (!started) endOfStart.current = null;
    }
  };

  const startPrevious = async (confirmed = false) => {
    const st = useAppStore.getState();
    const prev = st.startOutcome.previous;
    if (prev === null || st.serverBusy || st.pathsBusy || inFlight.current) return;
    if (confirmed && bind.current?.action !== "previous") return;
    const idBefore = st.server.id;
    inFlight.current = true;
    endOfStart.current = endOutcome;
    let started = false;
    // The previous configuration's own decision shows beside the offer, never as the card's check.
    patchOutcome({ error: null, refusal: null, previous: { ...prev, decision: null } });
    clearGiveUp();
    setExit(null);
    setServerBusy(true);
    setRequest("starting");
    queue.hold(true);
    try {
      await queue.idle();
      if (confirmed || isLoopbackHost(prev.config.host)) await clearLogBeforeLaunch();
      const outcome = await startPreviousConfig(api, prev.config, confirmed, prev.presetId);
      // The choice of another row ends the offer: no question can show without it, on the offer's own
      // row neither, and a refusal brings it back only there.
      const ended = useAppStore.getState().startOutcome.previous === null;
      if (outcome.kind === "confirm") {
        if (ended) tell("not-started", "Not started", bindPreviousNotStartedText(prev.config.host, prev.config.port, outcome.question, fileName(prev.config.model_path)));
        else bind.ask({ action: "previous", config: { ...prev.config }, save: null, question: outcome.question, revision: st.pathsRevision });
      } else if (outcome.kind === "refused") {
        bind.clearOwn();
        if (ended && moved()) setError(refusedText("The previous configuration was not started", outcome.decision));
        else patchOutcome({ previous: { ...prev, decision: outcome.decision } });
      } else {
        started = true;
        onStarted();
      }
    } catch (e) {
      report({ error: errorText(e, "The previous configuration could not be started.") });
    } finally {
      queue.hold(false);
      if (!started || useAppStore.getState().server.id !== idBefore) setRequest(null);
      setServerBusy(false);
      inFlight.current = false;
      if (!started) endOfStart.current = null;
    }
  };

  // Stop ends the running server: the sign-in task's through Stop task, ion's own through its
  // Stop, the auto-start job through its service manager. A server ion does not manage has none.
  const handleStop = async () => {
    const st = useAppStore.getState();
    if (st.serverBusy || running === null) return;
    if (running.owner === "managed") {
      const canStop = st.server.phase === "starting" || st.server.phase === "ready" || st.server.stop_error !== null;
      if (!canStop) return;
    }
    if (running.owner === "external") return;
    setError(null);
    setServerBusy(true);
    setStopNote(running.owner === "sign_in" ? "Stopping the sign-in server…" : "Stopping the server…");
    try {
      if (running.owner === "sign_in") {
        await api.stopSignInServer();
      } else if (running.owner === "managed") {
        stopRequested.current = st.server.id;
        await api.stopServer(st.server.id);
      } else {
        await api.stopAutostartServer();
        clearServerStatus();
      }
    } catch (e) {
      const text = errorText(e, "ion could not stop the server.");
      if (running.owner === "managed") setStopError(st.server.id, text);
      else setError(text);
    } finally {
      setStopNote(null);
      setServerBusy(false);
      onServersChanged();
    }
  };

  const stage = startStage(server.phase, request, replacedId.current !== null && replacedId.current === server.id, readinessUnknown(server) !== null);

  return { switchCheck, stopping, stopNote, exit, exitError, stage, handleStart, startPrevious, handleStop };
}

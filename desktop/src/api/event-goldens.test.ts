import { expect, it } from "vitest";
import * as literals from "./event-goldens";
import checkLaunchAdmitWatched from "../../golden/events/check-launch.admit-watched.json";
import checkLaunchQuestion from "../../golden/events/check-launch.question.json";
import downloadCancelled from "../../golden/events/download-cancelled.json";
import downloadError from "../../golden/events/download-error.json";
import downloadFinished from "../../golden/events/download-finished.json";
import downloadOutcomeCancelled from "../../golden/events/download-outcome.cancelled.json";
import downloadOutcomeCancelledPicture from "../../golden/events/download-outcome.cancelled.picture.json";
import downloadOutcomeChoosePicture from "../../golden/events/download-outcome.choose-picture.json";
import downloadOutcomeConfirmAll from "../../golden/events/download-outcome.confirm-all.json";
import downloadOutcomeConfirmAllChanged from "../../golden/events/download-outcome.confirm-all.changed.json";
import downloadOutcomeFinished from "../../golden/events/download-outcome.finished.json";
import downloadOutcomeFinishedPicture from "../../golden/events/download-outcome.finished.picture.json";
import downloadProgress from "../../golden/events/download-progress.json";
import downloadStarted from "../../golden/events/download-started.json";
import downloadState from "../../golden/events/download-state.json";
import staleStopError from "../../golden/events/error.stale-stop.json";
import serverExited from "../../golden/events/server-exited.json";
import serverExitedStopReason from "../../golden/events/server-exited.stop-reason.json";
import logCleared from "../../golden/events/server-log-cleared.json";
import logBacklogElement from "../../golden/events/server-log.backlog-element.json";
import logEventNull from "../../golden/events/server-log.id-null.json";
import logEventNumber from "../../golden/events/server-log.id-number.json";
import serverReady from "../../golden/events/server-ready.json";
import serverReadiness from "../../golden/events/server-readiness.json";
import serverStarted from "../../golden/events/server-started.json";
import serverStateStopped from "../../golden/events/server-state.stopped.json";
import serverStopping from "../../golden/events/server-stopping.json";
import startStatusConfirmNonloopback from "../../golden/events/start-status.confirm-nonloopback.json";
import startStatusConfirmOptions from "../../golden/events/start-status.confirm-options.json";
import startStatusRefused from "../../golden/events/start-status.refused.json";
import startStatusRefusedMinimal from "../../golden/events/start-status.refused.minimal.json";
import startStatusStarted from "../../golden/events/start-status.started.json";

const goldens: Record<keyof typeof literals, unknown> = {
  logEventNull,
  logEventNumber,
  logBacklogElement,
  logCleared,
  serverStarted,
  serverReady,
  serverReadiness,
  serverStopping,
  serverStateStopped,
  serverExited,
  serverExitedStopReason,
  downloadStarted,
  downloadProgress,
  downloadFinished,
  downloadError,
  downloadCancelled,
  startStatusStarted,
  startStatusConfirmNonloopback,
  startStatusConfirmOptions,
  startStatusRefused,
  startStatusRefusedMinimal,
  checkLaunchAdmitWatched,
  checkLaunchQuestion,
  downloadOutcomeFinished,
  downloadOutcomeConfirmAll,
  downloadOutcomeConfirmAllChanged,
  downloadOutcomeCancelled,
  downloadOutcomeChoosePicture,
  downloadOutcomeFinishedPicture,
  downloadOutcomeCancelledPicture,
  downloadState,
  staleStopError,
};

it.each(Object.keys(goldens) as (keyof typeof literals)[])("%s matches its JSON golden", (name) => {
  expect(literals[name]).toStrictEqual(goldens[name]);
});

// tsc cannot tie this literal to the inline payload type (see event-goldens.ts),
// so check its shape here instead: one key, a number.
it("the server://log-cleared golden carries only a numeric through", () => {
  expect(Object.keys(logCleared)).toEqual(["through"]);
  expect(typeof logCleared.through).toBe("number");
});

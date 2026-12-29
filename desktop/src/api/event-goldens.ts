// The desktop's wire values as typed literals, one per golden in
// desktop/golden/events/. `tsc -b` checks each against the types in tauri.ts;
// event-goldens.test.ts checks each against its JSON golden, which the Rust
// golden tests produce byte for byte.
import type {
  DownloadErrorEvent,
  DownloadCancelled,
  DownloadFinished,
  DownloadOutcome,
  DownloadProgress,
  DownloadSnapshot,
  DownloadStarted,
  ExitEvent,
  IonErrorEnvelope,
  LaunchCheck,
  LaunchRecord,
  LogEvent,
  OptionsQuestion,
  ServerConfig,
  ServerState,
  StartStatus,
  StopReason,
} from "./tauri";

const configPlain: ServerConfig = {
  model_path: "/models/example.gguf",
  host: "127.0.0.1",
  port: 8080,
  ctx_size: 4096,
  n_gpu_layers: null,
  threads: 4,
  extra_args: null,
};

const launchPlain: LaunchRecord = {
  engine: "llamacpp",
  program: "/engines/llama-server",
  program_source: "Settings",
  args: [
    { provenance: "ion", words: ["--model", "/models/example.gguf"], note: null },
    { provenance: "launch", words: ["--ctx-size", "4096"], note: "Example note." },
  ],
  env: [{ name: "EXAMPLE_VAR", action: "set", value: "[redacted]" }],
  config_files: [{ path: "/models/config.ini", present: false }],
};

const stopReason: StopReason = {
  headline: "Example stop.",
  findings: [
    { field: "engine", value: "example", provenance: "extension", limit: null, text: "Example finding." },
  ],
  working: [{ title: "Example table", rows: [{ label: "Used", value: "1 GiB" }] }],
  immediate: false,
  source: "example-extension",
};

/** server://log */
export const logEventNull: LogEvent = { id: null, stream: "stdout", message: "[ion] preparing launch", seq: 1, server_id: 3 };
export const logEventNumber: LogEvent = { id: 3, stream: "stderr", message: "example engine line", seq: 42, server_id: 3 };
/** One element of the `server_log` command's backlog. */
export const logBacklogElement: LogEvent = { id: 3, stream: "stderr", message: "example engine line", seq: 1, server_id: 3 };

/** server://log-cleared. Its payload type is inline in `events.onLogCleared`'s `listen<…>` call,
 *  and the handler only receives `through`, so `tsc` cannot tie this literal to that type. */
export const logCleared: { through: number } = { through: 42 };

/** server://started */
export const serverStarted: ServerState = {
  id: 3,
  phase: "starting",
  config: configPlain,
  pid: 4242,
  stop_error: null,
  launch: launchPlain,
};

/** server://ready */
export const serverReady: ServerState = {
  id: 3,
  phase: "ready",
  config: {
    preset_id: "preset-1",
    model_path: "/models/example.gguf",
    host: "127.0.0.1",
    port: 8080,
    ctx_size: null,
    n_gpu_layers: 99,
    threads: null,
    extra_args: "--example-flag",
    advanced: {
      batch_size: 512,
      flash_attention: "on",
      temperature: 0.5,
      stop_strings: ["END"],
      kv_unified: true,
      tensor_split: [0.5, 0.5],
    },
    extensions: { "example.policy": { level: 2 } },
  },
  pid: 4242,
  stop_error: null,
  launch: {
    preset: { id: "preset-1", name: "Example preset", fields: ["model_path", "n_gpu_layers"] },
    engine: "llamacpp",
    program: "/engines/llama-server",
    program_source: null,
    args: [{ provenance: "settings", words: ["--n-gpu-layers", "99"], note: null }],
    env: [{ name: "EXAMPLE_REMOVED", action: "removed", value: null }],
    config_files: [],
  },
};

/** server://readiness: a starting server whose readiness checks ended at their deadline */
export const serverReadiness: ServerState = {
  id: 3,
  phase: "starting",
  config: configPlain,
  pid: 4242,
  stop_error: null,
  launch: launchPlain,
  readiness: { attempt: 1, unknown: "deadline" },
};

/** server://stopping */
export const serverStopping: ServerState = {
  id: 3,
  phase: "stopping",
  config: configPlain,
  pid: 4242,
  stop_error: "Example stop error.",
  launch: launchPlain,
  stop_reason: stopReason,
};

/** get_server_state with neither a launch nor a stop reason */
export const serverStateStopped: ServerState = { id: 3, phase: "stopped", config: null, pid: null, stop_error: null };

/** server://exited */
export const serverExited: ExitEvent = { id: 3, code: 1, signal: null, message: "exited with code 1" };
export const serverExitedStopReason: ExitEvent = {
  id: 3,
  code: null,
  signal: null,
  message: "stopped by a launch policy",
  stop_reason: {
    headline: "Example immediate stop.",
    findings: [
      { field: "ctx_size", value: "8192", provenance: "ion_default", limit: null, text: "Example finding." },
    ],
    working: [],
    immediate: true,
  },
};

/** download://started */
export const downloadStarted: DownloadStarted = {
  overall_bytes_total: 4096,
  repo_id: "example/repo",
  request_id: "request-1",
  total_files: 2,
};

/** download://progress */
export const downloadProgress: DownloadProgress = {
  request_id: "request-1",
  repo_id: "example/repo",
  current_file: "example-Q4_K_M.gguf",
  file_index: 1,
  total_files: 2,
  bytes_done: 1024,
  bytes_total: 2048,
  overall_bytes_done: 1024,
  overall_bytes_total: 4096,
};

/** download://finished */
export const downloadFinished: DownloadFinished = {
  request_id: null,
  repo_id: "example/repo",
  local_path: "/models/example__repo",
  already_present: false,
};

/** download://error */
export const downloadError: DownloadErrorEvent = {
  request_id: "request-1",
  repo_id: "example/repo",
  message: "Example failure. Retry the download.",
};

/** download://cancelled */
export const downloadCancelled: DownloadCancelled = {
  repo_id: "example/repo",
  request_id: "request-1",
};

/** start_server */
export const startStatusStarted: StartStatus = { status: "started", server_id: 3 };
export const startStatusConfirmNonloopback: StartStatus = { status: "confirm_nonloopback" };
const optionsQuestion: OptionsQuestion = {
  network: true,
  host: "0.0.0.0",
  options: [{ option: "--tools", value: "get_info", place: "Extra arguments in Settings", allows: "Example sentence." }],
};
export const startStatusConfirmOptions: StartStatus = { status: "confirm_options", ...optionsQuestion };
export const startStatusRefused: StartStatus = {
  status: "refused",
  decision: {
    outcome: "refuse",
    transient: false,
    blocks_save: false,
    headline: "Example refusal.",
    findings: [
      { field: "ctx_size", value: "4096", provenance: "launch", limit: "unmeasured", text: "Example finding." },
    ],
    actions: [{ label: "Use 2048", patch: [{ field: "ctx_size", value: 2048 }] }],
    working: [{ title: "Example table", rows: [{ label: "Needed", value: "2 GiB" }] }],
    source: "example-extension",
  },
};

export const startStatusRefusedMinimal: StartStatus = {
  status: "refused",
  decision: {
    outcome: "refuse",
    transient: true,
    blocks_save: false,
    headline: "Example transient refusal.",
    findings: [],
    actions: [],
    working: [],
  },
};

/** check_launch */
export const checkLaunchAdmitWatched: LaunchCheck = {
  outcome: "admit_watched",
  transient: false,
  blocks_save: false,
  headline: "Example watched admission.",
  findings: [],
  actions: [],
  working: [],
  applied: [],
};
export const checkLaunchQuestion: LaunchCheck = { ...checkLaunchAdmitWatched, outcome: "admit", headline: "", question: optionsQuestion, question_answered: true };

/** download_model */
export const downloadOutcomeFinished: DownloadOutcome = {
  status: "finished",
  local_path: "/models/example__repo",
  already_present: true,
};
export const downloadOutcomeConfirmAll: DownloadOutcome = {
  status: "confirm_all",
  total_files: 3,
  total_bytes: 8192,
  revision: "0123456789abcdef0123456789abcdef01234567",
  plan_id: "89abcdef0123456789abcdef0123456789abcdef",
};
export const downloadOutcomeConfirmAllChanged: DownloadOutcome = { ...downloadOutcomeConfirmAll, changed: true };
export const downloadOutcomeCancelled: DownloadOutcome = { status: "cancelled" };
export const downloadOutcomeChoosePicture: DownloadOutcome = {
  status: "choose_picture",
  files: [
    { path: "mmproj-F16.gguf", size_bytes: 4096, bytes_left: 1024, precision: "F16", state: "new" },
    { path: "vision/mmproj.gguf", size_bytes: 8192, bytes_left: 8192, precision: null, state: "older" },
  ],
  chosen: "mmproj-F16.gguf",
  model_bytes: 8192,
  installed: false,
  plan_id: "89abcdef0123456789abcdef0123456789abcdef",
  changed: true,
};
export const downloadOutcomeFinishedPicture: DownloadOutcome = {
  status: "finished",
  local_path: "/models/example__repo",
  already_present: false,
  picture_file: "mmproj-F16.gguf",
};
export const downloadOutcomeCancelledPicture: DownloadOutcome = { status: "cancelled", note: "Example note." };

/** get_download_state while a download runs */
export const downloadState: DownloadSnapshot = {
  request_id: "request-1",
  repo_id: "example/repo",
  kind: "quant",
  stage: "transferring",
  current_file: "example-Q4_K_M.gguf",
  file_index: 1,
  total_files: 2,
  bytes_done: 1024,
  bytes_total: 2048,
  overall_bytes_done: 1024,
  overall_bytes_total: 4096,
  cancel_requested: false,
};

/** stop_server with a server id that is no longer current */
export const staleStopError: IonErrorEnvelope = {
  error: {
    code: "not_found",
    message: "The server changed during the replacement check. Review the current server and try again.",
    retryable: false,
  },
};

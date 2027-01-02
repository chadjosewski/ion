import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type IonErrorCode = "validation.failed" | "not_found" | "conflict"
  | "upstream.unavailable" | "dependency.missing" | "internal";

/** In-process error envelope. HTTP request correlation belongs to the HTTP adapter. */
export interface IonErrorEnvelope {
  error: {
    code: IonErrorCode;
    message: string;
    retryable: boolean;
    details?: Record<string, unknown>;
  };
}

export interface GpuInfo {
  index: number;
  name: string;
  uuid: string;
  pci_bus_id: string;
  driver_version: string;
  memory_total_bytes: number | null;
  memory_used_bytes: number | null;
  memory_free_bytes: number | null;
  compute_capability: string | null;
}

export interface HardwareInfo {
  /** NVIDIA cards, on Linux followed by the other DRM cards; empty for Apple unified memory and names-only fallbacks. */
  gpus: GpuInfo[];
  cpu_name: string;
  platform_family: string;
  os_name: string;
  os_version: string;
  memory_bandwidth: string | null;
  gpu_name: string | null;
  gpu_memory_bytes: number | null;
  gpu_gtt_bytes: number | null;
  /** From the GPU's Vulkan deviceType: true integrated, false discrete, null unknown. */
  gpu_integrated: boolean | null;
  /** Unified memory on macOS; elsewhere system RAM, plus gpu_carveout_gb when set. */
  total_memory_gb: number;
  used_memory_gb: number;
  free_memory_gb: number;
  /** RAM the OS sees (MemTotal on Linux). */
  system_memory_gb: number;
  /** VRAM carve-out of an integrated GPU, counted in the totals; null otherwise. */
  gpu_carveout_gb: number | null;
  /** From system RAM use alone. */
  memory_pressure: "normal" | "warn" | "critical";
  /** Linux: a GPU ion does not support; null or absent elsewhere. */
  gpu_notice?: string | null;
}

export interface PlatformInfo {
  os: string; // "macos" | "linux" | ...
  engine: "mlx" | "llamacpp";
}

/** HTTP probe of host:port; answers for any server there, ion's or not. */
export interface ServerStatus {
  running: boolean;
  endpoint: string;
  model_id: string | null;
  /** ion's auto-start job, when it is the server answering. */
  autostart: AutostartServer | null;
}

/** ion's auto-start job (systemd unit or LaunchAgent), found serving on the port. */
export interface AutostartServer {
  label: string;
  preset_name: string | null;
}

export type ServerPhase = "stopped" | "starting" | "ready" | "stopping";

/** Why ion no longer knows whether a starting server is ready: its readiness checks ran for their
 *  whole time limit, could not be sent, or got an answer that ion could not confirm came from the process it
 *  started. */
export type ReadinessGap = "deadline" | "client_unavailable" | "not_confirmed";

/** A starting server's readiness checks: 1 for a start's own, one more per Retry; `unknown` once
 *  they ended without an answer. */
export interface ReadinessCheck {
  attempt: number;
  unknown: ReadinessGap | null;
}

/** Lifecycle of the server ion manages (get_server_state and server://* events). */
export interface ServerState {
  /** The current server, or the last one once it has exited (0 before the first start). */
  id: number;
  phase: ServerPhase;
  config: ServerConfig | null;
  pid: number | null;
  /** Set when a stop gave up while the process may still be alive. */
  stop_error: string | null;
  /** What ion started; left out when there is none. */
  launch?: LaunchRecord;
  /** Why a launch policy stopped this server, also once it has exited. */
  stop_reason?: StopReason | null;
  /** While starting: a Retry's checks, or checks that ended without an answer. Left out for a
   *  start's first checks and in every other phase. */
  readiness?: ReadinessCheck;
}

/** Engine launch options shared by ServerConfig and Preset. */
export interface AdvancedOptions {
  batch_size?: number;
  ubatch_size?: number;
  flash_attention?: "auto" | "on" | "off";
  cache_type_k?: string;
  cache_type_v?: string;
  parallel?: number;
  kv_unified?: boolean;
  kv_unified_per_slot?: number;
  load_mode?: string;
  split_mode?: string;
  cpu_moe?: boolean;
  n_cpu_moe?: number;
  devices?: string[];
  tensor_split?: number[];
  main_gpu?: number;
  temperature?: number;
  top_p?: number;
  top_k?: number;
  min_p?: number;
  repeat_penalty?: number;
  seed?: number;
  max_tokens?: number;
  presence_penalty?: number;
  frequency_penalty?: number;
  cache_ram_mib?: number;
  context_checkpoints?: number;
  stop_strings?: string[];
  /** The model name clients see; blank or absent, they see the model file's path. */
  model_alias?: string;
  /** Whether the model thinks before it answers; absent, the engine decides. */
  reasoning?: string;
  /** The most tokens it may think for; -1 is no limit. */
  reasoning_budget?: number;
  /** How the engine guesses ahead: "ngram-mod", from text of the conversation. */
  spec_type?: string;
  /** The full path of the picture file (multimodal projector) that belongs to the model; absent,
   *  clients cannot send it pictures. */
  mmproj?: string;
}

/** Only flags supported by the active engine appear; enumerations carry their allowed values. */
export interface AdvancedDetail {
  description: string;
  server_default: string | null;
  source: "engine_default";
  needs_restart: boolean;
}
export type AdvancedDetails = Partial<Record<keyof AdvancedOptions, AdvancedDetail>>;

export interface EngineDevice { name: string; description: string }
export interface EngineDevices { devices: EngineDevice[] }

export type AdvancedCapabilities = Partial<Record<keyof AdvancedOptions, string[]>>;

export interface LlamaOptions {
  advanced?: AdvancedOptions | null;
  // Numeric tuning fields are llama.cpp-only; extra_args also supports MLX.
  // Null/absent fields use Settings defaults.
  ctx_size?: number | null;
  n_gpu_layers?: number | null;
  threads?: number | null;
  extra_args?: string | null;
  /** Launch policy extension values, by extension id and then key. */
  extensions?: ExtensionValues;
}

export interface ServerConfig extends LlamaOptions {
  /** Selects a saved preset for backend-verified display provenance only. */
  preset_id?: string | null;
  model_path: string;
  host: string;
  port: number;
}

/** One option of a launch with which a model or a client can act on this computer. */
export interface TurnedOnOption {
  /** "--tools". */
  option: string;
  /** Its value on one line; null for an option without one, and for one whose value may hold keys. */
  value: string | null;
  /** Where it is set: "Extra arguments in Settings". */
  place: string;
  /** What it allows, as one sentence. */
  allows: string;
}

/** What ion asks before a launch with such options. ion's backend remembers what it asked:
 *  `confirmed` answers that. */
export interface OptionsQuestion {
  /** Whether the same question is about network access on `host` too. */
  network: boolean;
  host: string;
  options: TurnedOnOption[];
}

/** A start or a save that waits on the user. */
export type ConfirmStatus =
  | { status: "confirm_nonloopback" }
  | ({ status: "confirm_options" } & OptionsQuestion);

export type StartStatus =
  | { status: "started"; server_id: number }
  | ConfirmStatus
  | { status: "refused"; decision: Decision };
export type PresetWriteResult =
  | Preset
  | ConfirmStatus
  | { status: "refused"; decision: Decision };

/** Launch policy extension values: extension id, then key. */
export type ExtensionValues = Record<string, unknown>;

export type DecisionOutcome = "admit" | "admit_watched" | "refuse";

export type Provenance =
  | "ion"
  | "launch"
  | "settings"
  | "ion_default"
  | "recommended"
  | "extension"
  | "extra_args_settings"
  | "extra_args_launch"
  | "environment"
  | "config_ini"
  | "engine_default";

export interface DecisionFinding {
  field: string;
  value: string | null;
  provenance: Provenance | null;
  limit: string | null;
  text: string;
}

export interface DecisionAction {
  label: string;
  patch: { field: string; value: unknown }[];
}

export interface WorkingTable {
  title: string;
  rows: { label: string; value: string }[];
}

/** What a launch policy decided about a launch or a save. */
export interface Decision {
  outcome: DecisionOutcome;
  transient: boolean;
  blocks_save: boolean;
  headline: string;
  findings: DecisionFinding[];
  actions: DecisionAction[];
  working: WorkingTable[];
  source?: string;
}

/** A launch advisor's proposal ion applied to a checked launch; ion fills it, not a provider. */
export interface AppliedProposal {
  extension_id: string;
  /** The option, as the launch record shows it. */
  option: string;
  /** The words after the option, redacted as the launch record shows them. */
  values: string[];
  /** Why the advisor proposed it: one line of at most 300 characters. */
  reason: string;
  /** The ion-default words it replaces; empty when it replaces none. */
  replaces: string[];
  /** The launch field the option sets, when it sets one. */
  field: "ctx_size" | "n_gpu_layers" | "threads" | null;
}

/** check_launch's answer: the decision, then what ion applied to reach it. */
export interface LaunchCheck extends Decision {
  /** The proposals ion applied, in launch order. Older builds leave it out. */
  applied?: AppliedProposal[];
  /** The launch the providers decided on, secrets redacted; absent with no providers. */
  launch?: LaunchRecord;
  /** What a start would ask about first; absent when it would not ask about options. */
  question?: OptionsQuestion;
  /** Whether the question asked last about this launch held all of `question`, so that a confirmed
   *  start asks nothing more; absent for no. */
  question_answered?: boolean;
}

/** The sign-in task's server ion recognises (Windows only). No process id
 *  crosses IPC: `since` is the engine's creation time, an opaque generation
 *  that changes when the sign-in server restarts on the same endpoint. */
export interface SignInServer {
  endpoint: string;
  preset_id: string;
  since: string;
}

/** What Copy API key did (copy_engine_key). No key crosses IPC: the backend puts ion's own
 *  engine key on the system clipboard and returns only this. */
export type CopyKeyStatus = { status: "copied" | "own_key" | "no_key" | "unconfirmed" };

/** launch_recheck's answer: check an unchanged launch again when `key` changes. */
export interface LaunchRecheck {
  key: string;
  /** Whether asking again can change the key. */
  poll: boolean;
}

/** What the registered launch policy providers can do (get_launch_policy_features). */
export interface LaunchPolicyFeatures {
  /** A registered advisor may replace ion defaults: mark them and offer Keep. */
  replaces_ion_defaults: boolean;
  /** A registered provider checks launches: Home then checks every row and previews a switch. */
  checks_launches: boolean;
}

/** Why a launch policy stopped a running server. */
export interface StopReason {
  headline: string;
  findings: DecisionFinding[];
  working: WorkingTable[];
  immediate: boolean;
  source?: string;
}

export interface RecordedPreset {
  id: string;
  name: string;
  /** Configured fields matching the saved preset, not effective precedence. */
  fields: string[];
}

export interface LaunchRecord {
  preset?: RecordedPreset | null;
  engine: string;
  program: string;
  program_source: string | null;
  args: { provenance: Provenance; words: string[]; note: string | null }[];
  env: { name: string; action: "set" | "removed" | "inherited"; value: string | null }[];
  config_files: { path: string; present: boolean }[];
}

/** Request parameters reported by the owned running server; sentinels may refer
 *  to server defaults. Does not prove that a client explicitly supplied them. */
export interface ObservedRequestValues {
  temperature?: number;
  top_p?: number;
  top_k?: number;
  min_p?: number;
  repeat_penalty?: number;
  presence_penalty?: number;
  frequency_penalty?: number;
  seed?: number;
  max_tokens?: number;
}

export interface ObservedRequestSlot {
  id: number;
  context_size: number;
  state: "active" | "previous" | "unused";
  values: ObservedRequestValues;
}

export type RequestObservations =
  | { status: "available"; server_id: number; slots: ObservedRequestSlot[];
      /** Whether the engine guesses ahead (Repeated text); null or absent, it does not say. */
      speculative?: boolean | null }
  | { status: "unavailable"; server_id: number; reason: string };

/** The launch the auto-start launcher refuses until it is acknowledged. */
export interface PolicyStop {
  version: number;
  fingerprint: string;
  stopped_at: string;
  reason: StopReason;
}

/** Read-only comparison with the installed auto-start launch, without proposals. */
export interface PolicyStopStatus extends PolicyStop {
  applicability: "matches" | "differs" | "unknown";
}

export type ControlScope = "launch" | "settings";

export type ControlKind =
  | { type: "integer"; min: number; max: number }
  | { type: "number"; min: number; max: number }
  | { type: "toggle" }
  | { type: "choice"; options: { value: string; label: string }[] }
  | { type: "text"; max_len: number };

export interface ControlDescriptor {
  key: string;
  label: string;
  help: string;
  kind: ControlKind;
  default: unknown | null;
  restart: "needs_restart" | "next_request";
  provenance: Provenance | null;
  /** A choice whose chosen option's label is the setup badge; absent means false. */
  badge?: boolean;
}

export interface ControlGroup {
  extension_id: string;
  controls: ControlDescriptor[];
  problem: string | null;
}

/** One file a model's delete lists, by its path below the models folder ('/'-separated). */
export interface PlanFile {
  path: string;
  /** Null when it is not known: a folder, or an entry that cannot be read. */
  bytes: number | null;
  /** `folder`: a folder listed as a whole, or a link to one. `unreadable`: its metadata cannot be read. */
  kind: "file" | "folder" | "unreadable";
}

/** What deleting a model removes, offers and keeps (models.rs `DeletePlan`). */
export interface DeletePlan {
  /** The model path the plan is for, as listed. */
  model: string;
  /** Deleted: the weights with their partial downloads, and metadata ion fetched, unchanged. */
  remove: PlanFile[];
  /** Metadata that came with the model but may have been changed: kept unless the user ticks it. */
  optional: PlanFile[];
  /** The picture files offered with the last model of an ion download folder; left out when there is
   *  none to offer. */
  picture?: PicturePlan;
  /** Everything else in the model's folder, which stays: the first 50 by path. */
  keep: PlanFile[];
  /** How many entries stay, the ones `keep` leaves out included, and the size of those whose size is known. */
  keep_count: number;
  keep_bytes: number;
  /** How many of them are folders, and how many cannot be read: `keep_bytes` covers neither. */
  keep_folders: number;
  keep_unreadable: number;
  /** Changes whenever a file's path, size or modification time, or an offered file's content, changes. */
  id: string;
  /** What uses the model now: what its delete breaks, and any server that blocks it. */
  usage: ModelUsage;
  /** The review token over `id` and `usage`: the delete sends it back, and is refused with a
   *  `review_changed` conflict when either differs by then. */
  review: string;
}

/** Picture files ion downloaded, their size and time as it recorded them, that no other model it
 *  knows of may need (models.rs `PicturePlan`): kept unless the user ticks their own box. */
export interface PicturePlan {
  files: PlanFile[];
  /** Metadata ion fetched, unchanged: it stays while the picture files do, and goes with them. */
  along: PlanFile[];
  /** What uses the picture files, apart from what uses the model. While `serving` names a server,
   *  they cannot be deleted; the model still can. */
  usage: ModelUsage;
}

/** A preset that loads a model (models.rs `PresetUse`). */
export interface PresetUse {
  id: string;
  name: string;
  /** It is the default preset. */
  is_default: boolean;
}

/** A server running a model: ion's own, or another process (models.rs `ServingUse`). */
export type ServingUse = { kind: "ion" } | { kind: "external"; name: string; pid: number };

/** What uses a model (models.rs `ModelUsage`). Presets, Settings and auto-start break when it is
 *  deleted; a server serving it blocks the delete until it stops. */
export interface ModelUsage {
  presets: PresetUse[];
  /** Settings' Extra arguments, which every start gets, name a file of it. */
  settings_extra_args: boolean;
  /** Auto-start loads it at sign-in. */
  autostart: boolean;
  serving: ServingUse[];
  /** It is a picture file: the names of the other models that may need it. Left out when there are
   *  none. */
  picture_for?: string[];
}

/** A picture file that may belong to a model (picture_files.rs `PictureFile`). */
export interface PictureFile {
  name: string;
  path: string;
  size_bytes: number;
  /** Both headers were read and fit each other. False: ion cannot tell. */
  fits: boolean;
}

/** The picture files that may belong to a model, the likeliest first (picture_files.rs
 *  `PictureFiles`); empty when there is none. `guess` is the path of the one ion would choose, null
 *  when nothing says which one it is. ion never uses one by itself. */
export interface PictureFiles {
  files: PictureFile[];
  guess: string | null;
}

export interface LocalModel {
  name: string;
  path: string;
  size_bytes: number;
  /** Context tokens declared by model metadata; independent of runtime settings. */
  context_length?: number | null;
  /** Conservative f16 KV-cache bytes per token when known. */
  kv_cache_bytes_per_token?: number | null;
  /** The picture files found for it; left out for an MLX model, an incomplete one and a picture file. */
  picture_files?: PictureFiles;
  /** Why it cannot be loaded yet (e.g. "missing shard 2 of 3"); unset when it can. */
  incomplete?: string | null;
  /** A download is writing part of it now, so it cannot be deleted yet. */
  downloading?: boolean;
}

/** A whole-repo download as reviewed: the commit, the files and bytes it fetches, and a hash binding
 *  the destination and every file's identity. The confirming download_model call sends it back. */
export interface WholeRepoPlan {
  total_files: number;
  total_bytes: number;
  revision: string;
  plan_id: string;
}

/** A picture file (projector) of the repository, offered with one quant of it. `state` is what the
 *  model's folder has under its name: nothing or a part of it, a file of its size, an older version
 *  ion downloaded, or a file ion did not download, which is never replaced. */
export interface OfferedPicture {
  path: string;
  size_bytes: number;
  bytes_left: number;
  precision: string | null;
  state: "new" | "in_place" | "older" | "taken";
}

/** The repository's picture files, the likeliest first. `chosen` is the path ion would take, null when
 *  nothing says one belongs to the model; `installed`: the model's weights are all in the folder. */
export interface PictureOffer {
  files: OfferedPicture[];
  chosen: string | null;
  model_bytes: number;
  installed: boolean;
  plan_id: string;
}

/** What a download_model call for one quant says about picture files: report them first, or which one
 *  the user took from the offer with this `plan_id`. `only` leaves the installed model as it is. */
export type PictureChoice =
  | { choice: "ask" }
  | { choice: "reviewed"; path: string | null; only: boolean; plan_id: string };

/** What download_model did: finished, (llama.cpp, no quant filter) waiting for confirmation of its
 *  plan, waiting for the choice of a picture file, or cancelled. `changed` marks a confirmation or
 *  choice whose plan no longer matched: nothing was downloaded, and this is the new one to review. */
export type DownloadOutcome =
  | { status: "finished"; local_path: string; already_present: boolean; note?: string; picture_file?: string }
  | ({ status: "confirm_all"; changed?: boolean } & WholeRepoPlan)
  | ({ status: "choose_picture"; changed?: boolean } & PictureOffer)
  | { status: "cancelled"; note?: string };

export interface CatalogEntry {
  repo_id: string;
  display_name: string;
  size_estimate: string;
  description: string;
  quants: string[];
  context_length?: number | null;
}

export interface ExitEvent {
  id: number;
  code: number | null;
  signal: number | null;
  /** e.g. "exited with code 1", "killed by signal 9 (SIGKILL), possibly the kernel OOM killer" */
  message: string;
  /** Why a launch policy stopped it; left out when none did. */
  stop_reason?: StopReason;
}

export interface LogEvent {
  /** Managed server generation; null for preparation notes before spawn. */
  id: number | null;
  stream: "stdout" | "stderr";
  message: string;
  /** The line's number in ion's log, from 1, given when the backend records it; windows order
   *  and deduplicate lines by it. A clear does not reuse numbers. */
  seq: number;
  /** The server the line belongs to, preparation notes included: the id its start took. */
  server_id: number;
}

export interface DownloadProgress {
  request_id: string | null;
  repo_id: string;
  current_file: string;
  file_index: number;
  total_files: number;
  bytes_done: number;
  bytes_total: number;
  overall_bytes_done: number;
  overall_bytes_total: number;
}

/** The running download as get_download_state reports it, so a reloaded window can show its progress
 *  and cancel it. The progress fields are those of its last download://started and download://progress.
 *  `kind`: what it fetches (one quant, every file of a repository, an MLX model folder). */
export interface DownloadSnapshot {
  request_id: string | null;
  repo_id: string;
  kind: "quant" | "whole_repo" | "model_folder";
  stage: "preparing" | "transferring";
  current_file: string;
  file_index: number;
  total_files: number;
  bytes_done: number;
  bytes_total: number;
  overall_bytes_done: number;
  overall_bytes_total: number;
  /** cancel_download was called for it. */
  cancel_requested: boolean;
}

export interface DownloadStarted {
  request_id: string | null;
  repo_id: string;
  total_files: number;
  overall_bytes_total: number;
}

export interface DownloadFinished {
  request_id: string | null;
  repo_id: string;
  local_path: string;
  already_present: boolean;
  /** What to know about files ion left in the model folder; absent when there is nothing. */
  note?: string;
  /** The repository path of the picture file the user chose, now in the folder. No setup names it yet. */
  picture_file?: string;
}

/** `note` says what is complete and what is missing, when only the picture file is. */
export interface DownloadCancelled {
  request_id: string | null;
  repo_id: string;
  note?: string;
}

export interface DownloadErrorEvent {
  request_id: string | null;
  repo_id: string;
  message: string;
}

export type CheckStatus = "pass" | "warn" | "fail";

export interface CheckResult {
  id: string;
  label: string;
  status: CheckStatus;
  detail: string;
  hint: string | null;
}

export interface CheckSection {
  title: string;
  checks: CheckResult[];
}

export interface DoctorReport {
  sections: CheckSection[];
  pass_count: number;
  warn_count: number;
  fail_count: number;
}

export interface Preset extends LlamaOptions {
  id: string;
  name: string;
  model_path: string;
  host: string;
  port: number;
  created_at: number;
  nonloopback_confirmed_at?: string | null;
  nonloopback_confirmed_host?: string | null;
}

export interface PresetStore {
  presets: Preset[];
  default_id: string | null;
  /** What the desktop app last started; absent before its first start. */
  last_used?: LastUsed | null;
}

/** The launch options last started with one model. */
export interface LaunchOptions extends LlamaOptions {}

export interface LastUsed {
  config: ServerConfig;
  /** The saved setup that was started; it may name one deleted since. */
  preset_id: string | null;
  /** Keyed by model_path. */
  per_model: Record<string, LaunchOptions>;
}

export interface Settings {
  default_host: string;
  default_port: number;
  llama_server_path: string | null;
  ctx_size: number | null;
  n_gpu_layers: number | null;
  threads: number | null;
  extra_args: string | null;
  /** Add flash attention, mmap off and --log-prefix in the forms the llama-server binary's
   *  --help lists; off adds none of them; --help still runs when ion needs the option list. */
  recommended_flags: boolean;
  /** The web pages that may read the engine's answers: addresses such as http://localhost:3000,
   *  separated by spaces or commas. Null or blank allows no other page. */
  allowed_web_pages: string | null;
  /** Pass llama-server's --metrics, when its --help lists it: usage figures for monitoring tools
   *  at /metrics, read with the API key. Ignored by MLX. */
  metrics: boolean;
  /** Whether the auto-start launcher restarts a crashed server; null or absent counts as on. */
  autostart_recovery?: boolean | null;
  extensions?: ExtensionValues;
  /** The revision of the file text this copy was read from (get_settings, a save's reply).
   *  A save sends it back and then writes only the fields this copy changed. Never stored. */
  revision?: string;
}

/** Which launch defaults in Settings still hold the value ion ships (get_ion_defaults). */
export interface IonDefaults {
  /** The fields holding ion's shipped default, with their values. */
  fields: Record<string, number>;
  /** Each field Use ion default can restore on this platform, with its shipped value. */
  shipped: Record<string, number>;
  /** ion recorded its defaults in an existing settings file and has not yet said so. */
  notice: boolean;
}

/** How a start reads the allowed web pages in Settings (check_web_pages). */
export interface WebPagesCheck {
  /** Why they cannot be saved, as a sentence; null when they can. */
  problem: string | null;
  /** What to know about ones that can, as a sentence: several addresses do not work with every
   *  llama-server. */
  note: string | null;
}

/** How Start reads an extra-arguments value (check_extra_args). */
export interface ExtraArgsCheck {
  /** Why Start would refuse it, phrased to follow "These arguments", e.g. "have an unclosed
   *  quote."; null when it would not. */
  problem: string | null;
  /** Set when Start splits it into other words than at whitespace alone, as ion did before
   *  quotes counted: a value saved back then may mean something else now. */
  resplit: Resplit | null;
  /** The options among them ion asks about before a start; absent when there are none. */
  allows?: string[];
}

export interface Resplit {
  /** The words Start passes now. */
  now: string[];
  /** The words of the whitespace split. */
  before: string[];
}

export interface EnvironmentInfo {
  models_dir: string;
  venv_path: string | null;
  llama_server_path: string | null;
  presets_path: string;
  settings_path: string;
  app_version: string;
  log_dir: string;
  file_log: boolean;
}

export interface PathSettings {
  models_dir: string;
  venv_path: string | null;
  llama_server_path: string | null;
  presets_path: string;
  settings_path: string;
}

export type PathsUpdate = {
  status: "saved" | "confirm_migration";
  paths: PathSettings;
};

export interface HfAuthStatus {
  configured: boolean;
  source: string | null;
  token_path: string;
  environment_override: boolean;
}

/** A systemd unit as `systemctl --user show` reports it. */
export interface UnitState {
  load_state: string;
  /** "active" | "activating" (also between restarts) | "inactive" | "failed" | ... */
  active_state: string;
  /** e.g. "running", "auto-restart", "dead", "failed", or "start-pre" while ion's unit waits
   *  for llama-server and the model */
  sub_state: string;
  /** How the last run ended: "success", "exit-code", "signal", "timeout", "start-limit-hit", ... */
  result: string;
  /** "enabled", "disabled", ...; empty without a unit file */
  unit_file_state: string;
  /** The server process ran in the unit's latest start; false until it does, and after a start
   *  that failed before it (e.g. gave up waiting for its files). */
  main_started: boolean;
}

export interface AutostartStatus {
  kind: "launchagent" | "systemd" | "scheduledtask" | "unsupported";
  installed: boolean;
  path: string;
  label: string;
  loaded: boolean;
  /** Native service manager reports running, including while waiting/loading; not endpoint readiness. */
  task_running?: boolean | null;
  /** The bound preset's name when it was bound; a later rename does not change it. */
  bound_preset_name: string | null;
  /** The bound preset's id, which still matches after a rename; null when nothing is bound or a
   *  status from an older ion carries none. */
  bound_preset_id: string | null;
  /** systemd: the installed unit's state; null when systemctl --user cannot tell. */
  unit: UnitState | null;
  /** systemd: why the Linux-AMD TUI's llama-server.service conflicts (enabled or running). */
  conflict: string | null;
  /** systemd: how long each start waits for llama-server and the model to appear, in seconds. */
  file_wait_secs: number | null;
  /** The launcher restarts a crashed server; false when not installed. */
  recovery: boolean;
  /** Scheduled task and LaunchAgent: the launcher's exit code (1 to 7) when it is not running
   *  and its last run failed, e.g. after recovery used up its restarts. systemd uses `unit`. */
  failed_exit_code: number | null;
  /** Scheduled task: the task under ion's name is not the one ion registered, or ion's record says
   *  installed but no task is registered. `installed` is false then. */
  problem?: "not_ions" | "missing" | null;
  /** The bound preset's options that nobody has confirmed, so the next sign-in start is refused;
   *  absent when there are none. */
  unconfirmed_options?: string[];
}

/** What install_autostart did: installed, or (Linux) waiting to confirm a conflicting unit. */
export type AutostartInstall =
  | { status: "installed"; autostart: AutostartStatus; note: string | null }
  | { status: "confirm_conflict"; autostart: AutostartStatus; conflict: string }
  | { status: "refused"; autostart: AutostartStatus | null; status_error: string | null; decision: Decision };

/** What auto-start has to do with the presets a delete removes, for the user to decide on. */
export interface AutostartQuestion {
  /** Names these facts; the backend asks again when an answer names others. */
  review: string;
  /** "bound": the installed auto-start starts one of them. "unknown": ion cannot find out, and
   *  `reason` says why. "unbound": it starts none of them now, after an answer that no longer applies. */
  autostart: "bound" | "unknown" | "unbound";
  preset_name: string | null;
  /** Its server runs now: a re-bind is refused while it does. */
  running: boolean | null;
  reason: string | null;
  /** What a re-bind can choose; empty when all presets go. */
  presets: { id: string; name: string }[];
  /** The default among `presets`. */
  default_id: string | null;
  /** A re-bind's choice also becomes the default, in place of the deleted one. */
  becomes_default: boolean;
}

export type AutostartChoice = { choice: "rebind"; preset_id: string } | { choice: "remove" } | { choice: "leave" }
  /** Only reads the question again: nothing is changed or deleted. */
  | { choice: "ask" };
export type AutostartAnswer = AutostartChoice & { review: string };

/** What a preset delete did: deleted, or nothing yet because auto-start needs a decision first. */
export type PresetRemoval = { status: "deleted" } | ({ status: "confirm_autostart" } & AutostartQuestion);

export const api = {
  getPlatformInfo: () => invoke<PlatformInfo>("get_platform_info"),

  getHardwareInfo: () => invoke<HardwareInfo>("get_hardware_info"),

  checkServerStatus: (host: string, port: number) =>
    invoke<ServerStatus>("check_server_status", { host, port }),

  getServerState: () => invoke<ServerState>("get_server_state"),

  /** A start records `config`, and `presetId` when a saved setup is started, as the last used. */
  startServer: (config: ServerConfig, confirmed = false, presetId: string | null = null) =>
    invoke<StartStatus>("start_server", { config, confirmed, presetId }),

  /** What a launch policy says about starting this config; changes nothing. With
   *  replacingCurrent, what a restart of the running server would choose. */
  checkLaunch: (config: ServerConfig, replacingCurrent = false) =>
    invoke<LaunchCheck>("check_launch", { config, replacingCurrent }),

  /** Whether to check an unchanged launch again; changes nothing. */
  launchRecheck: () => invoke<LaunchRecheck>("launch_recheck"),

  /** The sign-in task's server ion recognises, or null; changes nothing. */
  signInServer: () => invoke<SignInServer | null>("sign_in_server"),

  /** Ends the sign-in task by the Stop task path and waits for its port to be free. */
  stopSignInServer: () => invoke<void>("stop_sign_in_server"),

  /** Puts ion's own engine key on the system clipboard for the chat page's key prompt, unless
   *  the running launch passes its own key option or ion has no key file yet. */
  copyEngineKey: () => invoke<CopyKeyStatus>("copy_engine_key"),

  /** Opens `url` in the system browser. The backend accepts only https://huggingface.co/ pages
   *  and loopback http:// addresses, and refuses every other URL with a validation error. */
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),

  /** Opens the folder that holds the model at `path` in the file manager. The backend refuses a
   *  path outside the configured models folder with a validation error. */
  openModelFolder: (path: string) => invoke<void>("open_model_folder", { path }),

  getLaunchPolicyFeatures: () => invoke<LaunchPolicyFeatures>("get_launch_policy_features"),

  listControls: (scope: ControlScope) =>
    invoke<ControlGroup[]>("list_controls", { scope }),

  getPolicyStop: () => invoke<PolicyStopStatus | null>("get_policy_stop"),

  acknowledgePolicyStop: () => invoke<void>("acknowledge_policy_stop"),

  stopServer: (serverId?: number) => invoke<void>("stop_server", { serverId }),

  /** Checks again whether the starting server `serverId` is ready, after its readiness checks ended
   *  without an answer; the same process is checked and nothing starts. Refused unless its
   *  readiness is unknown. */
  recheckServerReadiness: (serverId: number) => invoke<void>("recheck_server_readiness", { serverId }),

  /** Models that can be loaded (for pickers). */
  listModels: () =>
    invoke<LocalModel[]>("list_models").then((all) => all.filter((m) => !m.incomplete)),

  /** Every model on disk, incomplete ones included (Home's model list). */
  listAllModels: () => invoke<LocalModel[]>("list_models"),

  /** Deletes the model at `path` as the review the user confirmed says (`planId` and `review`, from
   *  `deletePlan`), the offered files too with `includeOptional`, and the offered picture files with
   *  `includePicture`. Refused with a conflict of
   *  kind `review_changed` (`details.changed`: "files", "usage") when the files or what uses the
   *  model changed since, and of kind `paths_busy` while earlier model or path work holds the locks. */
  deleteModel: (path: string, planId: string, review: string, includeOptional: boolean, includePicture = false) =>
    invoke<void>("delete_model", { path, planId, review, includeOptional, ...(includePicture && { includePicture }) }),

  /** What deleting the model at `path` removes, offers and keeps, what uses the model, and the
   *  review token over both. */
  deletePlan: (path: string) => invoke<DeletePlan>("delete_plan", { path }),

  /** @deprecated What uses a model, worded for display. Read `DeletePlan.usage` instead. */
  modelUsage: (path: string) => invoke<string[]>("model_usage", { path }),

  listModelCatalog: () => invoke<CatalogEntry[]>("list_model_catalog"),

  checkHfAuth: () => invoke<boolean>("check_hf_auth"),

  /** With `confirmAll`, `plan` is the whole-repo plan the user reviewed; it downloads only while
   *  the plan still matches. `picture` counts for one quant only; without it the repository's
   *  picture files are left out. */
  downloadModel: (repoId: string, quant: string | null, confirmAll = false, requestId?: string, plan?: WholeRepoPlan, picture?: PictureChoice) =>
    invoke<DownloadOutcome>("download_model", { repoId, quant, confirmAll, requestId, plan, ...(picture && { picture }) }),

  /** Stop the running download; what it has written stays to resume from. */
  cancelDownload: (requestId?: string) => invoke<boolean>("cancel_download", { requestId }),

  /** The running download, or null when none runs or its end event is on its way. */
  getDownloadState: () => invoke<DownloadSnapshot | null>("get_download_state"),

  runDoctorChecks: () => invoke<DoctorReport>("run_doctor_checks"),

  getAdvancedDetails: () => invoke<AdvancedDetails>("get_advanced_details"),
  getEngineDevices: () => invoke<EngineDevices>("get_engine_devices"),
  getAdvancedCapabilities: () => invoke<AdvancedCapabilities>("get_advanced_capabilities"),
  getRequestObservations: (serverId: number) => invoke<RequestObservations>("get_request_observations", { serverId }),

  listPresets: () => invoke<PresetStore>("list_presets"),

  createPreset: (
    name: string,
    modelPath: string,
    host: string,
    port: number,
    opts: LlamaOptions = {},
    confirmed = false
  ) =>
    invoke<PresetWriteResult>("create_preset", {
      name,
      modelPath,
      host,
      port,
      ctxSize: opts.ctx_size ?? null,
      nGpuLayers: opts.n_gpu_layers ?? null,
      threads: opts.threads ?? null,
      extraArgs: opts.extra_args ?? null,
      advanced: opts.advanced ?? null,
      extensions: opts.extensions ?? null,
      confirmed,
    }),

  updatePreset: (
    id: string,
    name: string,
    modelPath: string,
    host: string,
    port: number,
    opts: LlamaOptions = {},
    confirmed = false
  ) =>
    invoke<PresetWriteResult>("update_preset", {
      id,
      name,
      modelPath,
      host,
      port,
      ctxSize: opts.ctx_size ?? null,
      nGpuLayers: opts.n_gpu_layers ?? null,
      threads: opts.threads ?? null,
      extraArgs: opts.extra_args ?? null,
      advanced: opts.advanced ?? null,
      extensions: opts.extensions ?? null,
      confirmed,
    }),

  /** Without `autostart`, a preset the installed auto-start starts is not deleted: the question comes back. */
  deletePreset: (id: string, autostart?: AutostartAnswer) =>
    invoke<PresetRemoval>("delete_preset", autostart ? { id, autostart } : { id }),

  /** `confirm_options`: the preset turns on options nobody has confirmed, so nothing was saved. */
  setDefaultPreset: (id: string | null) =>
    invoke<{ rebound: boolean; note: string | null } | ConfirmStatus>("set_default_preset", { id }),

  getSettings: () => invoke<Settings>("get_settings"),
  /** A Save writes the fields `settings` changed from the copy its `revision` names, and drops
   *  the ion-default record of each field whose value it changes; `dropMarkers` names fields
   *  whose record it drops even at an unchanged value, as a decision action's Settings patch
   *  does. Resolves to the Settings the file holds after the save. A field that changed on disk
   *  since that copy was read, and that the save changes to another value, rejects with a
   *  `settings_conflict` (see `settingsConflict`) and writes nothing. */
  updateSettings: (settings: Settings, dropMarkers?: string[]) =>
    invoke<Settings>("update_settings", dropMarkers ? { settings, dropMarkers } : { settings }),
  getIonDefaults: () => invoke<IonDefaults>("get_ion_defaults"),
  /** The field's current value becomes the user's; the value does not change. */
  keepSettingValue: (field: string) => invoke<IonDefaults>("keep_setting_value", { field }),
  /** The field gets this platform's shipped value back, as an ion default (use_ion_default). */
  restoreIonDefault: (field: string) => invoke<IonDefaults>("use_ion_default", { field }),
  dismissDefaultsNotice: () => invoke<IonDefaults>("dismiss_defaults_notice"),
  getEnvironmentInfo: () => invoke<EnvironmentInfo>("get_environment_info"),
  getPaths: () => invoke<PathSettings>("get_paths"),
  /** The engine path settings.json holds where paths.json sets another or none; null otherwise. */
  getUnusedEnginePath: () => invoke<string | null>("get_unused_engine_path"),
  /** Removes only that engine path from settings.json, while it is still `stored` and unused; refuses otherwise. */
  forgetUnusedEnginePath: (stored: string) => invoke<void>("forget_unused_engine_path", { stored }),
  updatePaths: (paths: PathSettings, confirmMigration = false) =>
    invoke<PathsUpdate>("update_paths", { paths, confirmMigration }),
  getHfAuthStatus: () => invoke<HfAuthStatus>("get_hf_auth_status"),
  saveHfToken: (token: string) => invoke<HfAuthStatus>("save_hf_token", { token }),
  /** How Start reads these llama-server extra arguments: refused, or split otherwise than before. */
  checkExtraArgs: (value: string) => invoke<ExtraArgsCheck>("check_extra_args", { value }),
  /** How a start reads these allowed web pages: refused, or with what several addresses need. */
  checkWebPages: (value: string) => invoke<WebPagesCheck>("check_web_pages", { value }),
  clearHfToken: () => invoke<HfAuthStatus>("clear_hf_token"),
  /** Asks about an auto-start that starts one of them, as deletePreset does. */
  clearAllPresets: (autostart?: AutostartAnswer) =>
    invoke<PresetRemoval>("clear_all_presets", autostart ? { autostart } : {}),
  getAutostartStatus: () => invoke<AutostartStatus>("get_autostart_status"),
  installAutostart: (confirmConflict = false) =>
    invoke<AutostartInstall>("install_autostart", { confirmConflict }),
  /** Saves whether the launcher restarts a crashed server; returns the refreshed status. */
  setAutostartRecovery: (enabled: boolean) => invoke<AutostartStatus>("set_autostart_recovery", { enabled }),
  uninstallAutostart: () => invoke<AutostartStatus>("uninstall_autostart"),
  /** Stops the auto-start job's server; it starts again at the next login. */
  stopAutostartServer: () => invoke<void>("stop_autostart_server"),
  /** The last lines of the auto-start launcher's log, engine output included. */
  readAutostartLog: () => invoke<string[]>("read_autostart_log"),
  /** The server log lines ion's backend keeps, ion's own lifecycle lines included, oldest first: the newest
   *  500 and at most 1 MiB of text, about ten times what 500 typical lines take. Engine lines past 8 KiB arrive
   *  cut, so do verbose request dumps and progress written with `\r` only. */
  serverLog: () => invoke<LogEvent[]>("server_log"),
  /** Empties the kept server log; every window then receives `server://log-cleared`. */
  clearServerLog: () => invoke<void>("clear_server_log"),
  /** Opens the pop-out log window, or focuses it when it is already open. */
  openLogWindow: () => invoke<void>("open_log_window"),
};

export const events = {
  onLog: (handler: (evt: LogEvent) => void): Promise<UnlistenFn> =>
    listen<LogEvent>("server://log", (e) => handler(e.payload)),

  /** `through`: the clear covers every line numbered up to it; a line numbered above it was
   *  recorded after the clear, whichever reaches the window first. */
  onLogCleared: (handler: (through: number) => void): Promise<UnlistenFn> =>
    listen<{ through: number }>("server://log-cleared", (e) => handler(e.payload.through)),

  onStarted: (handler: (state: ServerState) => void): Promise<UnlistenFn> =>
    listen<ServerState>("server://started", (e) => handler(e.payload)),

  onReady: (handler: (state: ServerState) => void): Promise<UnlistenFn> =>
    listen<ServerState>("server://ready", (e) => handler(e.payload)),

  /** A starting server's readiness checks ended without an answer, or a Retry began them again. */
  onReadiness: (handler: (state: ServerState) => void): Promise<UnlistenFn> =>
    listen<ServerState>("server://readiness", (e) => handler(e.payload)),

  onStopping: (handler: (state: ServerState) => void): Promise<UnlistenFn> =>
    listen<ServerState>("server://stopping", (e) => handler(e.payload)),

  onExited: (handler: (evt: ExitEvent) => void): Promise<UnlistenFn> =>
    listen<ExitEvent>("server://exited", (e) => handler(e.payload)),

  onDownloadStarted: (
    handler: (evt: DownloadStarted) => void
  ): Promise<UnlistenFn> =>
    listen<DownloadStarted>("download://started", (e) => handler(e.payload)),

  onDownloadProgress: (
    handler: (evt: DownloadProgress) => void
  ): Promise<UnlistenFn> =>
    listen<DownloadProgress>("download://progress", (e) => handler(e.payload)),

  onDownloadFinished: (
    handler: (evt: DownloadFinished) => void
  ): Promise<UnlistenFn> =>
    listen<DownloadFinished>("download://finished", (e) => handler(e.payload)),

  onDownloadError: (
    handler: (evt: DownloadErrorEvent) => void
  ): Promise<UnlistenFn> =>
    listen<DownloadErrorEvent>("download://error", (e) => handler(e.payload)),

  onDownloadCancelled: (
    handler: (evt: DownloadCancelled) => void
  ): Promise<UnlistenFn> =>
    listen<DownloadCancelled>("download://cancelled", (e) => handler(e.payload)),
};

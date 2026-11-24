# Home Screen Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Dashboard, Models, Server and Presets pages with one Home screen: the configuration Start will launch on top, every model below with its fit checked in the background, saved setups under their model.

**Architecture:** Three pure TypeScript modules decide everything testable: `rowState.ts` maps a launch check answer to a row state, `checkQueue.ts` runs `check_launch` one configuration at a time with a per-configuration cache, and `homeModel.ts` builds rows and picks the top card. React components render them. Rust adds core finding limit names to the launch policy decisions and a `last_used` record in the preset store, written by `start_server`.

**Tech Stack:** Tauri 2, Rust (edition 2021), React 19, TypeScript, Tailwind v4, Zustand v5; frontend tests are `scripts/test-*.mjs` (esbuild bundle + `node:assert`), Rust tests are `cargo test --locked`.

**Spec:** `docs/superpowers/specs/2026-11-22-home-screen-design.md`

**Scope:** This repository only. The private provider work the spec lists (file trust until size or modification time change, the `unmeasured` and `reduced_context` limit names, finding texts in GB) has its own plan in the private repository and lands before Home ships. Nothing in this plan depends on private code; without those changes Home still works, with unmeasured models shown as Doesn't fit and no Tight state. SP8 Phase 4's card control arrives as launch policy extension controls, which the top card's Options render through the existing `ExtensionControls`; Phase 4's own plan defines preset and server kinds and adds them to the setup rows.

## Global Constraints

- Colors: zinc neutral, sky actions and navigation, cyan healthy or running, orange warnings and transitions, rose errors and destructive actions only (`docs/conventions.md`). "Chosen automatically" uses neutral or cyan styling, never rose.
- Confirmations: two inline actions backed by Rust `confirm_*` responses; never `window.confirm`. Model references need the additional confirmation they have today.
- IPC only through `src/api/tauri.ts`; payload fields snake_case, invoke arguments camelCase; one Zustand store; page selection through state.
- Home never parses headline or finding text. States come from `outcome`, `transient` and finding `limit` names.
- Limit names, exactly: `unmeasured`, `reduced_context`, `provider_failure`, `setup`.
- One `check_launch` in flight at a time from Home. Transient refusals count as Checking for 30 s (`TRANSIENT_GIVE_UP_MS = 30000`), then Can't check.
- Memory is shown in GB with one decimal; no raw byte counts anywhere on Home.
- Free Herd (`features.checks_launches` false): rows run no checks and show size only; Start behaves as today.
- The sign-in launcher (`--serve-preset`) never writes `last_used`.
- Sidebar: Home, Doctor, Settings. Home is the start page.

## Review Focus

1. **The model list changes while checks run** (a download finishes, a model is deleted): queued checks for removed rows are dropped and new rows are queued, with no answer shown under the wrong row. Pinned in Task 4 (`setConfigs drops removed and queues added`).
2. **A server is already running when Home opens** (sign-in task or an earlier session): the top card shows it as Running and rows are checked with `replacing_current`. Pinned in Task 5 (`running server owns the top card`).
3. **`last_used` names a model file that no longer exists:** the top card falls back to the default preset, then the first model, never an empty card or a crash. Pinned in Task 5 (`missing last-used model falls back`).
4. **The engine cannot be prepared at all** (missing llama-server): every check rejects with the same error; Home shows one Setup banner, not one error per row. Pinned in Task 3 (`check errors are a setup problem`) and Task 9 (`one setup banner`).
5. **Start clicked while the top card shows a kept, rechecking answer:** Start stays disabled until a fresh answer for the current trigger revision arrives. Pinned in Task 3 (`kept answer never enables Start`).

---

### Task 1: Core limit names on launch policy decisions

**Files:**

- Modify: `desktop/src-tauri/src/launch_policy/decision.rs` (constructors at the "provider_*", `watched_without_watch`, `registration_problem`, `missing_extension`, `untrusted_policy` functions; tests module)
- Modify: `desktop/src-tauri/src/launch_policy/mod.rs` (re-export the constants)
- Modify: `docs/sdd/SDD-02-herd-release-hardening.md` (FR-34 text)

**Interfaces:**

- Produces (Rust, public to providers): `pub const LIMIT_UNMEASURED: &str = "unmeasured"`, `pub const LIMIT_REDUCED_CONTEXT: &str = "reduced_context"`, `pub const LIMIT_PROVIDER_FAILURE: &str = "provider_failure"`, `pub const LIMIT_SETUP: &str = "setup"`, re-exported from `crate::launch_policy`.
- Produces (JSON): refusals from `provider_failed`, `provider_unreadable`, `provider_cancelled`, `watched_without_watch` carry a finding with `"limit":"provider_failure"`; refusals from `registration_problem`, `missing_extension`, `untrusted_policy` carry `"limit":"setup"`. `watched_without_watch` gains a finding (field `engine`) so it has somewhere to carry the limit. Transient constructors (`provider_timed_out`, `provider_not_called`, `provider_busy`, `option_list_unavailable`) are unchanged.

- [ ] **Step 1: Write the failing tests** in `decision.rs` tests:

```rust
#[test]
fn core_failures_carry_limit_names() {
    let limit = |d: &Decision| d.findings.iter().find_map(|f| f.limit.clone());
    for d in [provider_failed("x"), provider_unreadable("x", "why"), provider_cancelled("x"), watched_without_watch("x")] {
        assert_eq!(limit(&d).as_deref(), Some(LIMIT_PROVIDER_FAILURE), "{}", d.headline);
        assert!(d.validate().is_ok());
    }
    for d in [registration_problem("p"), missing_extension("x"), untrusted_policy("/p", "why")] {
        assert_eq!(limit(&d).as_deref(), Some(LIMIT_SETUP), "{}", d.headline);
    }
    for d in [provider_timed_out("x"), provider_not_called("x"), provider_busy("x"), option_list_unavailable()] {
        assert!(d.transient && limit(&d).is_none(), "{}", d.headline);
    }
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test --locked core_failures_carry_limit_names` in `desktop/src-tauri`
Expected: FAIL, `LIMIT_PROVIDER_FAILURE` not found.

- [ ] **Step 3: Add the four constants and `.with_limit(...)` on the named constructors' findings.** Doc comment on the constants: optional names a provider may set on a finding so the desktop can tell states apart; `unmeasured` on a refusal means no measured profile covers this model and shape; `reduced_context` on an admit means the advisor chose a smaller context than it would with more free memory.

- [ ] **Step 4: Run the whole suite**

Run: `cargo test --locked` in `desktop/src-tauri`
Expected: PASS. Golden JSON tests that pin these refusals are updated to include the limit, and nothing else in them changes.

- [ ] **Step 5: Document the names in SDD-02 FR-34.** After the sentence that defines a refusal's findings, add one sentence: "Four finding limit names are reserved and optional: `unmeasured` and `reduced_context`, which providers may set, and `provider_failure` and `setup`, which only Herd's core sets; the desktop reads states from them and never from text." Add to FR-34's acceptance: "core provider failures carry `provider_failure`, registration and machine-policy refusals carry `setup` (test)".

- [ ] **Step 6: Commit**

```bash
git add desktop/src-tauri/src/launch_policy/decision.rs desktop/src-tauri/src/launch_policy/mod.rs docs/sdd/SDD-02-herd-release-hardening.md
git commit -m "Mark core launch refusals with finding limit names"
```

### Task 2: `last_used` record in the preset store

**Files:**

- Modify: `desktop/src-tauri/src/commands/presets.rs` (`PresetStore`, new `record_last_used`, tests)
- Modify: `desktop/src-tauri/src/commands/server.rs` (`start_server` signature and its `Ok(StartStatus::Started)` path)
- Modify: `desktop/src/api/tauri.ts` (`PresetStore`, `LastUsed`, `startServer`)

**Interfaces:**

- Produces (Rust):
  - `#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)] pub struct LaunchOptions { ctx_size: Option<u32>, n_gpu_layers: Option<i32>, threads: Option<u32>, extra_args: Option<String>, extensions: ExtensionValues }` (same serde attributes as `ServerConfig`'s fields).
  - `pub struct LastUsed { pub config: ServerConfig, pub preset_id: Option<String>, pub per_model: BTreeMap<String, LaunchOptions> }` keyed by `model_path`.
  - `PresetStore` gains `#[serde(default, skip_serializing_if = "Option::is_none")] pub last_used: Option<LastUsed>`.
  - `pub(crate) fn record_last_used(config: &ServerConfig, preset_id: Option<String>) -> HerdResult<()>` through `mutate_store(store_location, …)`; sets `config` and `preset_id`, inserts `per_model[config.model_path]`.
  - `start_server(app, state, config, confirmed: Option<bool>, preset_id: Option<String>)`; after a successful start it calls `record_last_used` on a blocking thread and, on error, writes one `[herd]` log line and still returns `Started`.
- Produces (TS): `interface LaunchOptions extends LlamaOptions {}`, `interface LastUsed { config: ServerConfig; preset_id: string | null; per_model: Record<string, LaunchOptions> }`, `PresetStore.last_used?: LastUsed | null`, `api.startServer(config, confirmed = false, presetId: string | null = null)` invoking with `{ config, confirmed, presetId }`.

- [ ] **Step 1: Write the failing tests** in `presets.rs` tests (use the existing temp-dir pattern with `*_at` helpers; add `record_last_used_at(path, config, preset_id)` as the testable core of `record_last_used`):

```rust
#[test]
fn last_used_records_config_and_per_model_options() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("presets.json");
    let a = ServerConfig { model_path: "a.gguf".into(), ctx_size: Some(8192), ..test_config() };
    let b = ServerConfig { model_path: "b.gguf".into(), threads: Some(4), ..test_config() };
    record_last_used_at(&path, &a, None).unwrap();
    record_last_used_at(&path, &b, Some("p1".into())).unwrap();
    let store = load_store_at(&path, true).unwrap();
    let last = store.last_used.unwrap();
    assert_eq!(last.config.model_path, "b.gguf");
    assert_eq!(last.preset_id.as_deref(), Some("p1"));
    assert_eq!(last.per_model["a.gguf"].ctx_size, Some(8192));
    assert_eq!(last.per_model["b.gguf"].threads, Some(4));
}

#[test]
fn last_used_survives_preset_writes_and_old_files() {
    // A presets.json without last_used loads with None; a preset create keeps an existing last_used.
}
```

Fill the second test with: write `{"presets":[],"default_id":null}`, load, assert `last_used.is_none()`; record one, create a preset with `create_preset_at`, reload, assert `last_used.is_some()`.

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test --locked last_used` in `desktop/src-tauri`
Expected: FAIL, `record_last_used_at` not found.

- [ ] **Step 3: Implement the types, `record_last_used_at`/`record_last_used`, and the `start_server` change.** The sign-in launcher (`launcher.rs`) does not call it; check with `grep -n record_last_used src/launcher.rs` returning nothing.

- [ ] **Step 4: Run the whole suite and the frontend build**

Run: `cargo test --locked` in `desktop/src-tauri`, then `npm run build` in `desktop`
Expected: both PASS. The golden `{"status":"started"}` test is unchanged.

- [ ] **Step 5: Commit**

```bash
git add desktop/src-tauri/src/commands/presets.rs desktop/src-tauri/src/commands/server.rs desktop/src/api/tauri.ts
git commit -m "Record the last started configuration in the preset store"
```

### Task 3: Row state mapping

**Files:**

- Create: `desktop/src/lib/rowState.ts`
- Test: `desktop/scripts/test-row-state.mjs` (same esbuild `load()` pattern as `test-launch-check.mjs`)

**Interfaces:**

- Consumes: `LaunchCheck` from `src/api/tauri.ts`.
- Produces:
  - `export const TRANSIENT_GIVE_UP_MS = 30000;`
  - `export type RowKind = "checking" | "fits" | "tight" | "doesnt_fit" | "not_measured" | "cant_check" | "setup" | "no_info";`
  - `export interface CheckAnswer { check: LaunchCheck | null; error: string | null; revision: string; transientSince: number | null }`
  - `export interface RowView { kind: RowKind; text: string; context: number | null; rechecking: boolean }`
  - `export function rowState(answer: CheckAnswer | null, opts: { checksLaunches: boolean; revision: string; now: number }): RowView`
  - `export function startEnabled(answer: CheckAnswer | null, opts: { checksLaunches: boolean; revision: string; now: number }): boolean`
  - `export function contextOf(check: LaunchCheck): number | null` (from `check.launch`'s `--ctx-size` words, else the applied proposal with `field === "ctx_size"`).

Rules, in order: free Herd → `no_info` unless `error` (then `setup`); no answer → `checking`; `error` → `setup` with the error as text; finding limit `setup` → `setup`; `provider_failure` → `cant_check`; `transient` and `now - transientSince < 30000` → `checking` with the headline; `transient` past that → `cant_check`; refuse with `unmeasured` → `not_measured`; other refuse → `doesnt_fit` with the first finding's text, else the headline; admit with `reduced_context` → `tight`; admit → `fits`. `rechecking` is `answer.revision !== opts.revision`. `startEnabled` is true only for `fits`, `tight` or `no_info` with `rechecking` false.

- [ ] **Step 1: Write the failing tests**

```js
const { rowState, startEnabled, TRANSIENT_GIVE_UP_MS } = await load("src/lib/rowState.ts");
const base = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const f = (limit, text = "t") => ({ field: "engine", value: null, provenance: null, limit, text });
const ans = (check, extra = {}) => ({ check, error: null, revision: "r1", transientSince: null, ...extra });
const o = { checksLaunches: true, revision: "r1", now: 1000 };
// fits / tight / not measured / doesnt fit
assert.equal(rowState(ans(base), o).kind, "fits");
assert.equal(rowState(ans({ ...base, findings: [f("reduced_context", "why")] }), o).kind, "tight");
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f("unmeasured")] }), o).kind, "not_measured");
assert.deepEqual(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f(null, "needs 6.0 GB more")] }), o).text, "needs 6.0 GB more");
// core categories
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f("provider_failure")] }), o).kind, "cant_check");
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f("setup")] }), o).kind, "setup");
// transient: checking, then can't check after 30 s
const tr = ans({ ...base, outcome: "refuse", transient: true, headline: "still checking" }, { transientSince: 0 });
assert.equal(rowState(tr, { ...o, now: TRANSIENT_GIVE_UP_MS - 1 }).kind, "checking");
assert.equal(rowState(tr, { ...o, now: TRANSIENT_GIVE_UP_MS }).kind, "cant_check");
// check errors are a setup problem
assert.equal(rowState(ans(null, { error: "llama-server not found" }), o).kind, "setup");
// free Herd
assert.equal(rowState(null, { ...o, checksLaunches: false }).kind, "no_info");
assert.equal(startEnabled(null, { ...o, checksLaunches: false }), true);
// kept answer never enables Start
const kept = ans(base, { revision: "r0" });
assert.equal(rowState(kept, o).rechecking, true);
assert.equal(startEnabled(kept, o), false);
assert.equal(startEnabled(ans(base), o), true);
console.log("row state: ok");
```

- [ ] **Step 2: Run to verify it fails**

Run: `node scripts/test-row-state.mjs` in `desktop`
Expected: FAIL, cannot resolve `src/lib/rowState.ts`.

- [ ] **Step 3: Implement `rowState.ts`** following the rules above.

- [ ] **Step 4: Run to verify it passes**

Run: `node scripts/test-row-state.mjs`
Expected: `row state: ok`

- [ ] **Step 5: Commit**

```bash
git add desktop/src/lib/rowState.ts desktop/scripts/test-row-state.mjs
git commit -m "Map launch check answers to Home row states"
```

### Task 4: Background check queue

**Files:**

- Create: `desktop/src/lib/checkQueue.ts`
- Test: `desktop/scripts/test-check-queue.mjs`

**Interfaces:**

- Consumes: `CheckAnswer` from Task 3; `checkKey` from `src/lib/launchCheck.ts` (its form part only: call `checkKey(config, "", replacingCurrent)`).
- Produces:
  - `export interface QueueApi { check(config: ServerConfig, replacingCurrent: boolean): Promise<LaunchCheck> }`
  - `export interface CheckQueue { setConfigs(entries: { id: string; config: ServerConfig }[]): void; setRevision(revision: string, replacingCurrent: boolean): void; recheck(id: string): void; answer(id: string): CheckAnswer | null; subscribe(listener: () => void): () => void; stop(): void }`
  - `export function createCheckQueue(api: QueueApi, now: () => number, priority?: string): CheckQueue`; `priority` is the id checked first (the top card).

Behavior: one `api.check` in flight. `setConfigs` drops entries whose id is gone (their in-flight answer is discarded when it returns) and queues new or changed entries; an entry whose form key changed loses its answer (shows Checking). `setRevision` with a new revision queues every entry again but keeps answers, so rows show them as rechecking. An answer is stored with the revision it was asked under; a rejected promise stores `error: String(e)`. A transient answer keeps the `transientSince` of the previous transient answer for the same form key, else `now()`; a transient entry is queued again after 2 s.

- [ ] **Step 1: Write the failing tests** with a controllable fake api (an array of pending `{config, resolve, reject}`):
  - `one check at a time`: `setConfigs` with three entries → exactly one pending call; resolving it → the next call starts.
  - `priority first`: with `priority = "top"`, the first call's config is the `top` entry's.
  - `setConfigs drops removed and queues added`: remove entry B while B is in flight, resolve B → `answer("B")` is null and no listener sees a B answer; add entry D → D gets checked.
  - `revision keeps answers`: after all answered under `r1`, `setRevision("r2")` → `answer(id).revision` is still `"r1"` until its new answer arrives, then `"r2"`.
  - `errors are stored`: a rejected check → `answer(id).error` is the message.
  - `transient keeps its first time`: two transient answers for the same form → `transientSince` equals the first `now()`.

- [ ] **Step 2: Run to verify it fails**

Run: `node scripts/test-check-queue.mjs`
Expected: FAIL, cannot resolve `src/lib/checkQueue.ts`.

- [ ] **Step 3: Implement `checkQueue.ts`.** Retry timer for transient entries uses an injected timer pair (`set`/`clear`) like `BROWSER_TIMERS` in `launchCheck.ts`, so tests can flush it.

- [ ] **Step 4: Run to verify it passes**

Run: `node scripts/test-check-queue.mjs`
Expected: all cases pass.

- [ ] **Step 5: Commit**

```bash
git add desktop/src/lib/checkQueue.ts desktop/scripts/test-check-queue.mjs
git commit -m "Check Home rows one launch at a time with kept answers"
```

### Task 5: Rows and the top card

**Files:**

- Create: `desktop/src/lib/homeModel.ts`
- Test: `desktop/scripts/test-home-model.mjs`

**Interfaces:**

- Consumes: `LocalModel`, `Preset`, `PresetStore`, `LastUsed`, `ServerConfig`, `ServerState` from `src/api/tauri.ts`; `presetConfig` from `src/lib/launchPolicy.ts`.
- Produces:
  - `export interface HomeRow { id: string; kind: "model" | "setup"; model: LocalModel; preset: Preset | null; config: ServerConfig; isDefault: boolean }` with ids `model:<path>` and `setup:<preset id>`.
  - `export function homeRows(models: LocalModel[], store: PresetStore, defaults: { host: string; port: number }): HomeRow[]`: each complete model, then its setups (presets whose `model_path` equals it) sorted by name; a model row's config is the model with `store.last_used.per_model[path]` options, else blank options; presets whose model is missing are listed last under a synthetic row named by their path with `incomplete: "model file not found"`.
  - `export type TopCard = { kind: "running" } | { kind: "config"; rowId: string; config: ServerConfig; label: "Last used" | "Sign-in default" | "Selected" } | { kind: "empty" }`
  - `export function topCard(rows: HomeRow[], store: PresetStore, server: ServerState, selected: string | null): TopCard`: a running managed or autostart server → `running`; else the `selected` row; else `last_used` if its model is in `rows`; else the default preset's row ("Sign-in default"); else the first model row; else `empty`.

- [ ] **Step 1: Write the failing tests**
  - `rows group setups under their model` (two models, three presets; the order and ids are as above; `isDefault` true only for `default_id`).
  - `model row uses its last options` (`per_model["a.gguf"].ctx_size = 8192` → row config `ctx_size` 8192; a model with no record → `ctx_size` null).
  - `running server owns the top card` (server phase running → `{ kind: "running" }` whatever `last_used` says).
  - `missing last-used model falls back` (`last_used.config.model_path` not in models → the default preset's row, label "Sign-in default"; with no default → first model row, label "Selected").
  - `selection wins over last used`.

- [ ] **Step 2: Run to verify it fails**

Run: `node scripts/test-home-model.mjs`
Expected: FAIL, cannot resolve `src/lib/homeModel.ts`.

- [ ] **Step 3: Implement `homeModel.ts`.** Use the same "running" test the Dashboard uses today (`StatusHero`'s display logic) so autostart and external servers count.

- [ ] **Step 4: Run to verify it passes**

Run: `node scripts/test-home-model.mjs`
Expected: all cases pass.

- [ ] **Step 5: Commit**

```bash
git add desktop/src/lib/homeModel.ts desktop/scripts/test-home-model.mjs
git commit -m "Build Home rows and choose the top card"
```

### Task 6: Download panel and hardware line as components

**Files:**

- Create: `desktop/src/components/DownloadPanel.tsx` (moved from `pages/Models.tsx`: the download form, quant picker, custom repo, progress, result and dismiss)
- Create: `desktop/src/components/HardwareLine.tsx`
- Modify: `desktop/scripts/test-download-feedback.mjs` (import the moved component)
- Test: `desktop/scripts/test-hardware-line.mjs`

**Interfaces:**

- Produces: `export function DownloadPanel(props: { onClose: () => void }): JSX.Element` (reads and writes the download state in the store exactly as Models does today); `export function hardwareLine(hw: HardwareInfo | null): string` and `export function HardwareLine(): JSX.Element` (polls like Dashboard, `HARDWARE_POLL_MS`).
- `hardwareLine` format: per GPU with known memory `GPU <index> <free>/<total> GB free`, joined by ` · `, then `RAM <free>/<total> GB free`; numbers with one decimal from bytes / 1024³ for GPUs and the `*_gb` fields for RAM; null hardware → `"Reading hardware…"`.

- [ ] **Step 1: Write the failing test** `test-hardware-line.mjs`: two GPUs (16 GiB total, 8 GiB free; 24 GiB, 21.25 GiB free) and RAM 64/41 → `"GPU 0 8.0/16.0 GB free · GPU 1 21.3/24.0 GB free · RAM 41.0/64.0 GB free"`; a GPU with null memory is left out; null → `"Reading hardware…"`.
- [ ] **Step 2: Run it to verify it fails.** `node scripts/test-hardware-line.mjs` → FAIL (module missing).
- [ ] **Step 3: Implement `HardwareLine.tsx`, and move the download UI into `DownloadPanel.tsx`** without behavior changes. Point `test-download-feedback.mjs` at the new file.
- [ ] **Step 4: Run** `npm test` and `npm run build` in `desktop`. Expected: all test scripts pass and the build succeeds.
- [ ] **Step 5: Commit**

```bash
git add desktop/src/components/DownloadPanel.tsx desktop/src/components/HardwareLine.tsx desktop/src/pages/Models.tsx desktop/scripts/test-download-feedback.mjs desktop/scripts/test-hardware-line.mjs
git commit -m "Extract the download panel and add the hardware line"
```

### Task 7: Server log buffer, panel and pop-out window

**Files:**

- Create: `desktop/src-tauri/src/commands/server_log.rs` (buffer, commands, window)
- Modify: `desktop/src-tauri/src/commands/server.rs` (both `server://log` emit sites go through `server_log::push`)
- Modify: `desktop/src-tauri/src/state.rs` (`AppState.log: Arc<server_log::LogBuffer>`), `desktop/src-tauri/src/lib.rs` (register commands)
- Modify: `desktop/src-tauri/capabilities/default.json` (`"windows": ["main", "log"]`)
- Modify: `desktop/src/api/tauri.ts`, `desktop/src/store/appStore.ts` (load the backlog at startup; `clearLogs` calls the backend; listen for `server://log-cleared`)
- Create: `desktop/src/components/LogPanel.tsx`, `desktop/src/pages/LogWindow.tsx`
- Modify: `desktop/src/main.tsx` (render `LogWindow` when `location.search` has `view=log`)
- Test: Rust tests in `server_log.rs`; `desktop/scripts/test-log-panel.mjs`

**Interfaces:**

- Produces (Rust):
  - `pub const LOG_CAPACITY: usize = 500;`
  - `pub struct LogBuffer` (a `std::sync::Mutex<VecDeque<LogEvent>>`) with `pub fn push(&self, e: LogEvent)`, `pub fn snapshot(&self) -> Vec<LogEvent>`, `pub fn clear(&self)`.
  - `pub(crate) fn push(app: &AppHandle, e: LogEvent)`: records in `AppState.log`, then emits `server://log`, replacing the direct emits.
  - Commands: `server_log() -> Vec<LogEvent>`; `clear_server_log()` clears and emits `server://log-cleared` (no payload); `open_log_window()` focuses the window labelled `log` if it exists, else builds it with `WebviewWindowBuilder` at `index.html?view=log`, title "Herd — Server log", 900×600, min 480×320, native decorations.
- Produces (TS): `api.serverLog(): Promise<LogEvent[]>`, `api.clearServerLog(): Promise<void>`, `api.openLogWindow(): Promise<void>`, `api.onLogCleared(handler): Promise<UnlistenFn>`; `export function LogPanel(props: { collapsed: boolean; onToggle(): void; onPopOut?: () => void }): JSX.Element` (reads `logs` from the store; follows the bottom unless scrolled up); `export function LogWindow(): JSX.Element` (full-window `LogPanel` without the pop-out button); `export function panelOpen(server: ServerState, lines: number, userCollapsed: boolean | null): boolean` (a user toggle wins; otherwise open while starting or running, or when lines exist after a stop or failure; closed with no lines).

- [ ] **Step 1: Write the failing Rust test** in `server_log.rs`:

```rust
#[test]
fn buffer_keeps_the_last_500_lines() {
    let b = LogBuffer::default();
    for i in 0..(LOG_CAPACITY + 5) {
        b.push(LogEvent { id: Some(1), stream: "stdout".into(), message: i.to_string() });
    }
    let s = b.snapshot();
    assert_eq!(s.len(), LOG_CAPACITY);
    assert_eq!(s[0].message, "5");
    b.clear();
    assert!(b.snapshot().is_empty());
}
```

- [ ] **Step 2: Run it to verify it fails.** `cargo test --locked buffer_keeps_the_last_500_lines` gives FAIL (module missing).
- [ ] **Step 3: Implement `server_log.rs` and route both emit sites through `push`.** `grep -n '"server://log"' src-tauri/src/commands/server.rs` must then find no direct `app.emit`.
- [ ] **Step 4: Write the failing frontend test** `test-log-panel.mjs`:
  - `panelOpen` is open while starting or running, open after a stop with lines, closed with no lines, and a user collapse wins.
  - The store loads `server_log` lines at startup (fixture invoke returns two lines, and `logs.length` is 2).
  - A `server://log-cleared` event empties `logs`.
  - The `LogPanel` markup has "Server log", "Clear" and "Pop out", and `LogWindow` has no "Pop out".
- [ ] **Step 5: Run it to verify it fails.** `node scripts/test-log-panel.mjs` fails.
- [ ] **Step 6: Implement the API wrappers, store changes, `LogPanel`, `LogWindow` and the `main.tsx` switch.** Keep content-based classification as the current Server page log does.
- [ ] **Step 7: Run** `cargo test --locked`, `npm test` and `npm run build`. All pass.
- [ ] **Step 8: Commit**

```bash
git add desktop/src-tauri desktop/src desktop/scripts/test-log-panel.mjs
git commit -m "Keep recent server log lines and add the log panel and pop-out window"
```

### Task 8: Top card

**Files:**

- Create: `desktop/src/components/home/TopCard.tsx`
- Create: `desktop/src/components/home/StartProgress.tsx`
- Test: `desktop/scripts/test-top-card.mjs` (static render with `renderToStaticMarkup`)

**Interfaces:**

- Consumes: `TopCard` (Task 5), `rowState`/`startEnabled`/`contextOf` (Task 3), the Home `CheckQueue` (Task 4) whose priority entry id `"top"` is the top card's configuration (so its answer carries the revision `startEnabled` needs), `api.startServer(config, confirmed, presetId)` (Task 2), existing `LlamaOptionsFields`, `ExtensionControls`, `HerdDefaults`, `DecisionPanel`, `BindConfirmation`, `OpenChatButton`, `MlxChatConnection`, `PolicyStopNotice`, `ServingDiagnostics`.
- Produces: `export function TopCardView(props: { card: TopCard; check: CheckAnswer | null; view: RowView; canStart: boolean; options: ReactNode; onStart(): void; onSaveSetup(name: string): void }): JSX.Element` (pure, for tests) and `export function TopCardContainer(props: { card: TopCard; queue: CheckQueue; onConfigChange(config: ServerConfig): void; onSaved(): void }): JSX.Element` (wires state, ported from `pages/Server.tsx`: handleStart with the bind confirmation and refused status, save as setup). The log is not in the card; Home lays out `LogPanel` (Task 7) below the model list. Option edits call `onConfigChange` after `CHECK_DELAY_MS` (400 ms, from `launchCheck.ts`) without further edits; Home then updates the queue's `"top"` entry.
- `StartProgress` steps, in order, from the server state and lifecycle events: "Checking fit", "Starting engine", "Loading model", "Ready". Failures keep the card with the reason and the log open.

Copy fixed by the spec: "Last used" / "Sign-in default" / "Selected" label; "✓ Fits · context N chosen automatically" when a context proposal was applied, else "✓ Fits · context N"; "◐ Tight · context N"; Start button label "Start server", disabled label "Checking…" while checking; "Save as setup"; Options folded by default with the summary "Options (context, GPU layers, extra arguments)".

- [ ] **Step 1: Write the failing test**: render `TopCardView` for fits (button enabled, text contains "Fits · context 32,768"), checking (button disabled, "Checking…"), not measured (no "Start server" button, a "Measure this model" button), kept answer (`canStart` false → disabled), running (shows "Stop" and the endpoint). Assert no output contains "bytes" and that the fits state contains no `rose-` class.
- [ ] **Step 2: Run** `node scripts/test-top-card.mjs` → FAIL (module missing).
- [ ] **Step 3: Implement `TopCardView`, `StartProgress` and `TopCardContainer`.** Port the start, bind confirmation, refusal, restart-preview and save-preset logic from `Server.tsx` unchanged. Only its layout changes.
- [ ] **Step 4: Run** `node scripts/test-top-card.mjs`, `npm test`, `npm run build`. Expected: all pass.
- [ ] **Step 5: Commit**

```bash
git add desktop/src/components/home/TopCard.tsx desktop/src/components/home/StartProgress.tsx desktop/scripts/test-top-card.mjs
git commit -m "Add the Home top card with start progress"
```

### Task 9: Model list, setups and the Measure panel

**Files:**

- Create: `desktop/src/components/home/ModelList.tsx`
- Create: `desktop/src/components/home/MeasurePanel.tsx`
- Test: `desktop/scripts/test-model-list.mjs`

**Interfaces:**

- Consumes: `HomeRow[]` (Task 5), `CheckQueue` (Task 4), `rowState` (Task 3), `DownloadPanel` (Task 6), existing preset API calls (`setDefaultPreset`, `deletePreset` with its inline confirmation, edit through the top card's Options).
- Produces: `export function ModelListView(props: { rows: HomeRow[]; views: Record<string, RowView>; selected: string | null; runningRowId: string | null; onSelect(id: string): void; onMeasure(id: string): void; setupBanner: string | null }): JSX.Element` (pure) and `export function ModelList(props: { rows: HomeRow[]; queue: CheckQueue; selected: string | null; onSelect(id: string): void }): JSX.Element`.
- `setupBanner`: when every checked row is `setup` with the same text, the list shows that text once above the rows, with a link to Settings, and each row shows "—".
- Row text: "✓ fits · context N", "◐ tight · context N", "✕ doesn't fit", "○ not measured yet", "Couldn't check: the headline" with **Try again** (calls `queue.recheck(id)`), "checking fit…"; a rechecking row adds a small "rechecking" mark. While a server runs, the row whose config matches it (`runningRowId`) shows "Running", and every other fits or tight row ends with "if you switch". Sizes in GB with one decimal.
- `MeasurePanel` fixed text: "Herd can only promise a fit for models your launch policy provider has measured. This model hasn't been measured yet." Below it, the `unmeasured` finding's text.
- Setup rows have a menu: **Set as sign-in default**, **Edit** (selects it into the top card with Options open), **Delete** with the existing two-step inline confirmation.

- [ ] **Step 1: Write the failing test**: render `ModelListView` with one row of each state and assert each row text above; with `runningRowId` set, that row shows "Running" and a fits row shows "if you switch"; `one setup banner`: three rows all `setup` with text "llama-server not found" → the text appears exactly once and each row shows "—"; a not-measured row renders a "Measure" button; selecting is by click handler (assert the handler prop is wired via the `data-row-id` attribute in the markup).
- [ ] **Step 2: Run** `node scripts/test-model-list.mjs` → FAIL (module missing).
- [ ] **Step 3: Implement `ModelListView`, `ModelList` and `MeasurePanel`.** `ModelList` subscribes to the queue and computes views with `rowState` on each change and every 5 s, so a transient row moves to Can't check on time.
- [ ] **Step 4: Run** `node scripts/test-model-list.mjs`, `npm test`, `npm run build`. Expected: all pass.
- [ ] **Step 5: Commit**

```bash
git add desktop/src/components/home/ModelList.tsx desktop/src/components/home/MeasurePanel.tsx desktop/scripts/test-model-list.mjs
git commit -m "Add the Home model list with setups and the Measure panel"
```

### Task 10: Home page, navigation, and removing the old pages

**Files:**

- Create: `desktop/src/pages/Home.tsx`
- Modify: `desktop/src/store/appStore.ts` (`Page = "home" | "doctor" | "settings"`, initial `"home"`, a `setPage` that maps any other value to `"home"`)
- Modify: `desktop/src/components/Sidebar.tsx` (three items)
- Modify: `desktop/src/App.tsx` (routes)
- Modify: `desktop/src/pages/Settings.tsx` (links that named removed pages)
- Modify: `desktop/src/pages/Doctor.tsx` (links that named removed pages; a System section with CPU, OS, memory and carve-out, ported from the Dashboard's system panel)
- Delete: `desktop/src/pages/Dashboard.tsx`, `Models.tsx`, `Server.tsx`, `Presets.tsx` and components only they used (check each with `grep -rn` before deleting)
- Modify: existing `scripts/test-*.mjs` that import deleted pages (point them at the moved logic or remove assertions that only covered removed layout)
- Modify: `CLAUDE.md` wherever it names the desktop pages (`grep -n "Dashboard\|Presets\|pages/" CLAUDE.md`: the intro's page list and the `App.tsx` and `pages/` lines of the desktop tree become Home, Doctor and Settings) and `docs/ui-ux-follow-ups.md` (a new IMPLEMENTED entry for the Home screen, with acceptance checks still open)
- Test: `desktop/scripts/test-home-page.mjs`

**Interfaces:**

- Consumes: everything above. `Home` creates one `CheckQueue` with `api.checkLaunch` and priority `"top"`. It always feeds it the `"top"` entry (the top card's config, when the card is a config). It adds the `homeRows(...)` entries only when `features.checks_launches`. And it calls `setRevision(useRecheckRevision(true), serverRunning)` so rows are checked with `replacing_current` while a server runs. It reloads models and presets on `download://*` completion and after a start, a save or a delete.
- Produces: `export function Home(): JSX.Element`, laid out top to bottom: `HardwareLine`, the top card, the model list (scrolling) and `LogPanel` with `panelOpen(...)` and `onPopOut={api.openLogWindow}`.

- [ ] **Step 1: Write the failing test** `test-home-page.mjs`: `setPage("models")` leaves the store on `"home"`; the sidebar markup contains exactly "Home", "Doctor", "Settings"; with `checks_launches` false, the queue receives only the `"top"` entry, so the only `check_launch` call is for the top card's config; the Doctor markup contains "System" and the CPU name.
- [ ] **Step 2: Run** `node scripts/test-home-page.mjs` → FAIL.
- [ ] **Step 3: Implement `Home.tsx`, update the store, sidebar and routes, fix links, delete the old pages and update their tests and the docs.**
- [ ] **Step 4: Run the full checks**

Run in `desktop`: `npm test` and `npm run build`; in `desktop/src-tauri`: `cargo test --locked`; then `grep -rn "\"models\"\|\"server\"\|\"presets\"\|\"dashboard\"" src` to confirm no page references remain.
Expected: all pass; the grep finds no `setPage` call or `Page` value naming a removed page.

- [ ] **Step 5: Run the repository checks** with `/herd-checks`. Expected: pass.
- [ ] **Step 6: Commit**

```bash
git add -A desktop/src desktop/scripts CLAUDE.md docs/ui-ux-follow-ups.md
git commit -m "Replace Dashboard, Models, Server and Presets with Home"
```

## Native acceptance (after Task 10, on the Windows workstation)

Not automated; recorded in `docs/ui-ux-follow-ups.md`:

- Open Herd: the last started model is on top; **Start server** starts it, and the progress steps appear in order.
- Pick another model: it moves to the top, its row's state matches the top card's fresh check, and Start starts it.
- An unmeasured model shows "not measured yet" and **Measure**, never the red banner from the SP8 checkpoint.
- With the sign-in task's server running, Home opens on the Running card and rows read "if you switch".
- The log panel opens when a start begins. **Pop out** opens one log window with the recent history, a second click focuses it, and **Clear** in either window clears both.
- No raw byte counts anywhere; "Chosen automatically" is not rose.

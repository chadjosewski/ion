# Home Screen Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Dashboard, Models, Server and Presets pages with one Home screen: the configuration Start will launch on top, every model below with its fit checked in the background, saved setups under their model.

**Architecture:** Three pure TypeScript modules decide everything testable: `rowState.ts` maps a launch check answer to a row state, `checkQueue.ts` runs `check_launch` one configuration at a time with a per-configuration cache, and `homeModel.ts` builds rows and picks the top card. React components render them. Rust adds core finding limit names and a badge flag on launch choice controls to the launch policy surface (one tag), Herd's own setup checks at the front of `check_launch`, recognition of the sign-in task's server so that a switch can replace it, a `last_used` record in the preset store written by `start_server`, a server log buffer, and a command that copies Herd's engine key to the clipboard.

**Tech Stack:** Tauri 2, Rust (edition 2021), React 19, TypeScript, Tailwind v4, Zustand v5; frontend tests are `scripts/test-*.mjs` (esbuild bundle + `node:assert`), Rust tests are `cargo test --locked`.

**Spec:** `docs/superpowers/specs/2026-11-22-home-screen-design.md`

**Scope:** This repository only. The launch policy provider's own work (file trust per app run with a long first verification running in the background and shown as Checking with progress, the `unmeasured`, `reduced_context` and `checking_files` limit names, finding texts in words and GB, scoring for replacing checks, a slow recheck-token call that never marks admission busy, one reading for user setups) is implemented in its own repository under its own plan. Nothing in this plan depends on private code: without a provider Home works as free Herd, and a provider that sets no limit names shows only Doesn't fit and Fits. The provider takes the limit-name constants and the badge flag from the tag created after Task 1 (Task 1 Step 9), in one pin move. Provider controls, including one a provider marks as the setup badge (the flag comes with Task 1; Tasks 8, 11 and 12 render it), render through the existing `ExtensionControls` in the top card's Options; public code, tests and docs contain no provider's labels or values.

## Global Constraints

- Colors: zinc neutral, sky actions and navigation, cyan healthy or running, orange warnings and transitions, rose errors and destructive actions only (`docs/conventions.md`). "Chosen automatically", and every finding of an admitted or transient decision (marks inside Options fields included), uses neutral or cyan styling, never rose. Rose marks only a refusal that is not transient (`markTone`, Task 6).
- Confirmations: two inline actions backed by Rust `confirm_*` responses; never `window.confirm`. Model references need the additional confirmation they have today.
- IPC only through `src/api/tauri.ts`; payload fields snake_case, invoke arguments camelCase; one Zustand store; page selection through state. Engine keys never cross IPC.
- Home never parses headline or finding text. States come from `outcome`, `transient` and finding `limit` names. Home never prints a limit name.
- Five reserved limit names: `unmeasured`, `reduced_context` and `checking_files`, which providers set, and `provider_failure` and `setup`, which Herd's core sets. Any other limit name a provider sets carries no category: its refusal reads Doesn't fit and its admit Fits. Herd does not enforce that providers leave `provider_failure` and `setup` alone; Home trusts them on this, and SDD-02 says providers must not set them.
- One `check_launch` in flight at a time from Home: a Start or a switch holds the queue and waits until its check in flight has returned (`queue.idle()`, Task 7) before making its own check. A transient refusal counts as Checking for 30 s (`TRANSIENT_GIVE_UP_MS = 30000`), then Can't check. The 30 s count from the first transient answer without a `checking_files` finding that follows the last answer with one; an answer with one keeps the row Checking, with its headline, however long it lasts. A transient entry is checked again every 2 s.
- Switch flow (Start on another configuration while a switch target runs, that is while `switchTarget(server, signIn)` is not null, Task 8): a fresh `check_launch(config, true)`, never a kept row answer. Transient refusal: stop nothing, show Checking with the headline, check again every 2 s until `TRANSIENT_GIVE_UP_MS` from the first transient refusal of that step. Refusal that is not transient: stop nothing, show it. Admit (`admit` or `admit_watched`): stop the server, showing the stop in progress (Herd's own through `stop_server`; the sign-in task's through `stop_sign_in_server`, Task 4, which ends the task by the existing Stop task path and waits for its engine to exit and its port to be free), then call `start_server` (whose launch is never a replacement). After the stop, the Start's own decision is the real one: a transient `refused` status is retried every 2 s until `TRANSIENT_GIVE_UP_MS` from the Start's own first transient refusal (the replacing check and the Start after the stop each have their own window); a refusal that is not transient, a Start still transient at the end of its window, or a start error, is shown with **Start the previous configuration**; `started` shows the values from the Start's own launch record. When a switch gives up on a transient refusal it stops retrying, releases the queue and rechecks the top card; until that answer arrives the card shows Checking with the headline when the refusal carries `checking_files`, else Can't check with **Try again**. Nothing restarts automatically.
- `replacing_current` and the "if you switch" label apply only while a switch target runs: Herd's own server slot has a server (`server.phase !== "stopped"`), or the slot is empty and Herd recognises the sign-in task's server (`api.signInServer()` returns it, Task 4). The sign-in task's server is not in the slot; a replacing check with an empty slot passes the recognised engine process as the server it replaces. Any other server on a row's port leaves that row a Setup problem.
- While a switch target runs, selecting another row puts it in the top card as what a switch would start, and the running server stays shown with **Stop**; Start on that card is the switch flow. When a server starts, Home clears the selection, so the card shows Running. After a switch from the sign-in task's server, the card's owner is Herd's own server, and the task stays stopped until the next sign-in or until the user runs it from Task Scheduler.
- Never stop the sign-in task's server for a launch whose replacing check refused or stayed transient. Stopping it today can leave the launch's reservation with the launch policy provider in place: Herd's half, the launcher's graceful stop, has landed; until the launch policy provider side that releases the launch's reservations in that stop has landed too, the Start after Stop task can be refused (other work). The sign-in switch's native acceptance waits for that work; its unit and frontend tests do not.
- After a server starts or stops, every row is checked again. A preview answer is kept under its own key (`replacingCurrent` is part of `checkKey`) and never enables a plain Start: it enables only the switch's Start, whose click makes its own fresh check. From a Start click until the server has started or the start has failed, the queue starts no new check.
- Memory on Home's own figures is shown in GB with one decimal; finding texts are shown as the provider wrote them; no raw byte counts anywhere on Home.
- Free Herd (`features.checks_launches` false): rows run no checks and show size and format only; the top card is still checked, and Start behaves as today except that a refusal from the top card's check disables it: a setup refusal shows the Setup banner, any other refusal (for example from this computer's launch policy) Doesn't fit with its text. While Herd recognises the sign-in task's server, the top card is checked as a replacement and its Start is the switch flow, as with a provider.
- The sign-in launcher (`--serve-preset`) never writes `last_used`.
- Sidebar: Home, Doctor, Settings. Home is the start page.
- Error texts added by this plan never use `String(e)`: use `e instanceof Error ? e.message : <fixed text>`, as `lib/presetLaunch.ts` does.
- Tests use example labels and ids only (`"Plain"`, `"Bold"`, `example.*` extension ids, `example_limit`).
- `renderToStaticMarkup` writes an apostrophe as `&#x27;`, so a regex over rendered markup matches `(?:'|&#x27;)` where the text has one.
- No hosted CI runs for this repository. `desktop/scripts/check-launch-policy.sh` runs only on Linux or macOS: from Windows, run it on a Linux or macOS machine, or in a WSL2 Ubuntu clone if it runs there, at the same commit, and record the result in the pull request. When no such run is possible, record that it was not run and tell the maintainer before the merge. macOS-only code (Tasks 2 and 3) compiles only on a Mac: run `cargo test --locked` there, or record the run as owed.

## Frontend test files

Every new `desktop/scripts/test-*.mjs` starts with this header, adapted from `test-preset-launch.mjs`, and then uses `load(entry)`, `read(path)`, `createElement` and `renderToStaticMarkup` as needed. Its stub filter covers every `@tauri-apps/` import and the fixture exports `open`, because `OpenChatButton` (reached from `TopCard.tsx` and `Home.tsx`) imports `@tauri-apps/plugin-shell`.

```js
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
const read = (f) => readFileSync(new URL(f, import.meta.url), "utf8");
async function load(entry) {
  const result = await build({
    absWorkingDir: root, entryPoints: [entry], bundle: true, write: false,
    platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
    plugins: [{
      name: "stub-tauri-ipc",
      setup(builder) {
        builder.onResolve({ filter: /^@tauri-apps\// }, ({ path }) => ({ path, namespace: "fixture" }));
        builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
          contents: "export const invoke = (command, args) => globalThis.fixtureInvoke(command, args); export const listen = async () => () => {}; export const open = async () => {};",
        }));
      },
    }],
  });
  const module = { exports: {} };
  const run = vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: entry });
  globalThis.fixtureInvoke ??= async () => null;
  run(module, module.exports, require);
  return module.exports;
}
```

## Review Focus

1. **The model list changes while checks run** (a download finishes, a model is deleted): queued checks for removed rows are dropped and new rows are queued, with no answer shown under the wrong row. Pinned in Task 7 (`setConfigs drops removed and queues added`).
2. **A server is already running when Home opens.** Herd's own server, or the sign-in task's server Herd recognises: the top card shows it as Running and rows are checked with `replacing_current` and read "if you switch". A server Herd does not manage, or the sign-in task's server where Herd cannot recognise it: the top card shows it as Running, rows are checked on the live budget and carry no "if you switch"; a row on the port that server holds is a Setup problem, because a Start there would fail. Selecting another row while a switch target runs makes it the switch candidate in the top card. Pinned in Task 4 (`a_replacing_check_with_an_empty_slot_skips_only_the_sign_in_engines_address`, `a_switch_replaces_herds_own_server_first_then_the_sign_in_engine`), Task 8 (`running server owns the top card`, `a selection while Herd's own server runs is a switch candidate`, `only a switch target makes rows previews`) and Task 12 (`if you switch only with a switch target`, `an unrecognised server's port is a setup problem`).
3. **`last_used` names a model file that no longer exists:** the top card falls back to the default preset, then the first model, never an empty card or a crash. Pinned in Task 8 (`missing last-used model falls back`).
4. **The engine cannot be prepared at all** (missing llama-server): every check returns the same setup refusal; Home shows one Setup banner, not one error per row. Pinned in Task 3 (`setup_checks_report_the_first_problem_a_start_would_meet`), Task 6 (`setup refusals and check errors are a setup problem`) and Task 12 (`one setup banner`).
5. **Start clicked while the top card shows a kept, rechecking answer:** Start stays disabled until a fresh answer for the current trigger revision arrives. Pinned in Task 6 (`kept answer never enables Start`).
6. **A switch whose check admits but whose Start after the stop is refused for good, stays transient past its window, or fails:** nothing restarts by itself, and **Start the previous configuration** is offered. Pinned in Task 11 (`switch flow` cases in `test-preset-launch.mjs`).
7. **A long first file verification:** the row stays Checking with the provider's progress past 30 s, and the 30 s give-up starts again from the first transient answer without `checking_files`. Pinned in Task 6 (`checking files stays checking`) and Task 7 (`checking files resets the give-up clock`).
8. **Switching from the sign-in task's server.** Only a process that listens on the bound preset's address, runs the engine program Settings resolve to, has a readable creation time and was started by the task's launcher (its parent runs the program the task binding names, is not the desktop app, and is older than the engine), while Task Scheduler reports Herd's own task running with exactly one running instance whose process is that parent, counts; anything else on the port stays a Setup problem, a llama-server started by hand from the same program included, and so does Herd's own launcher program started by hand or by any other scheduled task, which is not that instance. The parent is pinned before the scheduler is asked and must still run after the answer. The scheduler is asked at most once per listening process, and at most once per 30 s back-off while it does not answer; concurrent reads wait for one answer. A read that fails makes the check a plain check, so the port stays a Setup problem. The sign-in server is stopped only after an admitting replacing check, always through Stop task (even when the engine is no longer recognised at that moment), and the switch waits for the engine it pinned to exit and for the bound preset's port to be free; a process id reused by another program is never taken for it. Rows check again when the sign-in server starts, stops or restarts. Pinned in Task 4 (`only_the_engine_program_started_by_the_running_tasks_launcher_is_the_sign_in_engine`, `the_task_engine_is_the_single_running_instance_of_herds_own_task`, `a_task_reading_lists_its_instances_and_defaults_to_none`, `a_kept_answer_is_reused_and_an_unread_one_only_until_its_back_off`, `the_stop_waits_for_the_engine_and_its_port_within_its_deadline`, `a_replacing_check_with_an_empty_slot_skips_only_the_sign_in_engines_address`), Task 11 (`sign-in switch` cases in `test-preset-launch.mjs`) and Task 13 (`a sign-in server change checks again`). Native acceptance of this switch waits for other work: Herd's half, the launcher's graceful stop, has landed; until the launch policy provider side that releases the launch's reservations in that stop has landed too, the Start after Stop task can be refused because the stopped launch still holds its reservation.

---

### Task 1: Core limit names and the setup badge flag on the launch policy surface

**Files:**

- Modify: `desktop/src-tauri/src/launch_policy/decision.rs` (constants; constructors `provider_failed`, `provider_unreadable`, `provider_cancelled`, `watched_without_watch`, `registration_problem`, `missing_extension`, `untrusted_policy`; tests module)
- Modify: `desktop/src-tauri/src/launch_policy/slots.rs` (`ControlDescriptor.badge`, `as_badge`, `MAX_BADGE_LABEL`, `validate`; a new tests module)
- Modify: `desktop/src-tauri/src/launch_policy/mod.rs` (re-export the constants beside the `decision` items, and `MAX_BADGE_LABEL` beside the other `slots` items)
- Modify: `docs/sdd/SDD-02-herd-release-hardening.md` (FR-34 text)
- Modify: `desktop/src/components/DecisionPanel.tsx` (no limit names in the text) and `desktop/scripts/test-launch-policy.mjs` (the DecisionPanel assertion that pinned the raw limit name), so the app never prints the new core names, even before Home

This task carries every addition Home makes to the launch policy surface, so the provider moves its pin once. It changes nothing else under `desktop/src-tauri`, and no lockfile: the tag created in Step 9 must differ from the previous launch policy tag only in `launch_policy/decision.rs`, `launch_policy/slots.rs` and `launch_policy/mod.rs`. So Task 1 must be the first change under `desktop/src-tauri`, or to a lockfile, after the previous launch policy tag: merge no other such pull request before it. (Today `git diff --stat launch-policy-v1.4.1 main -- desktop/src-tauri desktop/package.json desktop/package-lock.json` is empty.) Name the branch after the change only, for example `git switch -c claude/launch-limit-names main`: the merge commit's message repeats the branch name.

**Interfaces:**

- Produces (Rust, public to providers): `pub const LIMIT_UNMEASURED: &str = "unmeasured"`, `pub const LIMIT_REDUCED_CONTEXT: &str = "reduced_context"`, `pub const LIMIT_CHECKING_FILES: &str = "checking_files"`, `pub const LIMIT_PROVIDER_FAILURE: &str = "provider_failure"`, `pub const LIMIT_SETUP: &str = "setup"`, re-exported from `crate::launch_policy`.
- Produces (JSON): refusals from `provider_failed`, `provider_unreadable`, `provider_cancelled`, `watched_without_watch` carry a finding with `"limit":"provider_failure"`; refusals from `registration_problem`, `missing_extension`, `untrusted_policy` carry `"limit":"setup"`. `watched_without_watch` gains a finding (field `engine`) so it has somewhere to carry the limit. Transient constructors (`provider_timed_out`, `provider_not_called`, `provider_busy`, `option_list_unavailable`) are unchanged.
- Produces (Rust, public to providers), the setup badge flag:
  - `pub const MAX_BADGE_LABEL: usize = 24;`, re-exported from `crate::launch_policy`.
  - `ControlDescriptor` gains `#[serde(skip_serializing_if = "std::ops::Not::not")] pub badge: bool`, false in `ControlDescriptor::new`, plus the builder `pub fn as_badge(mut self) -> Self`.
  - Doc comment on `badge`: "Whether the desktop shows the chosen option's label, or its default's when unset, as a badge on saved setups and on the configuration Start will launch. Only a `ControlKind::Choice` may set it, and each option label is then 1 to `MAX_BADGE_LABEL` printable ASCII characters with no space at either end. Herd reads it only on Launch-scope controls and shows at most one badge: the first such control in registration and catalog order. Available at every surface version, because the default changes nothing."
  - The flag is additive for every provider that builds controls. The owner's condition that no existing struct literal must name the field holds: `ControlDescriptor` is `#[non_exhaustive]` (`slots.rs:448-450`), which already forbids struct literals and exhaustive patterns outside Herd, so a public field breaks no provider build; inside Herd the one literal is in `ControlDescriptor::new` (`slots.rs:471`), which sets `badge: false`. A provider builds a descriptor with `new` and opts in with `as_badge()`. The descriptor is serialize-only, so there is no Rust deserializer for a serde default to serve; on the reading side the desktop's `badge?: boolean` (Task 8) reads a missing flag as false, and `skip_serializing_if` keeps every other descriptor's JSON byte-identical. A read-only search of the launch policy provider's sources on 2026-11-25 found no use of `ControlDescriptor`, `ControlCatalog` or `ChoiceOption`, so no provider struct literal or call breaks, and no provider emits a badge label yet.
- Produces (JSON): a badge descriptor ends with `,"badge":true`. Every other descriptor serializes exactly as before.
- `SURFACE_VERSION` stays 3. Both additions are additive and their defaults change nothing a provider at an earlier version sees, as with `ReplacedServer.windows_creation_time`, which `launch-policy-v1.2` added as a field defaulted through `ReplacedServer::new` on a `#[non_exhaustive]` type without a version change. The existing `assert_eq!(SURFACE_VERSION, 3)` in `mod.rs` and the descriptor golden in `control_groups_keep_valid_descriptors_and_report_failures` (`commands/policy.rs`) pass unchanged.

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

#[test]
fn the_limit_names_are_fixed() {
    assert_eq!(
        [LIMIT_UNMEASURED, LIMIT_REDUCED_CONTEXT, LIMIT_CHECKING_FILES, LIMIT_PROVIDER_FAILURE, LIMIT_SETUP],
        ["unmeasured", "reduced_context", "checking_files", "provider_failure", "setup"],
    );
}
```

  At the end of `slots.rs`, a new tests module (the file has none yet). Every check stays in `slots.rs`, so the tag's diff names no other Rust file; `controls_for` in `commands/policy.rs` already leaves out a descriptor whose `validate` fails and reports its text as the group's problem, which the existing golden test there pins.

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn choice(labels: &[&str]) -> ControlKind {
        ControlKind::Choice { options: labels.iter().enumerate().map(|(i, l)| ChoiceOption::new(format!("v{i}"), *l)).collect() }
    }

    #[test]
    fn a_badge_is_a_choice_with_short_ascii_labels() {
        let badge = |kind| ControlDescriptor::new("flavor", "Flavor", kind).as_badge().validate();
        assert_eq!(MAX_BADGE_LABEL, 24, "SDD-02 FR-34 states 24");
        assert!(badge(choice(&["Plain", "Bold", &"x".repeat(MAX_BADGE_LABEL)])).is_ok());
        for bad in ["", " Plain", "Plain ", "Caf\u{e9}", "a\tb", &"x".repeat(MAX_BADGE_LABEL + 1)] {
            assert!(badge(choice(&["Plain", bad])).is_err(), "{bad:?}");
        }
        let not_a_choice = badge(ControlKind::Integer { min: 0, max: 3 }).unwrap_err();
        assert!(not_a_choice.contains("badge"), "the group's problem names the badge: {not_a_choice}");
        assert!(badge(ControlKind::Toggle).is_err());
        assert!(badge(ControlKind::Text { max_len: 8 }).is_err());
        // Without the flag the same labels are an ordinary choice.
        assert!(ControlDescriptor::new("flavor", "Flavor", choice(&["Caf\u{e9}", &"x".repeat(40)])).validate().is_ok());
    }

    #[test]
    fn only_a_badge_control_serializes_its_flag() {
        let plain = ControlDescriptor::new("flavor", "Flavor", choice(&["Plain"]));
        assert!(!plain.badge, "new leaves the flag off");
        assert_eq!(serde_json::to_string(&plain).unwrap(),
            r#"{"key":"flavor","label":"Flavor","help":"","kind":{"type":"choice","options":[{"value":"v0","label":"Plain"}]},"default":null,"restart":"needs_restart","provenance":null}"#);
        assert_eq!(serde_json::to_string(&plain.as_badge()).unwrap(),
            r#"{"key":"flavor","label":"Flavor","help":"","kind":{"type":"choice","options":[{"value":"v0","label":"Plain"}]},"default":null,"restart":"needs_restart","provenance":null,"badge":true}"#);
    }
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test --locked core_failures_carry_limit_names`, `cargo test --locked the_limit_names_are_fixed` and `cargo test --locked launch_policy::slots` in `desktop/src-tauri`
Expected: FAIL to compile: no `LIMIT_*` constant exists yet, so `LIMIT_UNMEASURED`, `LIMIT_REDUCED_CONTEXT`, `LIMIT_CHECKING_FILES`, `LIMIT_PROVIDER_FAILURE` and `LIMIT_SETUP` are all not found, and there is no method `as_badge`, no field `badge` and no `MAX_BADGE_LABEL`.

- [ ] **Step 3: Add the five constants and `.with_limit(...)` on the named constructors' findings, and the badge flag.**
  - Doc comment on the constants: optional names a provider may set on a finding so the desktop can tell states apart; `unmeasured` on a refusal means no measured profile covers this model and shape; `reduced_context` on an admit means the advisor chose a smaller context than it would with more free memory; `checking_files` on a transient refusal means a model file is still being verified, and the desktop keeps the launch Checking, showing the headline, for as long as each re-check returns it; `provider_failure` and `setup` are set only by Herd's core.
  - In `slots.rs`, add the `badge` field (last, so it serializes last), `badge: false` in `new`, `as_badge` and `MAX_BADGE_LABEL`, and re-export the constant from `launch_policy`. In `validate`, before the `match &self.kind`: if `self.badge`, a kind other than Choice gives `Err("only a choice can be a badge".into())`; an option label failing `(1..=MAX_BADGE_LABEL).contains(&label.len()) && label.bytes().all(|b| (b' '..=b'~').contains(&b)) && !label.starts_with(' ') && !label.ends_with(' ')` gives `Err(format!("a badge's option labels must be 1 to {MAX_BADGE_LABEL} printable ASCII characters, with no space at either end"))`.

- [ ] **Step 4: Stop printing limit names.** `DecisionPanel` stops appending `` ` · ${f.limit}` `` to a finding: limit names are machine names, reserved or a provider's own, so none is printed. In `test-launch-policy.mjs`, remove `/example_limit/` from the list of patterns the DecisionPanel markup must match and add `assert.doesNotMatch(html, /example_limit/, "limit names are not printed");`.

- [ ] **Step 5: Run the whole suite**

Run: `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings` in `desktop/src-tauri`
Expected: PASS. No golden JSON pins these core refusals (the one golden decision in `decision.rs` is a provider example), the text-only assertions in `launcher.rs` and `machine_policy.rs` tests are unaffected, and the descriptor golden in `commands/policy.rs` is unchanged because a descriptor without the flag serializes as before.

- [ ] **Step 6: Document the names and the flag in SDD-02 FR-34.**
  - After the sentence that defines a refusal's findings, add: "Five finding limit names are reserved and optional: `unmeasured`, `reduced_context` and `checking_files`, which providers may set (`checking_files` on a transient refusal while a model file is still being verified, which the desktop keeps showing as checking without its give-up), and `provider_failure` and `setup`, which Herd's core sets and providers must not; a provider may also set names of its own, which carry no category; the desktop reads states from them, never from text, and prints no limit name."
  - After the sentence that introduces `ControlCatalog`, add: "A Launch-scope `Choice` control may set `badge` (`ControlDescriptor::as_badge`); the desktop then shows the chosen option's label, or its default's when unset, as a badge on saved setups and on the configuration Start will launch. Labels are 1 to 24 printable ASCII characters. At most one badge shows, from the first such control. Free Herd shows none, and `badge` is available at every surface version."
  - Add to FR-34's acceptance: "core provider failures carry `provider_failure`, registration and machine-policy refusals carry `setup`, and the five names are pinned (test)" and "a badge control's descriptor JSON ends with `badge`, others serialize as before, and a badge that is not a choice, or has a label outside the bound, fails validation (test)".

- [ ] **Step 7: Run the launch policy checks.** In `desktop`, `npm run build` and `npm test`. Run `desktop/scripts/check-launch-policy.sh` (several minutes) on Linux or macOS as the Global Constraints say. Expected: all pass. Task 1 is tagged, so if no Linux or macOS run is possible, stop here and report to the maintainer instead of going on to Step 9.

- [ ] **Step 8: Commit**

```bash
git add desktop/src-tauri/src/launch_policy/decision.rs desktop/src-tauri/src/launch_policy/slots.rs desktop/src-tauri/src/launch_policy/mod.rs docs/sdd/SDD-02-herd-release-hardening.md desktop/src/components/DecisionPanel.tsx desktop/scripts/test-launch-policy.mjs
git commit -m "Add reserved finding limit names and a setup badge flag to the launch policy surface"
```

- [ ] **Step 9: Merge Task 1 alone and tag it.** Task 1 is its own pull request, with no commit from a later task. Later tasks branch from `main` after this merge.

Write the pull request text to a file outside the repository and have the maintainer run their boundary text check on it and on the branch's commit messages (`git log --format=%B main..HEAD`). Push only when it passes:

```bash
PRTEXT="$(mktemp)"
printf '%s\n' "Add reserved finding limit names and a setup badge flag to the launch policy surface" "" \
  "Adds the five reserved finding limit names to the launch policy surface and marks Herd's core refusals with provider_failure and setup." \
  "Adds an optional badge flag to launch choice controls (ControlDescriptor::as_badge, MAX_BADGE_LABEL); descriptors without it serialize as before." \
  "SURFACE_VERSION stays 3. Task 1 of the Home screen plan." > "$PRTEXT"
echo "$PRTEXT"
git log --format=%B main..HEAD
```

Stop here until the maintainer's boundary text check passes on the file printed above and on these commit messages. Then:

```bash
git push -u origin HEAD
gh pr create --base main --title "$(head -n 1 "$PRTEXT")" --body "$(tail -n +3 "$PRTEXT")"
```

Record the pull request number that `gh pr create` prints as `PR`. After the Step 7 run and the local checks pass and the maintainer merges the pull request, create an annotated tag on its merge commit. Write the note to a file outside the repository:

```bash
MERGE=$(gh pr view "$PR" --json mergeCommit --jq .mergeCommit.oid)
NOTE="$(mktemp)"
printf '%s\n' "launch-policy-v1.5: reserved finding limit names and a setup badge flag" "" \
  "Adds LIMIT_UNMEASURED, LIMIT_REDUCED_CONTEXT, LIMIT_CHECKING_FILES, LIMIT_PROVIDER_FAILURE and LIMIT_SETUP to herd_lib::launch_policy." \
  "Herd's core refusals for provider failures carry provider_failure; registration and machine-policy refusals carry setup." \
  "Launch-scope choice controls may set an optional badge flag (ControlDescriptor::as_badge, MAX_BADGE_LABEL); a descriptor without it serializes as before." \
  "SURFACE_VERSION stays 3." > "$NOTE"
echo "$NOTE"
git fetch origin main
PREV="$(git describe --tags --abbrev=0 --match 'launch-policy-v*' "$MERGE^")"
git log --format=%B "$PREV..$MERGE"
git diff --stat "$PREV" "$MERGE" -- desktop/src-tauri desktop/package.json desktop/package-lock.json
git diff --stat "$MERGE^" "$MERGE"
```

Expected: the diff from `$PREV` lists only `desktop/src-tauri/src/launch_policy/decision.rs`, `desktop/src-tauri/src/launch_policy/slots.rs` and `desktop/src-tauri/src/launch_policy/mod.rs`; if it lists any other file, do not tag, and report to the maintainer. The last command shows Task 1's own files. The maintainer runs their boundary text check on the note file and on the messages of every commit from `$PREV` to `$MERGE`, the merge commit included (the `git log` output above); create and push the tag only when it passes. The provider's pin move checks the same range. Then create the tag, check it, and push it (the repository's settings ask before a push):

```bash
git tag -a launch-policy-v1.5 "$MERGE" -F "$NOTE"
git tag -l --format='%(contents)' launch-policy-v1.5
```

Expected: the tag note prints as written.

```bash
git push origin launch-policy-v1.5
git ls-remote origin 'refs/tags/launch-policy-v1.5^{}'
```

Expected: `git ls-remote` prints `$MERGE`. The launch policy provider moves its pin to this tag under its own plan, once, for both the limit names and the badge flag.

### Task 2: Setup problems as launch refusals

**Files:**

- Modify: `desktop/src-tauri/src/launch_policy/decision.rs` (setup constructors and tests)
- Modify: `desktop/src-tauri/src/error.rs` (`HerdError::detail`)
- Modify: `desktop/src-tauri/src/net.rs` (`bind_problem`, `remote_key_problem`, tests)
- Modify: `desktop/src-tauri/src/commands/server.rs` (`BindProbe`, `bind_probe`; `bind_in_use` uses it)
- Modify: `desktop/src-tauri/src/engine/mlx.rs` (`venv_python`, used by `resolve_launch`)

This task and the next come after the Task 1 tag; neither changes the launch policy surface.

**Interfaces:**

- Produces (Rust, crate-internal): these constructors, each a non-transient refusal that never blocks a save, has no `source`, and has one finding carrying `LIMIT_SETUP`. The finding text passes through `setup_text` (`shown_inline`, cut to 500 characters with `…`); a finding value through `shown_text`.
  - `pub(crate) fn setup_engine_unavailable(field: &str, text: &str) -> Decision`, field `settings/llama_server_path` when a Settings path is set, else `engine`; headline "Herd cannot find an engine program it can run, so it starts no server."
  - `pub(crate) fn setup_bind_unavailable(host: &str, text: &str) -> Decision`, field `host`, value the host; headline "Herd cannot serve on this address, so it does not start this launch."
  - `pub(crate) fn setup_key_unverified(field: &str, text: &str) -> Decision`, field `extra_args` for the launch's own key option, `engine` for Herd's key file; headline "Herd cannot verify the engine API key for this launch, so it does not start it."
  - `pub(crate) fn setup_port_taken(endpoint: &str, text: &str) -> Decision`, field `port`, value `host:port`; headline "Something else already uses this port, so Herd cannot start a server on it."
- `pub(crate) fn HerdError::detail(&self) -> String`: the message without the variant prefix that `Display` adds.
- `pub(crate) fn net::bind_problem(host: &str) -> Option<String>`.
- `pub(crate) fn net::remote_key_problem(config: &ServerConfig, settings_extra: Option<&str>) -> HerdResult<Option<String>>`: `Ok(None)` on loopback, on macOS (the bind rule covers it), and on Windows and Linux when the arguments carry no key option; `Ok(Some(text))` when `require_key` fails; `Err` for bad quoting, which stays a check error.
- `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub(crate) enum BindProbe { Free, InUse, NotHere, Unknown }` and `pub(crate) async fn bind_probe(host: &str, port: u16) -> BindProbe`. `bind_in_use` is `bind_probe(..) == InUse`, so `port_in_use` and `ensure_port_free` are unchanged.
- `#[cfg(target_os = "macos")] pub(crate) fn mlx::venv_python() -> HerdResult<PathBuf>`.

- [ ] **Step 1: Write the failing tests.**

In `decision.rs` tests:

```rust
#[test]
fn setup_refusals_carry_the_setup_limit_and_pass_validation() {
    let long = format!("{}\nend", "x".repeat(900));
    for d in [
        setup_engine_unavailable("settings/llama_server_path", "llama-server not found at D:\\e\\llama-server.exe (set in Settings)."),
        setup_engine_unavailable("engine", &long),
        setup_bind_unavailable("192.0.2.1", "192.0.2.1:8080 is not an address of this computer."),
        setup_key_unverified("extra_args", "Non-loopback serving requires a verifiable engine API key."),
        setup_key_unverified("engine", "Engine key: existing file must have the current user as owner"),
        setup_port_taken("127.0.0.1:8080", "127.0.0.1:8080 is already in use, probably by another app."),
    ] {
        assert!(d.is_refusal() && !d.transient && !d.blocks_save, "{}", d.headline);
        assert_eq!(d.source, None, "Herd's core, not a provider");
        assert_eq!(d.findings.len(), 1, "{}", d.headline);
        assert_eq!(d.findings[0].limit.as_deref(), Some(LIMIT_SETUP), "{}", d.headline);
        assert!(d.validate().is_ok(), "{}: {:?}", d.headline, d.validate());
    }
    let cut = setup_engine_unavailable("engine", &long);
    assert!(cut.findings[0].text.chars().count() <= 500 && cut.findings[0].text.ends_with('…'));
    assert!(!cut.findings[0].text.contains('\n'), "one line");
    let port = setup_port_taken("127.0.0.1:8080", "t");
    assert_eq!((port.findings[0].field.as_str(), port.findings[0].value.as_deref()), ("port", Some("127.0.0.1:8080")));
    assert_eq!(setup_bind_unavailable("192.0.2.1", "t").findings[0].field, "host");
}
```

In `net.rs` tests:

```rust
#[test]
fn only_mlx_has_an_address_it_never_serves_on() {
    assert_eq!(bind_problem("127.0.0.1"), None);
    assert_eq!(bind_problem("0.0.0.0").is_some(), cfg!(target_os = "macos"));
}

#[test]
fn a_remote_key_the_check_cannot_verify_is_a_problem_and_bad_quoting_an_error() {
    let dir = TempDir::new("setup-key");
    let key = dir.path().join("remote.key");
    let mut remote = config("192.0.2.15");
    remote.extra_args = Some(format!("--api-key-file \"{}\"", key.display()));
    #[cfg(not(target_os = "macos"))]
    {
        let problem = remote_key_problem(&remote, None).unwrap().expect("an unreadable key file is a problem");
        assert!(problem.contains("verifiable engine API key"), "{problem}");
        assert!(!problem.contains(key.to_str().unwrap()), "the text names no path");
        std::fs::write(&key, "synthetic-only\n").unwrap();
        assert_eq!(remote_key_problem(&remote, None).unwrap(), None);
        remote.extra_args = Some("--api-key \"unclosed".into());
        assert!(remote_key_problem(&remote, None).is_err(), "a split error is no setup problem");
    }
    #[cfg(target_os = "macos")]
    assert_eq!(remote_key_problem(&remote, None).unwrap(), None, "bind_problem covers macOS");
    let mut local = config("127.0.0.1");
    local.extra_args = Some(format!("--api-key-file \"{}\"", dir.path().join("none").display()));
    assert_eq!(remote_key_problem(&local, None).unwrap(), None, "loopback needs no key check");
    #[cfg(any(windows, target_os = "linux"))]
    assert_eq!(remote_key_problem(&config("192.0.2.15"), None).unwrap(), None, "Herd adds its own key");
}
```

In `server.rs` tests:

```rust
#[tokio::test]
async fn the_bind_probe_tells_a_taken_port_from_an_address_not_on_this_computer() {
    // A child another test forked meanwhile would keep `listener` bound after the drop.
    let _no_forks = FORKS.write().await;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_eq!(bind_probe("127.0.0.1", port).await, BindProbe::InUse);
    drop(listener);
    assert_eq!(bind_probe("127.0.0.1", port).await, BindProbe::Free);
    // 192.0.2.0/24 is TEST-NET-1 (RFC 5737): no computer has it.
    assert_eq!(bind_probe("192.0.2.1", port).await, BindProbe::NotHere);
}
```

- [ ] **Step 2: Run to verify they fail.** `cargo test --locked setup_refusals_carry` and `cargo test --locked bind_probe` in `desktop/src-tauri`. Expected: compile errors, `setup_engine_unavailable` and `bind_probe` not found.

- [ ] **Step 3: Implement.**

In `decision.rs`:

```rust
/// Herd's refusal of a launch for a problem with this computer's setup, or
/// with this launch's own address, port or key option: one finding on `field`, carrying `LIMIT_SETUP`.
/// Not transient, and it never blocks a save.
fn setup_refusal(headline: &str, field: &str, value: Option<&str>, text: &str) -> Decision {
    let mut finding = Finding::new(field, setup_text(text)).with_limit(LIMIT_SETUP);
    if let Some(value) = value {
        finding = finding.with_value(shown_text(value));
    }
    Decision::refuse(headline).with_finding(finding)
}

/// `text` on one line (`shown_inline`), cut to a finding's 500 characters with `…`.
fn setup_text(text: &str) -> String {
    let shown = shown_inline(text);
    if shown.chars().count() <= 500 {
        return shown;
    }
    let (cut, _) = shown.char_indices().nth(499).expect("more than 500 characters");
    format!("{}…", &shown[..cut])
}

/// The engine program cannot be found or trusted. `field` is `settings/llama_server_path` for a Settings path, else `engine`.
pub(crate) fn setup_engine_unavailable(field: &str, text: &str) -> Decision {
    setup_refusal("Herd cannot find an engine program it can run, so it starts no server.", field, None, text)
}
/// Herd never serves on `host`, or `host` is not an address of this computer.
pub(crate) fn setup_bind_unavailable(host: &str, text: &str) -> Decision {
    setup_refusal("Herd cannot serve on this address, so it does not start this launch.", "host", Some(host), text)
}
/// Herd's key check fails: on `extra_args` for the launch's own key option, on `engine` for Herd's key file.
pub(crate) fn setup_key_unverified(field: &str, text: &str) -> Decision {
    setup_refusal("Herd cannot verify the engine API key for this launch, so it does not start it.", field, None, text)
}
/// Something already owns `endpoint` (`host:port`).
pub(crate) fn setup_port_taken(endpoint: &str, text: &str) -> Decision {
    setup_refusal("Something else already uses this port, so Herd cannot start a server on it.", "port", Some(endpoint), text)
}
```

- `HerdError::detail` matches `System(m) | Server(m) => m.clone()`, and anything else gives `self.to_string()`.
- `bind_problem` is `admission(host, true, cfg!(target_os = "macos")).err().map(|e| e.detail())`.
- `remote_key_problem` mirrors `validate_launch`'s non-macOS block, with `settings_extra` standing in for the Settings read, and returns `Ok(require_key(&args, None).err().map(|e| e.detail()))`. `validate_launch` is unchanged.
- `bind_probe`: a lookup error is `NotHere`, and a lookup timeout is `Unknown`. For each address, a successful bind returns `Free`. Otherwise the last error counts: `AddrInUse` is `InUse`, `AddrNotAvailable` is `NotHere`, and anything else is `Unknown`.
- `venv_python` is the venv lookup in `resolve_launch` moved into a function; `resolve_launch` calls it.

- [ ] **Step 4: Run the whole suite.** In `desktop/src-tauri`, `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings`; in `desktop`, `npm run build` and `npm test`. `bind_in_use` is on the launcher's start path, so also run `desktop/scripts/check-launch-policy.sh` on Linux or macOS, and `cargo test --locked` on a Mac for `venv_python`, as the Global Constraints say. Expected: PASS, with the existing port tests in `server.rs` unchanged.

- [ ] **Step 5: Commit**

```bash
git add desktop/src-tauri/src/launch_policy/decision.rs desktop/src-tauri/src/error.rs desktop/src-tauri/src/net.rs desktop/src-tauri/src/commands/server.rs desktop/src-tauri/src/engine/mlx.rs
git commit -m "Describe engine, address, key and port problems as setup refusals"
```

### Task 3: `check_launch` runs Herd's setup checks first

**Files:**

- Create: `desktop/src-tauri/src/commands/server/setup.rs`
- Modify: `desktop/src-tauri/src/commands/server.rs` (`pub(crate) mod setup;`, `check_launch_in` takes `&Setup`, `check_launch` passes `&state.setup`, tests)
- Modify: `desktop/src-tauri/src/state.rs` (`AppState.setup`)
- Modify: `docs/sdd/SDD-02-herd-release-hardening.md` (FR-34)

**Interfaces:**

- `pub(crate) enum Problem { Key { field: &'static str, text: String }, Engine { field: &'static str, text: String } }`
- `#[derive(Clone, Copy)] pub(crate) struct SetupReads { pub(crate) remote_key: fn(&ServerConfig) -> HerdResult<Option<Problem>>, pub(crate) engine: fn(&ServerConfig) -> HerdResult<Option<Problem>> }`, with `SetupReads::system()` and `#[cfg(test)] SetupReads::fine()` (both reads answer `Ok(None)`).
- `pub(crate) const FREE_PORT_REUSE: Duration = Duration::from_secs(5);`
- `pub(crate) struct Setup`, with `Setup::new(reads)` and `pub(crate) async fn refusal(&self, config: &ServerConfig, slot: &Mutex<ServerSlot>) -> HerdResult<Option<Decision>>`. The order is the order a start meets the checks:
  1. `net::bind_problem`, which returns `setup_bind_unavailable`.
  2. `reads.remote_key` on a blocking thread under `BIND_GUARD_TIMEOUT`.
  3. The port: skipped when `slot.current` holds a server, in any phase, on the same port number (a switch stops it first; a plain Start is refused by `start_blocker` while it runs). Otherwise `bind_probe`: `NotHere` returns `setup_bind_unavailable` with "{endpoint} is not an address of this computer, or Herd cannot look it up. Use 127.0.0.1, 0.0.0.0 or an address this computer has.", and `InUse` returns `setup_port_taken` with `port_in_use_message`. Then a connect under `PORT_PROBE_TIMEOUT`, unless a free answer for (host, port) is younger than `FREE_PORT_REUSE`. An accepted connection returns `setup_port_taken`; only a free answer is remembered. The slot is read just before the probe. A server Herd's app did not start, the sign-in task's included, is not in the slot, so its port is a setup problem: a Start there would fail. Task 4 adds the one exception, for a replacing check only: the sign-in task's server Herd recognises, which a switch stops first. `port_in_use_message` already names Herd's sign-in task and how to stop it, so the text needs no change.
  - Free-port memory: `fn remember_free(&self, host: &str, port: u16)` and `fn free(&self, host: &str, port: u16) -> bool`, using `Instant::now()`; their `#[cfg(test)]` forms `fn remember_free_at(&self, host: &str, port: u16, at: Instant)` and `fn free_at(&self, host: &str, port: u16, now: Instant) -> bool`; and `#[cfg(test)] fn forget_free(&self)`. Entries expire after `FREE_PORT_REUSE`; nothing else clears them.
  4. `reads.engine` on a blocking thread.
  - A read error stays an `Err`. A timeout is `HerdError::Server("Herd could not finish checking the engine, the key and the address in time. Check their paths and try again.")`.
- `SetupReads::system()`:
  - `remote_key`: `Ok(None)` on loopback, reading no Settings, as a start does. Otherwise `net::remote_key_problem(config, settings.extra_args.as_deref())`, mapped to `Problem::Key { field: "extra_args" }`.
  - `engine`, on Windows and Linux: `resolve_llama_server(settings.llama_server_path.as_deref())` fails as `Problem::Engine`, with field `settings/llama_server_path` when the path is set, else `engine`. Then, when `!net::has_key_argument` over the Settings and launch Extra arguments, `engine_key::inspect_key()` (which creates nothing) fails as `Problem::Key { field: "engine" }`.
  - `engine`, on macOS: `mlx::venv_python()` fails as `Problem::Engine { field: "engine" }`.
- `check_launch_in(ext, slot, setup: &Setup, config, replacing_current)`: when `setup.refusal` returns a refusal, it returns `Checked::only(refusal).into()`. Otherwise it continues as today. `check_config`, `save_gate`, the launcher, `start_server` and `admit_by` are unchanged, so saves never run these checks and Start keeps its own errors.
- `AppState.setup: Setup` is `Setup::new(SetupReads::system())`.
- No IPC or TypeScript change: the `LaunchCheck` shape is the same, and `Finding.limit` already exists.

- [ ] **Step 1: Write the failing tests** in the `server.rs` tests module:

```rust
fn fine_setup() -> setup::Setup { setup::Setup::new(setup::SetupReads::fine()) }
fn config_on(host: &str, port: u16) -> ServerConfig {
    serde_json::from_value(serde_json::json!({"model_path": "/herd-test/x.gguf", "host": host, "port": port})).unwrap()
}
fn setup_limit(check: &LaunchCheck) -> Option<&str> {
    check.decision.findings.first().and_then(|f| f.limit.as_deref())
}
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[tokio::test]
async fn free_herd_checks_the_setup_and_admits_a_clean_one() {
    let _no_forks = FORKS.write().await;
    let ext = crate::launch_policy::Extensions::none().without_machine_policy();
    let slot = Mutex::new(ServerSlot::default());
    let port = free_port();
    let clean = check_launch_in(&ext, &slot, &fine_setup(), config_on("127.0.0.1", port), false).await.unwrap();
    assert_eq!(clean.decision, Decision::admit());
    let missing = setup::Setup::new(setup::SetupReads {
        engine: |_| Ok(Some(setup::Problem::Engine { field: "engine", text: "llama-server not found.".into() })),
        ..setup::SetupReads::fine()
    });
    let check = check_launch_in(&ext, &slot, &missing, config_on("127.0.0.1", port), false).await.unwrap();
    assert!(check.decision.is_refusal() && !check.decision.transient && !check.decision.blocks_save);
    assert_eq!(setup_limit(&check), Some(crate::launch_policy::LIMIT_SETUP));
    assert_eq!(check.decision.findings[0].text, "llama-server not found.");
    assert!(check.applied.is_empty() && check.launch.is_none());
}

struct Counts(Arc<std::sync::atomic::AtomicUsize>);
impl crate::launch_policy::Provider for Counts { fn extension_id(&self) -> &str { "example.counts" } fn surface_version(&self) -> u32 { 3 } }
impl crate::launch_policy::Admission for Counts {
    fn decide(&self, _: &crate::launch_policy::LaunchView) -> Decision {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Decision::admit()
    }
}

#[tokio::test]
async fn a_setup_problem_refuses_before_any_provider_is_asked() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ext = crate::launch_policy::Extensions::none().without_machine_policy().with_admission(Arc::new(Counts(calls.clone())));
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let check = check_launch_in(&ext, &Mutex::new(ServerSlot::default()), &fine_setup(), config_on("127.0.0.1", port), false).await.unwrap();
    assert_eq!(check.decision.findings[0].field, "port");
    assert_eq!(check.decision.findings[0].value.as_deref(), Some(format!("127.0.0.1:{port}").as_str()));
    assert_eq!(setup_limit(&check), Some(crate::launch_policy::LIMIT_SETUP));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0, "no provider is asked about a launch that cannot start");
}

#[tokio::test]
async fn the_port_of_herds_own_server_is_never_a_setup_problem() {
    let ext = crate::launch_policy::Extensions::none().without_machine_policy();
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let (slot, _kill, _exited) = running_slot();
    slot.lock().await.current.as_mut().unwrap().config.port = port;
    for replacing in [true, false] {
        let check = check_launch_in(&ext, &slot, &fine_setup(), config_on("127.0.0.1", port), replacing).await.unwrap();
        assert_eq!(check.decision, Decision::admit(), "replacing {replacing}");
    }
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = other.local_addr().unwrap().port();
    let check = check_launch_in(&ext, &slot, &fine_setup(), config_on("127.0.0.1", port), true).await.unwrap();
    assert_eq!(setup_limit(&check), Some(crate::launch_policy::LIMIT_SETUP), "another program's port still is");
}

#[tokio::test]
async fn setup_checks_report_the_first_problem_a_start_would_meet() {
    let _no_forks = FORKS.write().await;
    let ext = crate::launch_policy::Extensions::none().without_machine_policy();
    let slot = Mutex::new(ServerSlot::default());
    let key: fn(&ServerConfig) -> HerdResult<Option<setup::Problem>> = |_| Ok(Some(setup::Problem::Key { field: "extra_args", text: "key".into() }));
    let engine: fn(&ServerConfig) -> HerdResult<Option<setup::Problem>> = |_| Ok(Some(setup::Problem::Engine { field: "engine", text: "engine".into() }));
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let text = |check: LaunchCheck| check.decision.findings[0].text.clone();
    let both = setup::Setup::new(setup::SetupReads { remote_key: key, engine });
    assert_eq!(text(check_launch_in(&ext, &slot, &both, config_on("127.0.0.1", port), false).await.unwrap()), "key");
    let engine_only = setup::Setup::new(setup::SetupReads { engine, ..setup::SetupReads::fine() });
    let check = check_launch_in(&ext, &slot, &engine_only, config_on("127.0.0.1", port), false).await.unwrap();
    assert_eq!(check.decision.findings[0].field, "port", "the port comes before the engine");
    drop(taken);
    let after = setup::Setup::new(setup::SetupReads { engine, ..setup::SetupReads::fine() });
    assert_eq!(text(check_launch_in(&ext, &slot, &after, config_on("127.0.0.1", port), false).await.unwrap()), "engine");
    let unsplittable = setup::Setup::new(setup::SetupReads {
        engine: |_| Err(HerdError::Server("Extra arguments in Settings have an unclosed quote.".into())),
        ..setup::SetupReads::fine()
    });
    assert!(check_launch_in(&ext, &slot, &unsplittable, config_on("127.0.0.1", free_port()), false).await.is_err(), "a configuration error stays an error");
    let remote = check_launch_in(&ext, &slot, &fine_setup(), config_on("0.0.0.0", free_port()), false).await.unwrap();
    assert_eq!(remote.decision.is_refusal(), cfg!(target_os = "macos"), "MLX serves only on loopback");
}
```

In `setup.rs` tests (the `_at` helpers are `#[cfg(test)]` forms taking `Instant`):

```rust
#[test]
fn only_a_port_that_accepted_nothing_is_reused_and_only_briefly() {
    let setup = Setup::new(SetupReads::fine());
    let now = Instant::now();
    setup.remember_free_at("127.0.0.1", 8080, now);
    assert!(setup.free_at("127.0.0.1", 8080, now + Duration::from_secs(4)));
    assert!(!setup.free_at("127.0.0.1", 8081, now));
    assert!(!setup.free_at("127.0.0.1", 8080, now + FREE_PORT_REUSE));
    setup.forget_free();
    assert!(!setup.free_at("127.0.0.1", 8080, now));
}
```

Update `a_restart_preview_reads_the_running_server_and_changes_nothing` in `server.rs` to call `check_launch_in(&ext, &slot, &fine_setup(), config.clone(), replacing)`. Its JSON stays byte-identical; add the comment "Herd's own server holds 8080, so the port is not probed".

- [ ] **Step 2: Run to verify they fail.** `cargo test --locked setup` in `desktop/src-tauri`. Expected: compile error, module `setup` not found.

- [ ] **Step 3: Implement** `setup.rs`, the `check_launch_in` parameter and `AppState.setup` as in Interfaces. Doc comment on the module: "Herd's own checks that concern this computer's setup or the launch's own address, port and key option, made by a launch check before any launch policy provider, in the order a start meets them; the first failure is a `setup` refusal. A start keeps its own errors for each of them, and a port taken after the check is still a start error."

- [ ] **Step 4: Run the whole suite.** In `desktop/src-tauri`, run `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings`. In `desktop`, run `npm run build` and `npm test`. Run `desktop/scripts/check-launch-policy.sh` on Linux or macOS as the Global Constraints say, and `cargo test --locked` on a Mac for the macOS branch of `SetupReads::system` (or record it as owed). Expected: PASS, with no golden JSON changed.

- [ ] **Step 5: Document it in SDD-02 FR-34.**
  - After "`check_launch` runs the same pipeline without side effects as the user edits;", add: "before any provider, it runs Herd's setup checks (the bind address, the launch's own API key option, the port unless Herd's own server holds it, the engine program and Herd's own key file) and returns the first failure as a refusal whose one finding carries `setup`, neither transient nor blocking a save; Start keeps its own errors for these, and a port taken after the check is a start error. The port check binds a socket briefly without listening;"
  - Add to the acceptance column: "a check reports a taken port, an address that is not on this computer, an unverifiable key and a missing engine as `setup` refusals without asking a provider, and never reports Herd's own server's port (test)".

- [ ] **Step 6: Commit**

```bash
git add desktop/src-tauri/src/commands/server/setup.rs desktop/src-tauri/src/commands/server.rs desktop/src-tauri/src/state.rs docs/sdd/SDD-02-herd-release-hardening.md
git commit -m "Check the engine, address, key and port before launch policy providers"
```

### Task 4: Recognise the sign-in task's server for a switch

**Files:**

- Create: `desktop/src-tauri/src/commands/server/sign_in.rs`
- Modify: `desktop/src-tauri/src/commands/server/windows_probe.rs` (`listener_owner`; `tcp_table` takes the table class; `ProcessPin` becomes `pub(super)` and gains `image`; `parent_pid`; tests)
- Modify: `desktop/src-tauri/Cargo.toml` (the `windows-sys` feature `Win32_System_Diagnostics_ToolHelp`, for `parent_pid`; this task comes after the Task 1 tag, so the Step 9 scope diff is unaffected, and `Cargo.lock` records no features, so it does not change)
- Modify: `desktop/src-tauri/src/task.rs` (`query_with`, whose opt-in script fragment reads the running instances, `query_timed` calling it without them, `TaskInfo.engine_pids`, `windows::task_engine`, `windows::owned_task_engine`, `windows::bound_launcher`, tests)
- Modify: `desktop/src-tauri/src/commands/server/setup.rs` (`Setup::refusal` takes the recognised engine)
- Modify: `desktop/src-tauri/src/commands/server.rs` (`pub(crate) mod sign_in;`, `check_launch_in` takes `&SignIn`, `check_launch` passes `&state.sign_in`, commands `sign_in_server` and `stop_sign_in_server`, tests)
- Modify: `desktop/src-tauri/src/state.rs` (`AppState.sign_in`), `desktop/src-tauri/src/lib.rs` (register the two commands)
- Modify: `desktop/src/api/tauri.ts` (`SignInServer`, `api.signInServer`, `api.stopSignInServer`)
- Modify: `docs/sdd/SDD-02-herd-release-hardening.md` (FR-34, and a new "Added for Home" row beside the "Unchanged" commands and events row)

This task comes after the Task 1 tag and does not change the launch policy surface: `ReplacedServer` (`launch_policy/slots.rs:288-297`) already has every field it fills. Today `check_launch_in` fills `ReplacedServer` only from Herd's own slot (`commands/server.rs:690-697`, through `ServerSlot::replaced`, `state.rs:132-140`, which copies the slot server's id, pid, `windows_creation_time` and record), so with an empty slot a replacing check is a plain live check. A launch policy provider that scores a replacement needs only the replaced engine's process id and creation time; without them it answers a replacing check with a transient refusal. So no provider change is needed once Herd supplies them for the sign-in engine.

**Hard dependency.** Stop task used to end the launcher without letting it release what its launch reserved with the launch policy provider, so the provider could still count the stopped server: the Start after the stop could then be refused, and **Start the previous configuration** would probably be refused for the same reason. Herd's half of the fix has landed with the Windows graceful stop: Stop task signals the launcher, which ends its engine and lets launch policy extensions finish their end-of-launch work before it exits. `sign_in::stop` goes through the existing Stop task path (`stop_autostart_server`), so it takes that graceful stop unchanged. The provider side that releases the launch's reservations in that work is still other work. This task's unit tests, and the frontend tests of Tasks 8, 11, 12 and 13, do not wait for it; the native acceptance of the sign-in switch does (see Native acceptance).

**Recognition rule.** The server on the bound preset's address is the sign-in task's only when all of these hold. Herd takes nothing else for it:

1. Herd's task binding names a preset (`task::windows::bound_launcher`, new: the binding file's `preset_id` and `exe_path`, a file read with no scheduler call, like `bound_preset_id`; the task runs that preset, which need not be the current default), and that preset is in the store: its host and port are the address.
2. The TCP listener on that address has an owning process id (`listener_owner`). The host gives the addresses: brackets are stripped with `bare_host` (not `probe_host`, which turns `0.0.0.0` into a loopback address); `localhost` means 127.0.0.1 and ::1; an IP literal means itself; any other name gives no listener, with no DNS lookup. Herd reads the AF_INET and AF_INET6 tables from `GetExtendedTcpTable` with `TCP_TABLE_OWNER_PID_LISTENER`, and a `MIB_TCP_STATE_LISTEN` row matches when its port is the preset's and its local address is one of those addresses or that family's unspecified address (0.0.0.0 or ::).
3. `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)` on it succeeds (`ProcessPin::open`, `windows_probe.rs`), `GetProcessTimes` gives its creation time (`ProcessPin::birth`, the same FILETIME ticks `EngineProcess::read` in `launch_policy/lifecycle.rs` records for Herd's own engine), and `QueryFullProcessImageNameW` gives its program (`ProcessPin::image`, new; the function is in the already-enabled `Win32_System_Threading` feature of `windows-sys` 0.61.2). The program, canonicalized, equals the engine program Settings resolve to (`find_llama_server(settings.llama_server_path.as_deref())`, canonicalized), compared without ASCII case.
4. The process was started by the task's launcher. An engine is a direct child of the process that starts it (`launch_policy/lifecycle.rs` `spawn_prepared` → `process::spawn_classified` → `windows::spawn_engine` → `cmd.spawn()`, `process.rs:279-332`), and the task's action runs the binding's `exe_path` with `--serve-preset` (`owned`, `task.rs:268-279`). So: `parent_pid(pid)` (new, `windows_probe.rs`: `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)`, then `Process32FirstW` / `Process32NextW` until `th32ProcessID` is the engine's, giving `PROCESSENTRY32W.th32ParentProcessID`) names a parent; `ProcessPin::open(parent)` succeeds and the parent is still running; its `birth()` is known and no later than the engine's, which guards against a reused parent process id; its `image()`, canonicalized, equals the binding's `exe_path` canonicalized, compared without ASCII case; and the parent is not `std::process::id()`, because the desktop app and the launcher are the same program and an engine the desktop started is Herd's own server. Herd keeps the parent's pin open until rule 5 is answered.
5. Task Scheduler reports Herd's own task running, with exactly one running instance whose process is that parent: the registered task matches its binding (`owned`), its state is 4, and its running instances (`GetInstances(0)` on the registered task, read in the same `query_with(.., true)` PowerShell call that reads the state; no other caller reads them) are exactly one, whose `EnginePID` is the parent's process id (`owned_task_engine`, new; the bool reading behind `task_running`, which reports scheduler state only, is unchanged). `EnginePID` is not llama-server's process id. Microsoft documents it only as the process running the task. For an exec action Herd relies on it being the action's own process, here the launcher (the binding's `exe_path` with `--serve-preset`; `lib.rs` runs `launcher::dispatch` in that process before Tauri and never starts itself again); native acceptance checks this on the Windows build it records. If it names any other process, the engine is not recognised and its port stays a Setup problem. So it is compared with the parent's process id, never with the listener's. Herd opens the parent's pin before the scheduler call and checks after it that the parent still runs (`parent_alive`); a held process handle keeps its process id from being reused, so an `EnginePID` equal to it during the call names this launcher. Herd's own launcher program started by hand, or by any other scheduled task, is another process than that instance, so its engine fails this rule. As Herd registers it (`xml()` in `task.rs`: `InteractiveToken`, `LeastPrivilege`), the task runs at the desktop's own level, so the desktop sees its instance. `owned()` does not check the principal's run level. On the development Windows build a non-elevated read was seen to return the instance of a task registered with `RunLevel` `Highest`, so whether `GetInstances` hides the instance of a task whose run level was raised outside Herd is unverified; native acceptance checks it. If the instance is reported, such a task's engine can be recognised, and a switch then goes through Stop task, which ends it or returns its error; if it is hidden, the engine is not recognised and the port stays a Setup problem. No code depends on either. A missing instance fails closed. `MultipleInstancesPolicy` `IgnoreNew` keeps the task at one instance, and `install_binding` refuses while the task's state is 2 or 4, so Herd never re-registers a running task. This is a PowerShell call (`query_with`), so Herd makes it at most once per listening process: the answer is kept as a `Proof` for that process id and creation time, and a check, a poll or a stop that meets the same process reuses it, reading neither the program, the parent nor the scheduler again. A scheduler that cannot be read within `SIGN_IN_QUERY_TIMEOUT`, or a running task whose instances cannot be read (the error of `task::windows::task_engine`), is kept as unread for `SIGN_IN_RETRY_AFTER` (30 s): until then every read of that process is an error without asking again, and the port stays a Setup problem. Reads are single-flight: `current()` holds one async lock for the whole read, so a 3 s poll and a queued check never start two PowerShell calls, and the second caller reuses the first one's `Proof`. The first `identity()` read behind `owned_task_engine` runs under `TOOL_TIMEOUT` (15 s, `task.rs:119`), and `IDENTITY` is a `OnceLock` that keeps a failure for the rest of the run (`task.rs:197-206`), as it already does for Stop task: a failed first read leaves the sign-in server unrecognised, and its port a Setup problem, until Herd restarts.

On Linux and macOS `SignIn::system()` recognises nothing in this plan: Linux's unit proof (`unix_autostart::serving`) gives no process creation time, and macOS has no serving proof. There the sign-in task's port stays a Setup problem, as before.

**Races, and what Home does in each.**

- The server exits, or the task stops, between the check and the stop: `stop` still calls Stop task, which finds nothing running and returns `Ok` (`stop_owned`, `task.rs:504-521`); the port is free, the wait ends at once, and the Start's own decision is the real one.
- The task restarts between the check and the stop: its new engine may not listen yet, so `current()` recognises nothing and `stop` pins nothing, but `stop` always calls Stop task, which ends the task whatever its engine process is; the wait then holds until the bound preset's port is free, and the Start decides.
- A read fails at the moment of the stop (the TCP table, the process, Settings, or a scheduler kept as unread): `stop` pins nothing but still calls Stop task and waits for the bound preset's port, so a server Herd could not read never runs beside the new one. Only a failure to read the binding or the store, which gives the address to wait for, makes `stop` return an error before Stop task, and then nothing is stopped or started.
- A process id reused by another program: its creation time differs, so a kept `Proof` never matches it, and the stop pins the engine by process id and creation time before it ends the task. A reused parent process id is younger than the engine, so rule 4 rejects it, and the parent's pin, opened before the scheduler call, keeps its process id from being reused while Task Scheduler is asked. The stop is Stop task's (`stop_owned` → `end_and_wait` → `stop_in_order`): it signals the per-user stop event, then ends the task through Task Scheduler (`schtasks /end`) if it has not stopped, never ending a process by its id, so a reused process id never makes Herd end another program. The stop event is shared: a switch from, or a **Stop** of, a running sign-in task also stops any other `--serve-preset` launcher this user runs in the same session (owner decision 2026-11-26).
- A llama-server started by hand, from another folder or from the same engine program, listening on the bound port: its parent is not the task's launcher (rule 4), so it is not recognised, and rows on that port stay a Setup problem.
- Herd's own launcher program started by hand, or by any other scheduled task, for the bound preset's address while Herd's task runs but its own launcher does not hold the port (for example while it still waits for its model and engine files): its engine passes rules 1 to 4, but the one running instance of Herd's task is the task's own launcher, another process id, so rule 5 fails (`Some(Some(other))` is `Some(false)`). It is not recognised, rows on that port stay a Setup problem, and no switch is offered for it. With Herd's task not running, the scheduler reports no instance, and the same holds. A switch already decided against the task's own engine still ends the task through Stop task, whose shared stop event stops such a launcher too when it runs in this user's session. If a launcher Stop task does not reach (one in another session, or one without a stop event) has taken the port by then, the wait sees it held and the card shows the stop's error; nothing starts, and no process is ended by its id.
- Task Scheduler reports no instance, or more than one, for a task in state 4: `task::windows::task_engine` gives `Ok(None)`, the answer is `Some(false)`, and the port stays a Setup problem. Instances that could not be read give its error instead, kept as unread for the back-off.
- The task's launcher exits while Herd asks Task Scheduler: `parent_alive()` is false after the call, so the answer is `Some(false)`. Once assigned, its engine runs in the launcher's kill-on-close job object (`process.rs:205-252`, `Job` through `ENGINE_JOB`) and does not outlive it. An engine whose assignment failed is one the launcher could not contain (`process.rs:332-352`). If such an engine outlives a recognised launcher, a kept `Some(true)` can name it, and a switch then ends in the stop's error: Stop task finds nothing to end and the engine does not exit within `SIGN_IN_STOP_WAIT`. No process is ended by its id.
- Task Scheduler reports a state and its instances in one call but not atomically. An instance it still reports for a launcher that has already exited can match the listener's parent only if that process id has been reused by a launcher whose engine already listens on the bound address, which needs the scheduler to release its handle to the old launcher before it ends the instance. Herd assumes, without a test, that the Task Scheduler service holds its action's process until it ends the instance, and adds no further guard; this is a path by which a launcher the task did not start could pass, and the spec's Races records it.
- The Task Scheduler service restarts, or Herd's task is registered again from elsewhere, while the launcher runs: `GetInstances` is then expected to report no instance for it (not observed), so the engine is not recognised and its port is a Setup problem. If a `Some(true)` was kept before that, Stop task may find no instance to end; the wait then sees the port still held, and the card shows the stop's error. Nothing starts, and no process is ended by its id.
- A task whose run level was raised outside Herd: on the development Windows build a non-elevated `GetInstances` was seen to return the instance of a `RunLevel` `Highest` task, so whether its instance is hidden is unverified, and native acceptance checks it. If it is reported, its engine can be recognised and the switch's stop is Stop task's: if Stop task cannot end it, the card shows the stop's error and nothing starts. If it is hidden, the answer is `Some(false)` and the port stays a Setup problem (rule 5).
- A row on the sign-in engine's port but another address (for example 127.0.0.2:8080 while the engine serves on 127.0.0.1:8080): the port step is skipped only for the engine's own address (Interfaces, `Setup::refusal`), so another program holding that address stays a Setup problem and the switch never stops the sign-in server for it.
- Home reads `sign_in_server` every 3 s (Task 13), so its view can be one poll late. A sign-in server that has just started can leave a row a Setup problem, or a Start a plain Start that meets the port as a start error, until the next poll; one that has just stopped can leave a row reading "if you switch", and its switch then calls Stop task, which finds nothing to end. In both cases the Start's own fresh check and start decide.
- The engine has not exited, or the port is still taken, after `SIGN_IN_STOP_WAIT`: `stop_sign_in_server` returns the error "Herd stopped the sign-in task, but <endpoint> is still in use. Check again in a moment.", and the switch ends with `stop_failed`.

**Interfaces:**

- In `sign_in.rs`:
  - `pub(crate) const SIGN_IN_SERVER_ID: u64 = 0;` Herd's own slot ids start at 1 (`ServerSlot::next_id` increments `last_id`, which is 0 before the first start), so 0 is never a slot server; the launcher numbers its engines with its own counter, which the desktop cannot read. Providers identify the replaced process by its process id and creation time.
  - `pub(crate) const SIGN_IN_STOP_WAIT: Duration = Duration::from_secs(10);` (Stop task returns once the launcher has left Running; this wait covers the engine and its port), `pub(crate) const SIGN_IN_QUERY_TIMEOUT: Duration = Duration::from_secs(5);` and `pub(crate) const SIGN_IN_RETRY_AFTER: Duration = Duration::from_secs(30);`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub(crate) struct SignInEngine { pub(crate) host: String, pub(crate) port: u16, pub(crate) pid: u32, pub(crate) windows_creation_time: Option<u64>, pub(crate) preset_id: String }` with `pub(crate) fn replaced(&self) -> ReplacedServer`: `server_id: SIGN_IN_SERVER_ID`, `pid: Some(pid)`, `windows_creation_time`, `record: None`. It is built as a struct literal inside the crate (`#[non_exhaustive]` binds only other crates, as `ServerSlot::replaced` shows). `record` is None: the launcher logs its launch record but keeps none the desktop can read, and a record Herd assembled from the bound preset now could differ from what the launcher started (Settings and advisors' proposals may have changed since sign-in).
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub(crate) struct Parent { pub(crate) pid: u32, pub(crate) birth: Option<u64>, pub(crate) image: PathBuf }`, `#[derive(Debug, Clone, PartialEq, Eq)] pub(crate) struct Listener { pub(crate) pid: u32, pub(crate) birth: Option<u64>, pub(crate) image: PathBuf, pub(crate) parent: Option<Parent> }` (`parent` is None only when `parent_pid` gives `Ok(None)`, `OpenProcess` on the parent fails, or the parent has exited, which is `Some(false)`, kept; a failed `parent_pid` (snapshot or walk error), or a listener or parent whose `image()` is None, is a read failure: `current()` returns the error below and keeps no `Proof`; the caller keeps the parent's `ProcessPin` open while it asks the scheduler), `pub(crate) struct Expected<'a> { pub(crate) program: &'a Path, pub(crate) launcher: &'a Path, pub(crate) own_pid: u32 }` (the engine program and the binding's `exe_path`, both canonicalized by the caller, and `std::process::id()`), and `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub(crate) struct Proof { pub(crate) pid: u32, pub(crate) birth: u64, pub(crate) sign_in: Option<bool>, pub(crate) asked: std::time::Instant }` (`sign_in`: `Some(true)` the sign-in engine, `Some(false)` not it, `None` the scheduler could not be read).
  - `pub(crate) fn recognise(listener: &Listener, expected: &Expected, now: Instant, task_engine: impl FnOnce() -> Option<Option<u32>>, parent_alive: impl FnOnce() -> bool) -> Option<Proof>` (rules 3 to 5): None when the listener has no creation time (nothing to keep the answer under). A listener whose program is not `expected.program`, or whose parent fails rule 4, is `Some(Proof { sign_in: Some(false), .. })` without asking the scheduler, so a poll never reads it again. Otherwise `task_engine()` answers: `None` (unread) is kept as `sign_in: None`; `Some(Some(pid))` with `pid` equal to the listener's parent's process id is `sign_in: Some(parent_alive())`, `parent_alive` being called only then, after the scheduler call; `Some(Some(other))` or `Some(None)` (not running, or not exactly one instance) is `sign_in: Some(false)`. Each is kept with `asked: now`. Paths compare without ASCII case.
  - `pub(crate) fn reuse(kept: Option<Proof>, pid: u32, birth: u64, now: Instant) -> Option<Proof>`: the kept `Proof` when it names this process id and creation time and either has an answer or is unread and younger than `SIGN_IN_RETRY_AFTER`; else None, and the caller reads the process again.
  - `pub(crate) async fn wait_released<F, Fut>(deadline: tokio::time::Instant, exited: impl FnMut() -> bool, free: F) -> bool where F: FnMut() -> Fut, Fut: Future<Output = bool>`: every 100 ms until `exited()` and then `free()` both answer true (true), or `deadline` passes (false).
  - `pub(crate) enum SignIn { System { proof: std::sync::Mutex<Option<Proof>>, asking: tokio::sync::Mutex<()> }, #[cfg(test)] Known(Option<SignInEngine>), #[cfg(test)] Unreadable }` with `SignIn::system()`, `#[cfg(test)] SignIn::known(engine)`, `#[cfg(test)] SignIn::unreadable()`, `pub(crate) fn forget(&self)` (drops the kept `Proof`) and `pub(crate) async fn current(&self) -> HerdResult<Option<SignInEngine>>`:
    - On Windows, `current()` takes `asking` for the whole read, so concurrent callers wait and then reuse the `Proof` the first one kept (the `std::sync::Mutex` is never held across an await or a blocking read). Every read runs on a blocking thread. It reads the binding and the store (rule 1), `listener_owner`, `ProcessPin::open` and `birth()`; then `reuse(kept, pid, birth, now)`, and only without a reusable `Proof` the image, the engine program, the binding's `exe_path`, `parent_pid` and the parent's pin, then `recognise` with `task_engine` = `|| task::windows::owned_task_engine(SIGN_IN_QUERY_TIMEOUT).ok()` and `parent_alive` = `|| pin.running()` on that parent pin, which stays open from before the scheduler call until `recognise` returns, keeping its `Proof`.
    - `Ok(Some(engine))` when the `Proof` says `Some(true)`. `Ok(None)` when there is no binding, no such preset, no listener on its address, a process Herd cannot open or whose creation time it cannot read, no engine program in Settings, or a `Proof` saying `Some(false)`. `Err(HerdError::Server("Herd could not read the sign-in task's server just now. Check again in a moment."))` when a read fails (the binding file, the store, Settings, the TCP table, `parent_pid`, or the listener's or the parent's image) or the `Proof` is unread.
    - On other platforms `current()` is `Ok(None)`. `Known(engine)` answers `Ok(engine)` and `Unreadable` answers that error, with no read.
  - `pub(crate) async fn stop(sign_in: &SignIn) -> HerdResult<()>` (Windows):
    1. Read the bound preset's host and port (rule 1); a read error returns it, and nothing is stopped. With no binding or no such preset there is no address to wait for.
    2. `current().await`: on `Ok(Some(engine))`, pin it with `ProcessPin::open(engine.pid)` and keep the pin only when `birth() == engine.windows_creation_time`. `Ok(None)`, an `Err`, or a pin whose birth differs keeps no pin: a read failure never skips the stop.
    3. Then, whatever step 2 found, `crate::commands::settings::stop_autostart_server().await?`, the existing Stop task path (`task::windows::stop` → `stop_owned` → `end_and_wait`): it checks Herd's ownership of the task, returns `Ok` when the task is not running (`task.rs:504-521`), and refuses a task without a matching ownership record.
    4. `wait_released(now + SIGN_IN_STOP_WAIT, || pin.as_ref().map_or(true, |p| !p.running()), || async { match &address { Some((host, port)) => bind_probe(host, *port).await != BindProbe::InUse, None => true } })`, then `forget()`, and the error above (Races) when it returns false.
    - The Running card's own **Stop** for the sign-in server calls the same `stop`, so an explicit Stop ends the task whenever Settings' Stop task would, whether or not Herd still recognises the engine; only a binding or store that cannot be read (step 1) stops nothing and shows that error.
    - On other platforms `stop` returns `Err(HerdError::Server("Herd recognises the sign-in task's server only on Windows.".into()))`; Home never calls it there, because `sign_in_server` returns null.
    - No unit test calls `stop`: it ends the real scheduled task. Its pure parts (`reuse`, `recognise`, `wait_released`) are tested instead.
- In `windows_probe.rs`: `tcp_table(family, class)` (`connection_owner` passes `TCP_TABLE_OWNER_PID_CONNECTIONS`, as today); `pub(super) fn listener_owner(host: &str, port: u16) -> io::Result<Option<u32>>` (rule 2: the owner of the first matching LISTEN row, `Ok(None)` for a host that is neither `localhost` nor an IP literal); `pub(super) fn parent_pid(pid: u32) -> io::Result<Option<u32>>` (rule 4; the snapshot handle is closed through `OwnedHandle`); `pub(super) struct ProcessPin` with `pub(super)` `open`, `running`, `birth` and the new `pub(super) fn image(&self) -> Option<PathBuf>` (`QueryFullProcessImageNameW` with `PROCESS_NAME_WIN32` into a 32,768-unit buffer, `OsString::from_wide`).
- In `task.rs` (`windows`):
  - `TaskInfo` gains `#[serde(default)] engine_pids: Option<Vec<u32>>` (`null` and an absent field give None, `[]` gives `Some` of an empty list). The instance read is opt-in, so the Settings status, install, Stop task (`stop_owned` and the `end_and_wait` poll, which reads the task while it is ending) and uninstall never call `GetInstances`. The body of `query_timed` moves into `fn query_with(name: &str, timeout: Duration, instances: bool) -> HerdResult<TaskInfo>`, and `fn query_timed(name: &str, timeout: Duration) -> HerdResult<TaskInfo> { query_with(name, timeout, false) }`; only `owned_task_engine` calls `query_with(&name, timeout, true)`. In the script, after `$principalSid=...;`, Herd reads the state once and adds the fragment, passed to `format!` as the argument `{instances}` (`let instances = if instances { INSTANCES_SCRIPT } else { "" };`), so the callers that read no instances run the same reads as today:

    ```text
    $state=[int]$task.State; $enginePids=$null;
    {instances}
    ```

    `INSTANCES_SCRIPT` is a plain `&str` constant beside `PRINCIPAL_SID_SCRIPT`, inserted as an argument and never parsed as a format string, so its braces are single. A throw inside it gives `null` (unread), never an empty list; a null instance is skipped, because `[int]` of a missing `EnginePID` is 0:

    ```text
    if ($state -eq 4) { try { $enginePids=@($task.GetInstances(0) | ForEach-Object { if ($null -ne $_) { [int]$_.EnginePID } }) } catch { $enginePids=$null } } else { $enginePids=@() }
    ```

    The emitted line stays inside the `format!` string, so its braces stay doubled: `@{{exists=$true;state=$state;command=$command;arguments=$arguments;user_id=$principalSid;action_count=[int]$actions.Count;engine_pids=$enginePids;xml=$task.Xml}}|ConvertTo-Json -Compress`. Windows PowerShell 5.1 serializes `$null` as `null`, `@()` as `[]` and one instance as `[30]`.
  - `fn task_engine(info: &TaskInfo, binding: Option<&Binding>, identity: &Identity) -> HerdResult<Option<u32>>`, pure: `Ok(None)` when `info.state != 4` or `!binding.is_some_and(|b| owned(info, b, identity))`; then `Err(invalid("cannot read the task's running instance"))` when `info.engine_pids` is None, so a running task whose instances could not be read is unread (kept for the `SIGN_IN_RETRY_AFTER` back-off), never `Some(false)`; then `match info.engine_pids.as_deref() { Some([pid]) if *pid != 0 => Ok(Some(*pid)), _ => Ok(None) }`.
  - `pub(crate) fn owned_task_engine(timeout: Duration) -> HerdResult<Option<u32>>`: `identity()`, `task_name`, `query_with(&name, timeout, true)`, `read_binding()`, then `task_engine(&info, binding.as_ref(), &identity)`. The pid it returns is the launcher's, the process the task's one running instance runs, not llama-server's. It changes nothing. The bool reading behind `task_running` stays as it is.
  - `pub(crate) fn bound_launcher() -> HerdResult<Option<(String, String)>>`: `read_binding()?.map(|b| (b.preset_id, b.exe_path))`. It changes nothing and asks no scheduler.
- `Setup::refusal(&self, config, slot, sign_in: Option<&SignInEngine>)`: the port step is also skipped when `sign_in` holds the configuration's own address: the same port number, and either the same host (`bare_host` of each, compared without ASCII case) or one of the two hosts is `0.0.0.0` or `::`. A row on that port with another host runs `bind_probe` as usual, so any other holder stays `setup_port_taken`. (The slot skip stays a port-number match, as Task 3 has it.)
- In `server.rs`, `pub(crate) fn replacement(own: Option<ReplacedServer>, signed_in: Option<&sign_in::SignInEngine>) -> Option<ReplacedServer>` is `own.or_else(|| signed_in.map(sign_in::SignInEngine::replaced))`: Herd's own slot server first, then the recognised sign-in engine. It is the testable core of the replacement choice, since a check that reaches a provider resolves the real engine (`check_config_detailed`, `commands/server.rs:620-631`).
- `check_launch_in(ext, slot, setup, sign_in: &SignIn, config, replacing_current)`: `own` is `slot.replaced()` when `replacing_current`; `signed_in` is `sign_in.current().await.unwrap_or(None)` only when `replacing_current` and `own` is None (an empty slot), so a plain check never asks, and a sign-in server Herd cannot read is no switch target (the check stays a plain one and its port a Setup problem); `setup.refusal(&config, slot, signed_in.as_ref())`; then `replacing` is `replacement(own, signed_in.as_ref())`. `check_launch` passes `&state.sign_in`.
- Commands: `#[derive(Debug, Clone, Serialize, PartialEq)] pub struct SignInServer { pub endpoint: String, pub preset_id: String, pub since: String }`, where `since` is the engine's creation time as decimal FILETIME ticks (`windows_creation_time`), an opaque generation so that Home notices a restarted sign-in server on the same endpoint; `sign_in_server(state) -> HerdResult<Option<SignInServer>>` is `None` while Herd's own slot holds a server, else `state.sign_in.current().await?` with `endpoint` from `host_port`; `stop_sign_in_server(state) -> HerdResult<()>` refuses with `HerdError::Server("Herd's own server is running. Stop it with Stop instead.")` while the slot holds a server, else calls `sign_in::stop(&state.sign_in)`.
- `AppState.sign_in: sign_in::SignIn` is `SignIn::system()`.
- TS: `export interface SignInServer { endpoint: string; preset_id: string; since: string }`, `api.signInServer(): Promise<SignInServer | null>` (`invoke("sign_in_server")`), `api.stopSignInServer(): Promise<void>` (`invoke("stop_sign_in_server")`). No process id crosses IPC; `since` is a creation time, not a process id.

- [ ] **Step 1: Write the failing tests.**

In `sign_in.rs` tests:

```rust
#[test]
fn only_the_engine_program_started_by_the_running_tasks_launcher_is_the_sign_in_engine() {
    let now = Instant::now();
    let expected = Expected { program: Path::new(r"C:\engines\llama-server.exe"), launcher: Path::new(r"C:\Apps\Herd\herd.exe"), own_pid: 9 };
    let launcher = Parent { pid: 30, birth: Some(5), image: PathBuf::from(r"C:\Apps\Herd\herd.exe") };
    let listener = |image: &str, parent: Option<Parent>| Listener { pid: 40, birth: Some(7), image: PathBuf::from(image), parent };
    let engine = listener(r"C:\Engines\LLAMA-SERVER.exe", Some(launcher.clone()));
    let proof = |sign_in| Some(Proof { pid: 40, birth: 7, sign_in, asked: now });
    let alive = || true;
    let unalive = || -> bool { panic!("parent_alive is asked only when the instance is this parent, after the scheduler call") };
    assert_eq!(recognise(&engine, &expected, now, || Some(Some(30)), alive), proof(Some(true)), "the task's one running instance is this launcher; paths compare without ASCII case");
    assert_eq!(recognise(&engine, &expected, now, || Some(Some(31)), unalive), proof(Some(false)), "Herd's launcher program started by hand while the task's own launcher, pid 31, runs");
    assert_eq!(recognise(&engine, &expected, now, || Some(None), unalive), proof(Some(false)), "the task is not running, or has not exactly one instance: kept as not the sign-in engine");
    assert_eq!(recognise(&engine, &expected, now, || None, unalive), proof(None), "an unreadable scheduler is kept as unread, for the back-off");
    assert_eq!(recognise(&engine, &expected, now, || Some(Some(30)), || false), proof(Some(false)), "the launcher exited during the scheduler call");
    let asked = std::cell::Cell::new(false);
    assert_eq!(recognise(&engine, &expected, now, || { asked.set(true); Some(Some(30)) }, || { assert!(asked.get(), "liveness is read after the scheduler answers"); true }), proof(Some(true)));
    let unasked = || -> Option<Option<u32>> { panic!("a process that is not the task's engine asks no scheduler") };
    let not_it = |listener: Listener, why: &str| assert_eq!(recognise(&listener, &expected, now, unasked, unalive), proof(Some(false)), "{why}");
    not_it(listener(r"C:\other\llama-server.exe", Some(launcher.clone())), "another program");
    not_it(listener(r"C:\engines\llama-server.exe", None), "no parent Herd can open");
    not_it(listener(r"C:\engines\llama-server.exe", Some(Parent { image: PathBuf::from(r"C:\Windows\System32\cmd.exe"), ..launcher.clone() })), "started by hand from a shell");
    not_it(listener(r"C:\engines\llama-server.exe", Some(Parent { birth: Some(8), ..launcher.clone() })), "a parent younger than the engine is a reused process id");
    not_it(listener(r"C:\engines\llama-server.exe", Some(Parent { birth: None, ..launcher.clone() })), "a parent with no creation time");
    not_it(listener(r"C:\engines\llama-server.exe", Some(Parent { pid: 9, ..launcher.clone() })), "an engine the desktop started is Herd's own server");
    assert_eq!(recognise(&Listener { birth: None, ..engine.clone() }, &expected, now, unasked, unalive), None, "no creation time: nothing to keep the answer under");
}

#[test]
fn a_kept_answer_is_reused_and_an_unread_one_only_until_its_back_off() {
    let now = Instant::now();
    let answered = Proof { pid: 40, birth: 7, sign_in: Some(true), asked: now };
    let unread = Proof { sign_in: None, ..answered };
    assert_eq!(reuse(Some(answered), 40, 7, now + Duration::from_secs(3600)), Some(answered), "an answer holds for the process");
    assert_eq!(reuse(Some(answered), 40, 8, now), None, "a reused process id is another process");
    assert_eq!(reuse(Some(unread), 40, 7, now + SIGN_IN_RETRY_AFTER - Duration::from_secs(1)), Some(unread), "not asked again before the back-off");
    assert_eq!(reuse(Some(unread), 40, 7, now + SIGN_IN_RETRY_AFTER), None, "asked again after it");
    assert_eq!(reuse(None, 40, 7, now), None);
    assert!(SIGN_IN_RETRY_AFTER > SIGN_IN_QUERY_TIMEOUT * 5, "a scheduler that does not answer is asked rarely");
}

#[test]
fn a_sign_in_engine_is_replaced_by_its_process_identity_only() {
    let engine = SignInEngine { host: "127.0.0.1".into(), port: 8080, pid: 40, windows_creation_time: Some(7), preset_id: "p1".into() };
    let replaced = engine.replaced();
    assert_eq!((replaced.server_id, replaced.pid, replaced.windows_creation_time), (SIGN_IN_SERVER_ID, Some(40), Some(7)));
    assert!(replaced.record.is_none());
    assert_eq!(SIGN_IN_SERVER_ID, 0, "Herd's own slot ids start at 1");
}

#[tokio::test]
async fn the_stop_waits_for_the_engine_and_its_port_within_its_deadline() {
    let soon = || tokio::time::Instant::now() + Duration::from_millis(500);
    let mut polls = 0;
    assert!(wait_released(soon(), || { polls += 1; polls > 2 }, || async { true }).await, "the engine exits on the third poll");
    assert!(!wait_released(soon(), || true, || async { false }).await, "no pin (nothing recognised at the stop) and a port still held at the deadline");
    assert!(!wait_released(soon(), || false, || async { true }).await, "an engine that never exits");
    assert!(SIGN_IN_STOP_WAIT > Duration::from_secs(5), "Stop task returns once the launcher has left Running; this wait covers the engine and its port");
}
```

In `windows_probe.rs` tests (Windows only, like the module):

```rust
#[test]
fn the_listener_table_and_the_process_pin_name_this_test_process() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_eq!(listener_owner("127.0.0.1", port).unwrap(), Some(std::process::id()));
    assert_eq!(listener_owner("localhost", port).unwrap(), Some(std::process::id()));
    assert_eq!(listener_owner("example.invalid", port).unwrap(), None, "no DNS");
    let pin = ProcessPin::open(std::process::id()).unwrap();
    assert!(pin.birth().is_some());
    assert_eq!(
        std::fs::canonicalize(pin.image().unwrap()).unwrap(),
        std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap(),
    );
    let parent = parent_pid(std::process::id()).unwrap().expect("the test runner has a parent");
    assert_ne!(parent, std::process::id());
    drop(listener);
    assert_eq!(listener_owner("127.0.0.1", port).unwrap(), None);
    let every = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = every.local_addr().unwrap().port();
    assert_eq!(listener_owner("0.0.0.0", port).unwrap(), Some(std::process::id()), "a preset on every address");
    assert_eq!(listener_owner("127.0.0.1", port).unwrap(), Some(std::process::id()), "every address covers loopback");
}
```

In `task.rs` tests (`windows::tests`, Windows only, like the module), beside `ownership_requires_exact_command_arguments_and_current_user`. No test here creates, runs or reads a scheduled task:

```rust
#[test]
fn the_task_engine_is_the_single_running_instance_of_herds_own_task() {
    let identity = Identity { username: "Fixture".into(), sid: "S-1-5-21-1-2-3-1001".into() };
    let binding = Binding {
        task_name: task_name(&identity.username).unwrap(),
        preset_id: "p1".into(),
        preset_name: "Test".into(),
        exe_path: r"C:\Apps\Herd\herd.exe".into(),
        installed_at: "2026-01-01T00:00:00Z".into(),
    };
    let running = |engine_pids: Option<Vec<u32>>| TaskInfo {
        exists: true,
        state: 4,
        command: binding.exe_path.clone(),
        arguments: launcher_arguments("p1").unwrap(),
        user_id: identity.sid.clone(),
        action_count: 1,
        engine_pids,
        ..TaskInfo::default()
    };
    assert_eq!(task_engine(&running(Some(vec![30])), Some(&binding), &identity).ok(), Some(Some(30)), "the one running instance's process");
    assert_eq!(task_engine(&running(Some(vec![30, 31])), Some(&binding), &identity).ok(), Some(None), "more than one instance");
    assert_eq!(task_engine(&running(Some(Vec::new())), Some(&binding), &identity).ok(), Some(None), "no instance");
    assert_eq!(task_engine(&running(Some(vec![0])), Some(&binding), &identity).ok(), Some(None), "an instance with no process id");
    assert!(task_engine(&running(None), Some(&binding), &identity).is_err(), "a running task whose instances could not be read is unread, never not running");
    assert_eq!(task_engine(&TaskInfo { state: 3, ..running(Some(vec![30])) }, Some(&binding), &identity).ok(), Some(None), "ready, not running");
    let mut changed = running(Some(vec![30]));
    changed.arguments.push_str(" --unexpected");
    assert_eq!(task_engine(&changed, Some(&binding), &identity).ok(), Some(None), "a task whose action Herd did not register");
    assert_eq!(task_engine(&running(Some(vec![30])), None, &identity).ok(), Some(None), "no binding");
}

#[test]
fn a_task_reading_lists_its_instances_and_defaults_to_none() {
    let none: TaskInfo = serde_json::from_str(r#"{"exists":true,"state":3,"engine_pids":[]}"#).unwrap();
    assert_eq!(none.engine_pids, Some(Vec::new()), "a task with no running instance reads an empty list");
    let unread: TaskInfo = serde_json::from_str(r#"{"exists":true,"state":4,"engine_pids":null}"#).unwrap();
    assert_eq!(unread.engine_pids, None, "instances that could not be read stay unread, never empty");
    let absent: TaskInfo = serde_json::from_str(r#"{"exists":false}"#).unwrap();
    assert_eq!(absent.engine_pids, None, "a reading without instances, or a task that does not exist, has none read");
    let one: TaskInfo = serde_json::from_str(r#"{"exists":true,"state":4,"engine_pids":[30]}"#).unwrap();
    assert_eq!(one.engine_pids, Some(vec![30]));
}
```

The `TaskInfo` literals in the existing `task.rs` tests (`native_account_principals_resolve_to_sid_without_accepting_another_user` and `ownership_requires_exact_command_arguments_and_current_user`) gain `engine_pids: None,`. Native acceptance checks the real task's instance (see Native acceptance).

In `server.rs` tests:

```rust
fn signed_in(port: u16) -> sign_in::SignIn {
    sign_in::SignIn::known(Some(sign_in::SignInEngine { host: "127.0.0.1".into(), port, pid: 40, windows_creation_time: Some(7), preset_id: "p1".into() }))
}
fn no_sign_in() -> sign_in::SignIn { sign_in::SignIn::known(None) }

// Free Herd admits once the setup checks pass and resolves no engine, so these
// checks read no Settings and need no engine program on the test machine.
#[tokio::test]
async fn a_replacing_check_with_an_empty_slot_skips_only_the_sign_in_engines_address() {
    let _no_forks = FORKS.write().await;
    let ext = crate::launch_policy::Extensions::none().without_machine_policy();
    let slot = Mutex::new(ServerSlot::default());
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let limit = crate::launch_policy::LIMIT_SETUP;
    let switch = check_launch_in(&ext, &slot, &fine_setup(), &signed_in(port), config_on("127.0.0.1", port), true).await.unwrap();
    assert_eq!(switch.decision, Decision::admit(), "the sign-in engine's port is no setup problem for a switch");
    let plain = check_launch_in(&ext, &slot, &fine_setup(), &signed_in(port), config_on("127.0.0.1", port), false).await.unwrap();
    assert_eq!(setup_limit(&plain), Some(limit), "a plain Start there would fail");
    let unknown = check_launch_in(&ext, &slot, &fine_setup(), &no_sign_in(), config_on("127.0.0.1", port), true).await.unwrap();
    assert_eq!(setup_limit(&unknown), Some(limit), "a holder Herd does not recognise stays a setup problem");
    let unreadable = check_launch_in(&ext, &slot, &fine_setup(), &sign_in::SignIn::unreadable(), config_on("127.0.0.1", port), true).await.unwrap();
    assert_eq!(setup_limit(&unreadable), Some(limit), "a sign-in server Herd cannot read is no switch target");
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let elsewhere = check_launch_in(&ext, &slot, &fine_setup(), &signed_in(port), config_on("127.0.0.1", taken.local_addr().unwrap().port()), true).await.unwrap();
    assert_eq!(setup_limit(&elsewhere), Some(limit), "another program's port still is");
    // 127.0.0.2 is a loopback address on Windows and Linux; macOS has only 127.0.0.1 unless configured.
    #[cfg(not(target_os = "macos"))]
    {
        let beside = std::net::TcpListener::bind(("127.0.0.2", port)).unwrap();
        let other_address = check_launch_in(&ext, &slot, &fine_setup(), &signed_in(port), config_on("127.0.0.2", port), true).await.unwrap();
        assert_eq!(setup_limit(&other_address), Some(limit), "the same port on another address is not the sign-in engine's");
        drop(beside);
    }
}

#[tokio::test]
async fn a_switch_replaces_herds_own_server_first_then_the_sign_in_engine() {
    let engine = sign_in::SignInEngine { host: "127.0.0.1".into(), port: 8080, pid: 40, windows_creation_time: Some(7), preset_id: "p1".into() };
    let ids = |r: Option<ReplacedServer>| r.map(|r| (r.server_id, r.pid, r.windows_creation_time));
    let to_sign_in = replacement(None, Some(&engine));
    assert!(to_sign_in.as_ref().is_some_and(|r| r.record.is_none()), "no launch record for the sign-in engine");
    assert_eq!(ids(to_sign_in), Some((sign_in::SIGN_IN_SERVER_ID, Some(40), Some(7))));
    assert_eq!(ids(replacement(None, None)), None, "with neither, a replacing check is a plain live check");
    let (slot, _kill, _exited) = running_slot();
    let own = slot.lock().await.replaced();
    assert_eq!(ids(replacement(own, Some(&engine))), Some((7, Some(4242), None)), "Herd's own slot server is the one a switch replaces");
}
```

`check_launch_in` is not called with a provider here: with any provider, `check_config_detailed` resolves the real engine program from the real Settings, which these tests must not depend on. The replacement choice is tested through `replacement`, which `check_launch_in` uses.

- [ ] **Step 2: Run to verify they fail.** `cargo test --locked sign_in`, `cargo test --locked the_listener_table`, `cargo test --locked the_task_engine`, `cargo test --locked a_task_reading` and `cargo test --locked a_switch_replaces` in `desktop/src-tauri`. Expected: compile errors, module `sign_in`, `listener_owner`, `parent_pid`, `task_engine`, the `TaskInfo` field `engine_pids` and `replacement` not found.

- [ ] **Step 3: Implement** `sign_in.rs`, the `windows_probe.rs` and `task.rs` additions (`query_with` and its instance fragment, `query_timed` calling it without instances, `TaskInfo.engine_pids` with `engine_pids: None,` in the existing `TaskInfo` test literals, `task_engine`, `owned_task_engine`, `bound_launcher`), the `Cargo.toml` feature, `replacement`, the `Setup::refusal` and `check_launch_in` parameters, the two commands, `AppState.sign_in` and the TS wrappers, as in Interfaces. Mark the Windows-only helpers `#[cfg_attr(not(windows), allow(dead_code))]` where clippy would flag them on Linux and macOS. Every existing `check_launch_in` call in the `server.rs` tests (Task 3's and `a_restart_preview_reads_the_running_server_and_changes_nothing`) passes `&no_sign_in()` after the setup argument. Doc comment on the module: "The sign-in task's server, as Home switches from it: the listener on the bound preset's address counts only when its process runs the engine program Settings resolve to, has a readable creation time, was started by the task's launcher, and Task Scheduler reports that launcher as the one running instance of Herd's own task. Anything else on that port is not the sign-in server."

- [ ] **Step 4: Run the whole suite.** In `desktop/src-tauri`, `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings` on Windows (the recognition and the listener test are Windows code). Also run `cargo clippy --locked --all-targets -- -D warnings` on Linux (or WSL2) and on a Mac at the same commit, where the Windows-only code is compiled out, or record each run as owed, as the Global Constraints say. Run `desktop/scripts/check-launch-policy.sh` on Linux or macOS as the Global Constraints say, since `check_launch_in` changed. In `desktop`, `npm run build` and `npm test`. Expected: PASS, with no golden JSON changed.

- [ ] **Step 5: Document it in SDD-02.**
  - In FR-34, after "the port unless Herd's own server holds it" (Task 3), add: "or, for a replacing check with no server in Herd's own slot, the address of the sign-in task's server Herd recognises. Herd recognises it on Windows only: the listener on the bound preset's address belongs to the engine program Settings resolve to, Herd reads that process's creation time, that process was started by the task's launcher, and Task Scheduler reports that launcher as the one running instance of Herd's own task. Such a check passes that engine process (process id and creation time, `server_id` 0, no record) as the `ReplacedServer`;". Add to the acceptance: "a replacing check with an empty slot replaces the recognised sign-in engine and skips its address, a plain check still reports the port, and any other holder, the same port on another address included, stays a `setup` refusal (test)".
  - After the "Unchanged" commands and events row, add a row: "Added for Home: commands `sign_in_server`, `stop_sign_in_server` (ends the sign-in task by the existing Stop task path and waits up to 10 s for its engine to exit and its port to be free)". Leave the "Unchanged" row and its counts as they are.

- [ ] **Step 6: Commit**

```bash
git add desktop/src-tauri/Cargo.toml desktop/src-tauri/src/commands/server/sign_in.rs desktop/src-tauri/src/commands/server/windows_probe.rs desktop/src-tauri/src/task.rs desktop/src-tauri/src/commands/server/setup.rs desktop/src-tauri/src/commands/server.rs desktop/src-tauri/src/state.rs desktop/src-tauri/src/lib.rs desktop/src/api/tauri.ts docs/sdd/SDD-02-herd-release-hardening.md
git commit -m "Recognise the sign-in task's server so a launch check can replace it"
```

### Task 5: `last_used` record in the preset store

**Files:**

- Modify: `desktop/src-tauri/src/commands/presets.rs` (`PresetStore`, `LaunchOptions`, `LastUsed`, `record_last_used`, `clear_store_at`, tests)
- Modify: `desktop/src-tauri/src/commands/server.rs` (`start_server` signature and its `Ok(StartStatus::Started)` path)
- Modify: `desktop/src/api/tauri.ts` (`PresetStore`, `LastUsed`, `startServer`)
- Modify: `docs/sdd/SDD-02-herd-release-hardening.md` (the `start_server` contract row)

**Interfaces:**

- Produces (Rust):
  - `#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)] pub struct LaunchOptions { ctx_size: Option<u32>, n_gpu_layers: Option<i32>, threads: Option<u32>, extra_args: Option<String>, extensions: ExtensionValues }` (same serde attributes as `ServerConfig`'s fields).
  - `pub struct LastUsed { pub config: ServerConfig, pub preset_id: Option<String>, pub per_model: BTreeMap<String, LaunchOptions> }` keyed by `model_path`.
  - `PresetStore` gains `#[serde(default, skip_serializing_if = "Option::is_none")] pub last_used: Option<LastUsed>` beside its flattened `other` fields.
  - `pub(crate) fn record_last_used(config: &ServerConfig, preset_id: Option<String>) -> HerdResult<()>` through `mutate_store(store_location, …)`, with `record_last_used_at(path, config, preset_id)` as its testable core; sets `config` and `preset_id`, inserts `per_model[config.model_path]`.
  - `pub(crate) fn clear_store() -> HerdResult<()>` stays (its caller in `settings.rs` is unchanged) and becomes `clear_store_at(store_location)`, with `fn clear_store_at(location: impl FnOnce() -> HerdResult<(PathBuf, bool)>) -> HerdResult<()>` as its testable core: "Clear all presets" clears the presets and the default, and keeps `last_used` with `preset_id` set to `None`. Deleting one preset leaves `last_used` as it is; Home ignores a `preset_id` that names no preset (Task 8).
  - `start_server(app, state, config, confirmed: Option<bool>, preset_id: Option<String>)`; after a successful start it calls `record_last_used` on a blocking thread and, on error, writes one `[herd]` log line and still returns `Started`. The engine launch is unchanged: a Start's `replacing` is always none.
- Produces (TS): `interface LaunchOptions extends LlamaOptions {}`, `interface LastUsed { config: ServerConfig; preset_id: string | null; per_model: Record<string, LaunchOptions> }`, `PresetStore.last_used?: LastUsed | null`, `api.startServer(config, confirmed = false, presetId: string | null = null)` invoking with `{ config, confirmed, presetId }`. The Zustand store keeps only `presets` and `defaultPresetId`, as today; Home keeps the whole `PresetStore` it reads with `api.listPresets()` (Task 13).

- [ ] **Step 1: Write the failing tests** in `presets.rs` tests (temp dirs come from `crate::commands::models::test_dirs::TempDir`, and `fixture` is the existing preset fixture):

```rust
fn config_for(model: &str, extra: serde_json::Value) -> ServerConfig {
    let mut value = serde_json::json!({"model_path": model, "host": "127.0.0.1", "port": 8080});
    value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    serde_json::from_value(value).unwrap()
}

#[test]
fn last_used_records_config_and_per_model_options() {
    let dir = TempDir::new("last-used");
    let path = dir.path().join("presets.json");
    let a = config_for("a.gguf", serde_json::json!({"ctx_size": 8192}));
    let b = config_for("b.gguf", serde_json::json!({"threads": 4}));
    record_last_used_at(&path, &a, None).unwrap();
    record_last_used_at(&path, &b, Some("p1".into())).unwrap();
    let last = load_store_at(&path, true).unwrap().last_used.unwrap();
    assert_eq!(last.config.model_path, "b.gguf");
    assert_eq!(last.preset_id.as_deref(), Some("p1"));
    assert_eq!(last.per_model["a.gguf"].ctx_size, Some(8192));
    assert_eq!(last.per_model["b.gguf"].threads, Some(4));
}

#[test]
fn last_used_survives_preset_writes_clears_and_old_files() {
    let dir = TempDir::new("last-used-keep");
    let path = dir.path().join("presets.json");
    std::fs::write(&path, r#"{"presets":[],"default_id":null}"#).unwrap();
    assert!(load_store_at(&path, false).unwrap().last_used.is_none(), "an old file loads");
    record_last_used_at(&path, &config_for("a.gguf", serde_json::json!({})), Some("fixture".into())).unwrap();
    create_preset_at(|| Ok((path.clone(), true)), fixture("127.0.0.1"), false, |_| Ok(None)).unwrap();
    assert!(load_store_at(&path, false).unwrap().last_used.is_some(), "a preset create keeps it");
    clear_store_at(|| Ok((path.clone(), true))).unwrap();
    let store = load_store_at(&path, false).unwrap();
    assert!(store.presets.is_empty());
    let last = store.last_used.expect("Clear all presets keeps the record");
    assert_eq!(last.preset_id, None, "but forgets the cleared setup");
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test --locked last_used` in `desktop/src-tauri`
Expected: FAIL to compile, `record_last_used_at` and `clear_store_at` not found.

- [ ] **Step 3: Implement the types, `record_last_used_at`/`record_last_used`, `clear_store_at`, and the `start_server` change.** The sign-in launcher (`launcher.rs`) does not call it; check with `grep -n record_last_used src/launcher.rs` in `desktop/src-tauri` returning nothing. In SDD-02's contract table, change `start_server(config, confirmed?: bool)` to `start_server(config, confirmed?: bool, preset_id?: string)` and add "a successful desktop start records the last started configuration in the preset store (`last_used`)".

- [ ] **Step 4: Run the whole suite and the frontend build**

Run: `cargo test --locked` in `desktop/src-tauri`, then `npm run build` and `npm test` in `desktop`
Expected: all PASS. The golden `{"status":"started"}` test is unchanged.

- [ ] **Step 5: Commit**

```bash
git add desktop/src-tauri/src/commands/presets.rs desktop/src-tauri/src/commands/server.rs desktop/src/api/tauri.ts docs/sdd/SDD-02-herd-release-hardening.md
git commit -m "Record the last started configuration in the preset store"
```

### Task 6: Row state mapping

**Files:**

- Create: `desktop/src/lib/rowState.ts`
- Modify: `desktop/src/lib/launchPolicy.ts` (`markTone`)
- Test: `desktop/scripts/test-row-state.mjs` (the header under Frontend test files)

**Interfaces:**

- Consumes: `LaunchCheck`, `LaunchRecord` from `src/api/tauri.ts`.
- Produces:
  - `export const TRANSIENT_GIVE_UP_MS = 30000;`
  - `export const RESERVED_LIMITS = ["unmeasured", "reduced_context", "checking_files", "provider_failure", "setup"] as const;`
  - `export type RowKind = "checking" | "fits" | "tight" | "doesnt_fit" | "not_measured" | "cant_check" | "setup" | "no_info";`
  - `export interface CheckAnswer { check: LaunchCheck | null; error: string | null; revision: string; transientSince: number | null; checkedAt: number }`
  - `export interface RowView { kind: RowKind; text: string; context: number | null; rechecking: boolean; pending: boolean; checkedAt: number | null }`
  - `export function rowState(answer: CheckAnswer | null, opts: { checksLaunches: boolean; revision: string; now: number; pending?: boolean }): RowView`
  - `export function startEnabled(answer: CheckAnswer | null, opts: { checksLaunches: boolean; revision: string; now: number }): boolean`
  - `export function launchContext(launch: LaunchRecord | undefined): number | null` (the `--ctx-size` words of the record) and `export function contextOf(check: LaunchCheck): number | null` (`launchContext(check.launch)`, else the applied proposal with `field === "ctx_size"`).
  - In `launchPolicy.ts`: `export function markTone(d: Decision | null | undefined): "error" | "note"`, which is `"error"` only when `blocksStart(d)`.

Rules, in order:

1. Free Herd (`checksLaunches` false): no answer → `no_info`; `error`, or a finding with limit `setup` → `setup`; another refusal that is not transient → `doesnt_fit` with the first finding's text, else the headline; anything else → `no_info`.
2. No answer → `checking`.
3. `error` → `setup` with the error as text.
4. A finding with limit `setup` → `setup`, with that finding's text, else the headline.
5. `provider_failure` → `cant_check`.
6. `transient` with a `checking_files` finding → `checking` with the headline, at any age.
7. `transient` and `now - transientSince < TRANSIENT_GIVE_UP_MS` → `checking` with the headline; `transient` past that → `cant_check`.
8. Refuse with `unmeasured` → `not_measured`.
9. Other refuse → `doesnt_fit` with the first finding's text, else the headline.
10. `admit` or `admit_watched` with `reduced_context` → `tight`; `admit` or `admit_watched` → `fits`.

`rechecking` is `answer !== null && answer.revision !== opts.revision`; `pending` is `opts.pending ?? false`; `checkedAt` is `answer?.checkedAt ?? null`. `startEnabled` is true only for `fits`, `tight` or `no_info` with `rechecking` false, so a `setup` refusal disables Start in free Herd too.

`DecisionPanel` already prints no limit name (Task 1); the test below pins it for every reserved name.

- [ ] **Step 1: Write the failing tests**

```js
const { rowState, startEnabled, contextOf, RESERVED_LIMITS, TRANSIENT_GIVE_UP_MS } = await load("src/lib/rowState.ts");
const { markTone } = await load("src/lib/launchPolicy.ts");
const base = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const f = (limit, text = "t", field = "engine") => ({ field, value: null, provenance: null, limit, text });
const ans = (check, extra = {}) => ({ check, error: null, revision: "r1", transientSince: null, checkedAt: 500, ...extra });
const o = { checksLaunches: true, revision: "r1", now: 1000 };
const free = { ...o, checksLaunches: false };
const kindText = (v) => [v.kind, v.text];
// fits / tight / not measured / doesnt fit
assert.equal(rowState(ans(base), o).kind, "fits");
assert.equal(rowState(ans({ ...base, findings: [f("reduced_context", "why")] }), o).kind, "tight");
assert.equal(rowState(ans({ ...base, outcome: "admit_watched" }), o).kind, "fits");
assert.equal(rowState(ans({ ...base, outcome: "admit_watched", findings: [f("reduced_context", "why")] }), o).kind, "tight");
assert.equal(startEnabled(ans({ ...base, outcome: "admit_watched" }), o), true);
assert.equal(rowState(ans({ ...base, findings: [f("example_limit")] }), o).kind, "fits", "a provider's own limit name has no category");
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f("unmeasured")] }), o).kind, "not_measured");
assert.deepEqual(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f(null, "needs 6.0 GB more")] }), o).text, "needs 6.0 GB more");
// core categories: setup refusals and check errors are a setup problem
const port = { ...base, outcome: "refuse", headline: "Something else already uses this port, so Herd cannot start a server on it.", findings: [f("setup", "127.0.0.1:8080 is already in use", "port")] };
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f("provider_failure")] }), o).kind, "cant_check");
assert.deepEqual(kindText(rowState(ans(port), o)), ["setup", "127.0.0.1:8080 is already in use"]);
assert.equal(rowState(ans(null, { error: "Herd could not finish checking the engine, the key and the address in time." }), o).kind, "setup");
// transient: checking, then can't check after 30 s
const tr = ans({ ...base, outcome: "refuse", transient: true, headline: "still checking" }, { transientSince: 0 });
assert.equal(rowState(tr, { ...o, now: TRANSIENT_GIVE_UP_MS - 1 }).kind, "checking");
assert.equal(rowState(tr, { ...o, now: TRANSIENT_GIVE_UP_MS }).kind, "cant_check");
// checking files stays checking, with the progress, past the give-up
const files = ans({ ...base, outcome: "refuse", transient: true, headline: "Checking the model file: 7.4 of 18.6 GB", findings: [f("checking_files", "t", "model_path")] });
assert.deepEqual(kindText(rowState(files, { ...o, now: 10 * TRANSIENT_GIVE_UP_MS })), ["checking", "Checking the model file: 7.4 of 18.6 GB"]);
assert.equal(startEnabled(files, o), false);
// free Herd: no fit information, but a setup refusal or another refusal shows and disables Start
assert.equal(rowState(null, free).kind, "no_info");
assert.equal(startEnabled(null, free), true);
assert.equal(rowState(ans(base), free).kind, "no_info");
assert.deepEqual(kindText(rowState(ans(port), free)), ["setup", "127.0.0.1:8080 is already in use"]);
assert.equal(startEnabled(ans(port), free), false);
assert.equal(rowState(ans(null, { error: "e" }), free).kind, "setup");
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "Refused by machine policy." }), free).kind, "doesnt_fit");
// kept answer never enables Start
const kept = ans(base, { revision: "r0" });
assert.equal(rowState(kept, o).rechecking, true);
assert.equal(startEnabled(kept, o), false);
assert.equal(startEnabled(ans(base), o), true);
// a manual recheck is visible and every answer has a time
assert.equal(rowState(ans(base), { ...o, pending: true }).pending, true);
assert.equal(rowState(ans(base), o).checkedAt, 500);
// context from the launch record
assert.equal(contextOf({ ...base, launch: { args: [{ provenance: "settings", words: ["--ctx-size", "32768"], note: null }] } }), 32768);
assert.equal(contextOf({ ...base, applied: [{ field: "ctx_size", values: ["8192"] }] }), 8192);
// tone: rose only for a refusal that is not transient
assert.equal(markTone({ ...base, findings: [f("reduced_context", "t", "ctx_size")] }), "note");
assert.equal(markTone({ ...base, outcome: "refuse" }), "error");
assert.equal(markTone({ ...base, outcome: "refuse", transient: true }), "note");
assert.deepEqual([...RESERVED_LIMITS], ["unmeasured", "reduced_context", "checking_files", "provider_failure", "setup"]);
// DecisionPanel prints no limit name
const { DecisionPanel } = await load("src/components/DecisionPanel.tsx");
for (const name of [...RESERVED_LIMITS, "example_limit"]) {
  const html = renderToStaticMarkup(createElement(DecisionPanel, { decision: { ...base, outcome: "refuse", headline: "h", findings: [f(name, "words")] } }));
  assert.match(html, /words/);
  assert.doesNotMatch(html, new RegExp(name), name);
}
console.log("row state: ok");
```

- [ ] **Step 2: Run to verify it fails**

Run: `node scripts/test-row-state.mjs` in `desktop`
Expected: FAIL, cannot resolve `src/lib/rowState.ts`.

- [ ] **Step 3: Implement `rowState.ts` and `markTone`** following the rules above.

- [ ] **Step 4: Run to verify it passes**

Run: `node scripts/test-row-state.mjs`, then `npm test` and `npm run build`
Expected: `row state: ok`, all test scripts pass and the build succeeds.

- [ ] **Step 5: Commit**

```bash
git add desktop/src/lib/rowState.ts desktop/src/lib/launchPolicy.ts desktop/scripts/test-row-state.mjs
git commit -m "Map launch check answers to Home row states"
```

### Task 7: Background check queue

**Files:**

- Create: `desktop/src/lib/checkQueue.ts`
- Test: `desktop/scripts/test-check-queue.mjs`

**Interfaces:**

- Consumes: `CheckAnswer` from Task 6; `checkKey` and `CheckTimers`/`BROWSER_TIMERS` from `src/lib/launchCheck.ts` (the form part only: call `checkKey(config, "", replacingCurrent)`, so an answer to a replacing check is kept apart from a plain one).
- Produces:
  - `export const RECHECK_TRANSIENT_MS = 2000;`
  - `export interface QueueApi { check(config: ServerConfig, replacingCurrent: boolean): Promise<LaunchCheck> }`
  - `export interface CheckQueue { setConfigs(entries: { id: string; config: ServerConfig }[]): void; setRevision(revision: string, replacingCurrent: boolean): void; recheck(id: string): void; hold(held: boolean): void; idle(): Promise<void>; answer(id: string): CheckAnswer | null; pending(id: string): boolean; subscribe(listener: () => void): () => void; stop(): void }`
  - `export function createCheckQueue(api: QueueApi, now: () => number, priority?: string, timers: CheckTimers = BROWSER_TIMERS): CheckQueue`; `priority` is the id checked first (the top card).

Behavior: one `api.check` in flight. `setConfigs` drops entries whose id is gone (their in-flight answer is discarded when it returns) and queues new or changed entries; an entry whose form key changed loses its answer (shows Checking). `setRevision` with a new revision queues every entry again but keeps answers, so rows show them as rechecking; a change of `replacingCurrent` changes every form key, so every entry shows Checking and is checked again. `recheck(id)` queues that entry first and marks it `pending` until its answer arrives; the old answer stays. `hold(true)` starts no new check until `hold(false)`; the check in flight finishes. `idle()` resolves once no check is in flight (at once when none is), so a Start awaits it after `hold(true)` and Home never has two `check_launch` calls in flight. An answer is stored with the revision it was asked under and `checkedAt = now()`; a rejected promise stores `error: e instanceof Error ? e.message : "Herd could not check this launch."`. A transient answer with a `checking_files` finding stores `transientSince: null`; another transient answer keeps the `transientSince` of the previous answer for the same form key when that answer was transient with a `transientSince`, else `now()` (so an admit, or a `checking_files` answer, in between starts the 30 s again). Every transient entry is queued again after `RECHECK_TRANSIENT_MS`.

- [ ] **Step 1: Write the failing tests** with a controllable fake api:

```js
const { createCheckQueue, RECHECK_TRANSIENT_MS } = await load("src/lib/checkQueue.ts");
const base = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const cfg = (model) => ({ model_path: model, host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} });
function harness(priority) {
  const calls = [], timers = [];
  let t = 0;
  const api = { check: (config, replacingCurrent) => new Promise((resolve, reject) => calls.push({ config, replacingCurrent, resolve, reject })) };
  const q = createCheckQueue(api, () => t, priority, { set: (run, ms) => { timers.push({ run, ms }); return timers.length; }, clear() {} });
  const settle = () => new Promise((r) => setImmediate(r));
  return { q, calls, timers, settle, at: (ms) => { t = ms; }, fire: () => timers.splice(0).forEach(({ run }) => run()) };
}
const entries = (...ids) => ids.map((id) => ({ id, config: cfg(`/m/${id}.gguf`) }));
// one check at a time
{ const h = harness(); h.q.setConfigs(entries("A", "B", "C"));
  assert.equal(h.calls.length, 1); h.calls[0].resolve(base); await h.settle(); assert.equal(h.calls.length, 2); }
// priority first
{ const h = harness("top"); h.q.setConfigs([...entries("A"), { id: "top", config: cfg("/m/top.gguf") }]);
  assert.equal(h.calls[0].config.model_path, "/m/top.gguf"); }
// setConfigs drops removed and queues added
{ const h = harness(); h.q.setConfigs(entries("B")); const seen = []; h.q.subscribe(() => seen.push(h.q.answer("B")));
  h.q.setConfigs(entries("D")); h.calls[0].resolve(base); await h.settle();
  assert.equal(h.q.answer("B"), null); assert.ok(seen.every((a) => a === null));
  assert.equal(h.calls.at(-1).config.model_path, "/m/D.gguf"); }
// revision keeps answers
{ const h = harness(); h.q.setRevision("r1", false); h.q.setConfigs(entries("A")); h.calls[0].resolve(base); await h.settle();
  h.q.setRevision("r2", false); assert.equal(h.q.answer("A").revision, "r1");
  h.calls[1].resolve(base); await h.settle(); assert.equal(h.q.answer("A").revision, "r2"); }
// a replacing check is a different answer
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].resolve(base); await h.settle();
  h.q.setRevision("r2", true); assert.equal(h.q.answer("A"), null, "a preview answer is kept apart");
  assert.equal(h.calls[1].replacingCurrent, true); }
// errors are stored, without String(e)
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].reject(new Error("check failed")); await h.settle();
  assert.equal(h.q.answer("A").error, "check failed"); }
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].reject({ code: 1 }); await h.settle();
  assert.equal(h.q.answer("A").error, "Herd could not check this launch."); }
// transient keeps its first time and is checked again after 2 s
{ const h = harness(); h.q.setConfigs(entries("A")); const tr = { ...base, outcome: "refuse", transient: true, headline: "h" };
  h.at(100); h.calls[0].resolve(tr); await h.settle(); assert.equal(h.timers[0].ms, RECHECK_TRANSIENT_MS);
  h.at(2100); h.fire(); h.calls[1].resolve(tr); await h.settle(); assert.equal(h.q.answer("A").transientSince, 100); }
// checking files resets the give-up clock
{ const h = harness(); h.q.setConfigs(entries("A"));
  const files = { ...base, outcome: "refuse", transient: true, headline: "Checking the model file", findings: [{ field: "model_path", value: null, provenance: null, limit: "checking_files", text: "t" }] };
  const tr = { ...base, outcome: "refuse", transient: true, headline: "h" };
  h.at(100); h.calls[0].resolve(tr); await h.settle();
  h.at(2100); h.fire(); h.calls[1].resolve(files); await h.settle(); assert.equal(h.q.answer("A").transientSince, null);
  h.at(90000); h.fire(); h.calls[2].resolve(tr); await h.settle(); assert.equal(h.q.answer("A").transientSince, 90000, "the 30 s start again"); }
// an admit in between also starts the 30 s again
{ const h = harness(); h.q.setConfigs(entries("A")); const tr = { ...base, outcome: "refuse", transient: true, headline: "h" };
  h.at(100); h.calls[0].resolve(tr); await h.settle();
  h.at(2100); h.fire(); h.calls[1].resolve(base); await h.settle();
  h.q.recheck("A"); h.at(5000); h.calls[2].resolve(tr); await h.settle(); assert.equal(h.q.answer("A").transientSince, 5000); }
// idle waits for the check in flight
{ const h = harness(); h.q.setConfigs(entries("A")); h.q.hold(true); let idle = false; const done = h.q.idle().then(() => { idle = true; });
  await h.settle(); assert.equal(idle, false, "a check is still in flight");
  h.calls[0].resolve(base); await done; assert.equal(h.calls.length, 1, "held: nothing new starts");
  let now = false; await h.q.idle().then(() => { now = true; }); assert.equal(now, true); }
// recheck marks pending and keeps the answer; answers carry checkedAt
{ const h = harness(); h.q.setConfigs(entries("A")); h.at(10); h.calls[0].resolve(base); await h.settle();
  assert.equal(h.q.answer("A").checkedAt, 10);
  h.q.recheck("A"); assert.equal(h.q.pending("A"), true); assert.equal(h.q.answer("A").checkedAt, 10);
  h.at(20); h.calls[1].resolve(base); await h.settle(); assert.equal(h.q.pending("A"), false); assert.equal(h.q.answer("A").checkedAt, 20); }
// a held queue starts nothing
{ const h = harness(); h.q.hold(true); h.q.setConfigs(entries("A")); assert.equal(h.calls.length, 0);
  h.q.hold(false); assert.equal(h.calls.length, 1); }
console.log("check queue: ok");
```

- [ ] **Step 2: Run to verify it fails**

Run: `node scripts/test-check-queue.mjs` in `desktop`
Expected: FAIL, cannot resolve `src/lib/checkQueue.ts`.

- [ ] **Step 3: Implement `checkQueue.ts`.** The retry timer for transient entries uses the injected timer pair, so tests can fire it.

- [ ] **Step 4: Run to verify it passes**

Run: `node scripts/test-check-queue.mjs`, then `npm test` and `npm run build`
Expected: `check queue: ok`, all test scripts pass and the build succeeds.

- [ ] **Step 5: Commit**

```bash
git add desktop/src/lib/checkQueue.ts desktop/scripts/test-check-queue.mjs
git commit -m "Check Home rows one launch at a time with kept answers"
```

### Task 8: Rows, the top card and setup badges

**Files:**

- Create: `desktop/src/lib/homeModel.ts`
- Modify: `desktop/src/api/tauri.ts` (`ControlDescriptor.badge?: boolean`)
- Modify: `desktop/src/lib/extensionControls.ts` (`badgeLabel`)
- Modify: `desktop/scripts/test-extension-controls.mjs`
- Test: `desktop/scripts/test-home-model.mjs`

**Interfaces:**

- Consumes: `LocalModel`, `Preset`, `PresetStore`, `LastUsed`, `ServerConfig`, `ServerState`, `ServerStatus`, `SignInServer` (Task 4), `ControlGroup` from `src/api/tauri.ts`; `presetConfig` from `src/lib/launchPolicy.ts`; `serverDisplay` from `src/store/appStore.ts`.
- Produces:
  - `export interface HomeRow { id: string; kind: "model" | "setup"; model: LocalModel; preset: Preset | null; config: ServerConfig; isDefault: boolean }` with ids `model:<path>` and `setup:<preset id>`.
  - `export function homeRows(models: LocalModel[], store: PresetStore, defaults: { host: string; port: number }): HomeRow[]`: each complete model (no `incomplete`), then its setups (presets whose `model_path` equals it) sorted by name; a model row's config is the model with `store.last_used.per_model[path]` options, else blank options; presets whose model is missing are listed last under a synthetic row named by their path with `incomplete: "model file not found"`.
  - `export type TopCard = { kind: "running"; owner: "managed" | "sign_in" | "autostart" | "external"; rowId: string | null } | { kind: "config"; rowId: string; config: ServerConfig; label: "Last used" | "Sign-in default" | "Selected"; setupName: string | null } | { kind: "empty" }`
  - `export function topCard(rows: HomeRow[], store: PresetStore, server: ServerState, status: ServerStatus | null, selected: string | null, signIn: SignInServer | null = null): TopCard`, in this order: (1) a `selected` row that is not the running server's row → `config` with label "Selected" (while a server runs this is the switch candidate; the running server stays shown on the card, Task 11); (2) `serverDisplay(server, status)` other than `"stopped"`, or `signIn` set → `running`. Its owner is `managed` for Herd's own phases; else `sign_in` when `signIn` is set (Herd recognised the sign-in task's server, Task 4), with `rowId` `setup:<signIn.preset_id>` when that row is listed; else `autostart` when the status names the auto-start job but Home cannot switch from it (Linux today); else `external`. For `managed`, `autostart` and `external`, `rowId` is the row whose config matches the running config, if any (null when no row matches). Once a switch from the sign-in task's server has started Herd's own server, the slot holds it and the owner is `managed`. (3) else `last_used` if its model is in `rows` (its `setupName` only when `preset_id` names a listed preset); else the default preset's row ("Sign-in default"); else the first model row (label "Selected"); else `empty`.
  - `export function slotHasServer(server: ServerState): boolean` is `server.phase !== "stopped"`: whether Herd's own slot holds a server.
  - `export function switchTarget(server: ServerState, signIn: SignInServer | null): "managed" | "sign_in" | null`: `managed` while `slotHasServer(server)`, else `sign_in` when `signIn` is set, else null. Checks replace a server, rows read "if you switch", and Start is the switch flow only while it is not null.
  - `export function setupBadges(rows: HomeRow[], groups: ControlGroup[]): Record<string, string>`: setup rows only, leaving out rows with no label.
  - In `extensionControls.ts`: `export function badgeLabel(groups: ControlGroup[], values: ExtensionValues | undefined): string | null`. It uses the first control with `badge === true` in group order, then catalog order; a non-Choice gives null. The label is the option matching the stored value if one is set, else the option matching a string `default`, else null. A stored value no option has gives null: it never shows the raw value and never falls back to the default.

- [ ] **Step 1: Write the failing tests.** In `test-home-model.mjs`:

```js
const { homeRows, topCard, slotHasServer, switchTarget, setupBadges } = await load("src/lib/homeModel.ts");
const gb = 1024 ** 3;
const model = (name, extra = {}) => ({ name, path: `/m/${name}`, size_bytes: 5 * gb, context_length: null, incomplete: null, ...extra });
const preset = (id, name, model_path, extra = {}) => ({ id, name, model_path, host: "127.0.0.1", port: 8080, created_at: 1, extensions: {}, ...extra });
const models = [model("a.gguf"), model("b.gguf"), model("c.gguf", { incomplete: "missing shard 2 of 3" })];
const store = { presets: [preset("p2", "Zeta", "/m/a.gguf"), preset("p1", "Alpha", "/m/a.gguf"), preset("p3", "Gone", "/m/x.gguf")], default_id: "p1",
  last_used: { config: { model_path: "/m/b.gguf", host: "127.0.0.1", port: 8080 }, preset_id: null, per_model: { "/m/a.gguf": { ctx_size: 8192, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} } } } };
const defaults = { host: "127.0.0.1", port: 8080 };
const stopped = { id: 0, phase: "stopped", config: null, pid: null };
const rows = homeRows(models, store, defaults);
// rows group setups under their model
assert.deepEqual(rows.map((r) => r.id), ["model:/m/a.gguf", "setup:p1", "setup:p2", "model:/m/b.gguf", "model:/m/x.gguf", "setup:p3"]);
assert.deepEqual(rows.filter((r) => r.isDefault).map((r) => r.id), ["setup:p1"]);
// model row uses its last options
assert.equal(rows[0].config.ctx_size, 8192);
assert.equal(rows[3].config.ctx_size, null);
// running server owns the top card
assert.deepEqual(topCard(rows, store, { ...stopped, id: 3, phase: "ready", config: rows[3].config }, null, null), { kind: "running", owner: "managed", rowId: "model:/m/b.gguf" });
const ready = { ...stopped, id: 3, phase: "ready", config: rows[3].config };
assert.equal(topCard(rows, store, ready, null, "setup:p2").kind, "config", "a selection while Herd's own server runs is a switch candidate");
assert.deepEqual([topCard(rows, store, ready, null, "setup:p2").rowId, topCard(rows, store, ready, null, "setup:p2").label], ["setup:p2", "Selected"]);
assert.equal(topCard(rows, store, ready, null, "model:/m/b.gguf").kind, "running", "selecting the running row shows the running card");
const jobStatus = { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: { label: "sign-in", preset_name: null } };
assert.equal(topCard(rows, store, stopped, jobStatus, null).owner, "autostart", "an auto-start job Home cannot switch from");
assert.equal(topCard(rows, store, stopped, { ...jobStatus, autostart: null }, null).owner, "external");
// the sign-in task's server, recognised: it owns the card from its bound setup's row, and a selection is a switch candidate
const signIn = { endpoint: "127.0.0.1:8080", preset_id: "p1", since: "7" };
assert.deepEqual(topCard(rows, store, stopped, { ...jobStatus, autostart: null }, null, signIn), { kind: "running", owner: "sign_in", rowId: "setup:p1" });
assert.deepEqual(topCard(rows, store, stopped, null, null, signIn), { kind: "running", owner: "sign_in", rowId: "setup:p1" }, "before the status poll catches up");
assert.equal(topCard(rows, store, stopped, null, "model:/m/b.gguf", signIn).kind, "config");
assert.equal(topCard(rows, store, stopped, null, "setup:p1", signIn).kind, "running", "selecting the sign-in server's row shows the running card");
assert.equal(topCard(rows, store, ready, null, null, signIn).owner, "managed", "after a switch Herd's own server owns the card");
// only a switch target makes rows previews
assert.equal(slotHasServer(stopped), false, "the sign-in task's server is not in the slot");
assert.equal(slotHasServer({ ...stopped, phase: "starting" }), true);
assert.equal(switchTarget(stopped, null), null, "an external server or an auto-start job Home cannot switch from");
assert.equal(switchTarget(stopped, signIn), "sign_in");
assert.equal(switchTarget({ ...stopped, phase: "starting" }, signIn), "managed", "Herd's own slot server comes first");
// last used, then selection
assert.equal(topCard(rows, store, stopped, null, null).rowId, "model:/m/b.gguf");
assert.equal(topCard(rows, store, stopped, null, "setup:p2").rowId, "setup:p2", "selection wins over last used");
// a setup id that names no preset is ignored
assert.equal(topCard(rows, { ...store, last_used: { ...store.last_used, preset_id: "deleted" } }, stopped, null, null).setupName, null);
// missing last-used model falls back
const lost = { ...store, last_used: { ...store.last_used, config: { ...store.last_used.config, model_path: "/m/gone.gguf" } } };
assert.deepEqual([topCard(rows, lost, stopped, null, null).rowId, topCard(rows, lost, stopped, null, null).label], ["setup:p1", "Sign-in default"]);
assert.deepEqual([topCard(rows, { ...lost, default_id: null }, stopped, null, null).rowId, topCard(rows, { ...lost, default_id: null }, stopped, null, null).label], ["model:/m/a.gguf", "Selected"]);
assert.deepEqual(topCard([], { presets: [], default_id: null }, stopped, null, null), { kind: "empty" });
// setup rows carry their badge
const groups = [{ extension_id: "example.policy", problem: null, controls: [{ key: "flavor", label: "Flavor", help: "", kind: { type: "choice", options: [{ value: "plain", label: "Plain" }, { value: "bold", label: "Bold" }] }, default: "plain", restart: "needs_restart", provenance: null, badge: true }] }];
const badgeRows = [
  { id: "model:a.gguf", kind: "model", config: { extensions: { "example.policy": { flavor: "bold" } } } },
  { id: "setup:p1", kind: "setup", config: { extensions: { "example.policy": { flavor: "bold" } } } },
  { id: "setup:p2", kind: "setup", config: { extensions: {} } },
];
assert.deepEqual(setupBadges(badgeRows, groups), { "setup:p1": "Bold", "setup:p2": "Plain" });
assert.deepEqual(setupBadges(badgeRows, []), {}, "free Herd: no badge");
console.log("home model: ok");
```

Add `badgeLabel` to the existing destructuring of `src/lib/extensionControls.ts` in `test-extension-controls.mjs`, then:

```js
const flavor = (extra = {}) => ({ key: "flavor", label: "Flavor", help: "", kind: { type: "choice", options: [{ value: "plain", label: "Plain" }, { value: "bold", label: "Bold" }] }, default: null, restart: "needs_restart", provenance: null, ...extra });
const badgeGroups = (extra) => [{ extension_id: "example.policy", problem: null, controls: [flavor(extra)] }];
const bold = { "example.policy": { flavor: "bold" } };
assert.equal(badgeLabel([], bold), null, "free Herd shows no badge");
assert.equal(badgeLabel(badgeGroups({}), bold), null, "a choice without the flag is no badge");
assert.equal(badgeLabel(badgeGroups({ badge: true }), bold), "Bold");
assert.equal(badgeLabel(badgeGroups({ badge: true, default: "plain" }), {}), "Plain", "unset shows the default's label");
assert.equal(badgeLabel(badgeGroups({ badge: true }), {}), null, "no value and no default: no badge");
assert.equal(badgeLabel(badgeGroups({ badge: true, default: "plain" }), { "example.policy": { flavor: "gone" } }), null, "an unknown stored value shows nothing");
const two = [...badgeGroups({ badge: true }), { extension_id: "example.other", problem: null, controls: [flavor({ badge: true, default: "plain" })] }];
assert.equal(badgeLabel(two, { ...bold, "example.other": {} }), "Bold", "the first badge control wins");
```

- [ ] **Step 2: Run to verify they fail**

Run: `node scripts/test-home-model.mjs` and `node scripts/test-extension-controls.mjs` in `desktop`
Expected: FAIL, cannot resolve `src/lib/homeModel.ts`, and `badgeLabel` is not a function.

- [ ] **Step 3: Implement `homeModel.ts`, `badgeLabel` and the `badge` field.** `topCard` uses `serverDisplay` from the store, so the sign-in task's and external servers count as running.

- [ ] **Step 4: Run to verify they pass**

Run: `node scripts/test-home-model.mjs`, `node scripts/test-extension-controls.mjs`, `npm run build`
Expected: `home model: ok`, the extension controls test passes, and the build succeeds.

- [ ] **Step 5: Commit**

```bash
git add desktop/src/lib/homeModel.ts desktop/src/api/tauri.ts desktop/src/lib/extensionControls.ts desktop/scripts/test-home-model.mjs desktop/scripts/test-extension-controls.mjs
git commit -m "Build Home rows, choose the top card and read setup badges"
```

### Task 9: Download panel and hardware line as components

**Files:**

- Create: `desktop/src/components/DownloadPanel.tsx` (moved from `pages/Models.tsx`: the download form, quant picker, custom repo, the all-quants confirmation, progress, result and dismiss)
- Create: `desktop/src/lib/format.ts` (`formatBytes`, moved from `pages/Models.tsx`, where model rows also use it)
- Create: `desktop/src/components/HardwareLine.tsx`
- Modify: `desktop/src/pages/Models.tsx` (uses the moved component and function until Task 13 deletes it)
- Modify: `desktop/scripts/test-download-feedback.mjs` (parse the new files)
- Test: `desktop/scripts/test-hardware-line.mjs`

**Interfaces:**

- Produces: `export function DownloadPanel(props: { onClose: () => void }): JSX.Element` (reads and writes the download state in the store exactly as Models does today); `export function formatBytes(bytes: number): string`; `export const HARDWARE_POLL_MS = 5000;` (moved from `pages/Dashboard.tsx`, where it is a local constant); `export function hardwareLine(hw: HardwareInfo | null): string` and `export function HardwareLine(): JSX.Element` (polls every `HARDWARE_POLL_MS`, as Dashboard does; the recheck hook's own 15 s hardware read stays separate).
- `hardwareLine` format: per GPU with known memory `GPU <index> <free>/<total> GB free`, joined by ` · `, then `RAM <free>/<total> GB free`; numbers with one decimal from bytes / 1024³ for GPUs and `free_memory_gb` and `total_memory_gb` for RAM; null hardware → `"Reading hardware…"`.
- The moved download result text no longer names the Server page: the sentence "Select the installed model below, then start its server from the Server page." becomes "Select the installed model under Your models, then click Start server." The assertion `/Select the installed model/` in `test-download-feedback.mjs` stays.

- [ ] **Step 1: Write the failing test** `test-hardware-line.mjs` (the header under Frontend test files), with RAM from `total_memory_gb` and `free_memory_gb`:

```js
const { hardwareLine } = await load("src/components/HardwareLine.tsx");
const gib = 1024 ** 3;
const gpu = (index, total, free) => ({ index, name: `GPU ${index}`, uuid: "", pci_bus_id: "", driver_version: "", memory_total_bytes: total, memory_used_bytes: null, memory_free_bytes: free, compute_capability: null });
const hw = (gpus) => ({ gpus, total_memory_gb: 64, used_memory_gb: 23, free_memory_gb: 41 });
assert.equal(hardwareLine(hw([gpu(0, 16 * gib, 8 * gib), gpu(1, 24 * gib, 21.25 * gib)])), "GPU 0 8.0/16.0 GB free · GPU 1 21.3/24.0 GB free · RAM 41.0/64.0 GB free");
assert.equal(hardwareLine(hw([gpu(0, null, null), gpu(1, 24 * gib, 21.25 * gib)])), "GPU 1 21.3/24.0 GB free · RAM 41.0/64.0 GB free", "a GPU with unknown memory is left out");
assert.equal(hardwareLine(null), "Reading hardware…");
console.log("hardware line: ok");
```
- [ ] **Step 2: Run it to verify it fails.** `node scripts/test-hardware-line.mjs` → FAIL (module missing).
- [ ] **Step 3: Implement `HardwareLine.tsx` and `format.ts`, and move the download UI into `DownloadPanel.tsx`** without behavior changes. In `test-download-feedback.mjs`, parse `../src/components/DownloadPanel.tsx` instead of `Models.tsx` for the named initializers and the `confirmationRevision.current += 1` effect, and `../src/lib/format.ts` for the `formatBytes` function:

```js
const panel = ts.createSourceFile("DownloadPanel.tsx", read("../src/components/DownloadPanel.tsx"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const format = ts.createSourceFile("format.ts", read("../src/lib/format.ts"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
const initializer = (name) => find(panel, (node) => ts.isVariableDeclaration(node) && node.name.getText(panel) === name).initializer.getText(panel);
const confirmEffect = find(panel, (node) => ts.isCallExpression(node) && node.expression.getText(panel) === "useEffect" && node.arguments[0]?.getText(panel).includes("confirmationRevision.current += 1"));
const confirmDependencies = confirmEffect.arguments[1].elements.map((node) => node.getText(panel));
const bytesFunction = find(format, (node) => ts.isFunctionDeclaration(node) && node.name?.text === "formatBytes").getText(format);
```

  and add `assert.doesNotMatch(read("../src/components/DownloadPanel.tsx"), /Server page/);`.
- [ ] **Step 4: Run** `npm test` and `npm run build` in `desktop`. Expected: all test scripts pass and the build succeeds.
- [ ] **Step 5: Commit**

```bash
git add desktop/src/components/DownloadPanel.tsx desktop/src/components/HardwareLine.tsx desktop/src/lib/format.ts desktop/src/pages/Models.tsx desktop/scripts/test-download-feedback.mjs desktop/scripts/test-hardware-line.mjs
git commit -m "Extract the download panel and add the hardware line"
```

### Task 10: Server log buffer, panel and pop-out window

**Files:**

- Create: `desktop/src-tauri/src/commands/server_log.rs` (buffer, commands, window)
- Modify: `desktop/src-tauri/src/commands/mod.rs` (`pub mod server_log;`)
- Modify: `desktop/src-tauri/src/commands/server.rs` (both direct `server://log` emits, including `emit_server_log` and its callers, go through `server_log::push`; Herd's lifecycle lines are written here)
- Modify: `desktop/src-tauri/src/state.rs` (`AppState.log: Arc<server_log::LogBuffer>`, `AppState.log_window_size`), `desktop/src-tauri/src/lib.rs` (register commands)
- Modify: `desktop/src-tauri/capabilities/default.json` (`"windows": ["main", "log"]`)
- Create: `desktop/src/lib/logClass.ts` (`classifyLine`, `LEVEL_STYLES` and their patterns, moved from `pages/Server.tsx`, which imports them until Task 13)
- Modify: `desktop/src/api/tauri.ts` (`api.serverLog`, `api.clearServerLog`, `api.openLogWindow`, `events.onLogCleared`), `desktop/src/App.tsx` (load the backlog after the `getServerState` resync with `loadLogBacklog`; subscribe `events.onLogCleared(() => clearLogs())`; no `[herd]` lines made here any more). The store stays free of IPC: `appStore.ts` imports `../api/tauri` only as types, and three tests load it by transpiling it alone, so `clearLogs` stays a local action and the backend call lives in `LogPanel`
- Create: `desktop/src/lib/serverLog.ts` (`loadLogBacklog`)
- Create: `desktop/src/components/LogPanel.tsx`, `desktop/src/pages/LogWindow.tsx`
- Modify: `desktop/src/main.tsx` (render `LogWindow` when `location.search` has `view=log`)
- Modify: `docs/sdd/SDD-02-herd-release-hardening.md` (the "Added for Home" row Task 4 added)
- Test: Rust tests in `server_log.rs`; `desktop/scripts/test-log-panel.mjs`

**Interfaces:**

- Produces (Rust):
  - `pub const LOG_CAPACITY: usize = 500;`
  - `#[derive(Default)] pub struct LogBuffer` (a `std::sync::Mutex<VecDeque<LogEvent>>`) with `pub fn push(&self, e: LogEvent)`, `pub fn snapshot(&self) -> Vec<LogEvent>`, `pub fn clear(&self)`.
  - `pub(crate) fn push(app: &AppHandle, e: LogEvent)`: records in `AppState.log`, then emits `server://log`, replacing the direct emits.
  - `pub(crate) fn herd_event(id: Option<u64>, message: &str) -> LogEvent`: a `stdout` line `[herd] <message>`. `server.rs` pushes one where it emits `server://started` ("server process started"), `server://ready` ("server ready"), `server://stopping` (the stop error or "stopping server") and `server://exited` ("server process <message>", then "stopped by Herd: <headline>" or "stopped by a launch policy extension: <headline>" when a stop reason is recorded), the lines `App.tsx` makes today.
  - Commands: `server_log() -> Vec<LogEvent>`; `clear_server_log()` clears and emits `server://log-cleared` (no payload); `open_log_window()` focuses the window labelled `log` if it exists, else builds it with `WebviewWindowBuilder` at `index.html?view=log`, title "Herd — Server log", size `log_window_size(remembered)`, min 480×320, native decorations; on its close, the window's inner size is stored in `AppState.log_window_size` for the rest of the run.
  - `pub(crate) fn log_window_size(remembered: Option<(f64, f64)>) -> (f64, f64)`: the remembered size, else 900×600.
- Produces (TS): `api.serverLog(): Promise<LogEvent[]>`, `api.clearServerLog(): Promise<void>`, `api.openLogWindow(): Promise<void>`, `events.onLogCleared(handler): Promise<UnlistenFn>`; `export function classifyLine(message: string, engine: PlatformInfo["engine"] | undefined): LogLevel` and `LEVEL_STYLES`; `export function LogPanel(props: { collapsed: boolean; onToggle(): void; onPopOut?: () => void; autostart: boolean }): JSX.Element` (reads `logs` from the store; follows the bottom unless scrolled up; while `autostart` is true it shows the sign-in task's log, read with `api.readAutostartLog()` every 2 s, as the Server page does today); `export function LogWindow(): JSX.Element` (full-window `LogPanel` without the pop-out button); `export function panelOpen(server: ServerState, lines: number, userCollapsed: boolean | null): boolean` (a user toggle wins; otherwise open while starting or running, or when lines exist after a stop or failure; closed with no lines).
- `export async function loadLogBacklog(api: { serverLog(): Promise<LogEvent[]> }, append: (line: LogLine) => void, now: () => number = Date.now): Promise<void>` in `lib/serverLog.ts`: each event becomes a `LogLine` exactly as `App.tsx`'s `server://log` handler builds one (`server_id: evt.id ?? undefined`). `LogPanel`'s **Clear** calls `api.clearServerLog()`; the backend's `server://log-cleared` then reaches every window, whose `App.tsx` (or `LogWindow`) calls the store's local `clearLogs()`.
- The backlog is loaded after `App.tsx` has applied `getServerState`, so `appendLog`'s `server_id` filter keeps the current server's lines.

- [ ] **Step 1: Write the failing Rust tests** in `server_log.rs`:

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

#[test]
fn herd_lines_are_marked_and_the_window_size_is_remembered() {
    let line = herd_event(Some(2), "server ready");
    assert_eq!((line.id, line.stream.as_str(), line.message.as_str()), (Some(2), "stdout", "[herd] server ready"));
    assert_eq!(log_window_size(None), (900.0, 600.0));
    assert_eq!(log_window_size(Some((1200.0, 500.0))), (1200.0, 500.0));
}
```

- [ ] **Step 2: Run them to verify they fail.** `cargo test --locked server_log` in `desktop/src-tauri` gives FAIL (module missing).
- [ ] **Step 3: Implement `server_log.rs`, route every emit site through `push`, and write the lifecycle lines in the backend.** `grep -n '"server://log"' src/commands/server.rs` in `desktop/src-tauri` must then find no direct `app.emit`.
- [ ] **Step 4: Write the failing frontend test** `test-log-panel.mjs` (the header under Frontend test files):

```js
const { panelOpen, LogPanel } = await load("src/components/LogPanel.tsx");
const { LogWindow } = await load("src/pages/LogWindow.tsx");
const { classifyLine } = await load("src/lib/logClass.ts");
const { loadLogBacklog } = await load("src/lib/serverLog.ts");
const { useAppStore } = await load("src/store/appStore.ts");
const server = (phase) => ({ id: 2, phase, config: null, pid: null });
// the panel opens while a server starts or runs, keeps lines after a stop, and a user collapse wins
assert.equal(panelOpen(server("starting"), 0, null), true);
assert.equal(panelOpen(server("ready"), 0, null), true);
assert.equal(panelOpen(server("stopped"), 3, null), true);
assert.equal(panelOpen(server("stopped"), 0, null), false);
assert.equal(panelOpen(server("ready"), 3, false), false);
// the backlog loads into the store
useAppStore.getState().clearLogs();
const append = useAppStore.getState().appendLog;
await loadLogBacklog({ serverLog: async () => [{ id: null, stream: "stdout", message: "[herd] server ready" }, { id: null, stream: "stderr", message: "E failed" }] }, append, () => 7);
assert.equal(useAppStore.getState().logs.length, 2);
assert.equal(useAppStore.getState().logs[0].ts, 7);
// a cleared log empties the store, and App.tsx wires the event to it
useAppStore.getState().clearLogs();
assert.equal(useAppStore.getState().logs.length, 0);
assert.match(read("../src/App.tsx"), /onLogCleared\(\s*\(\)\s*=>\s*clearLogs\(\)/);
assert.match(read("../src/App.tsx"), /loadLogBacklog\(/);
assert.match(read("../src/components/LogPanel.tsx"), /api\.clearServerLog\(/, "Clear clears the backend buffer");
// markup
const panel = renderToStaticMarkup(createElement(LogPanel, { collapsed: false, onToggle() {}, onPopOut() {}, autostart: false }));
for (const text of [/Server log/, /Clear/, /Pop out/]) assert.match(panel, text);
assert.doesNotMatch(renderToStaticMarkup(createElement(LogWindow)), /Pop out/);
// classification stays content-based
assert.equal(classifyLine("[herd] server ready", "llamacpp"), "ok");
assert.equal(classifyLine("E failed to load model", "llamacpp"), "error");
assert.doesNotMatch(read("../src/App.tsx"), /\[herd\]/, "lifecycle lines come from the backend");
assert.match(read("../src/components/LogPanel.tsx"), /readAutostartLog/);
console.log("log panel: ok");
```

- [ ] **Step 5: Run it to verify it fails.** `node scripts/test-log-panel.mjs` fails.
- [ ] **Step 6: Implement the API wrappers, `loadLogBacklog`, the `App.tsx` wiring, `logClass.ts`, `LogPanel`, `LogWindow` and the `main.tsx` switch.** Keep content-based classification as the current Server page log does. In SDD-02, leave the "Unchanged" row and its counts as they are, and add to the "Added for Home" row (Task 4): commands `server_log`, `clear_server_log`, `open_log_window`; event `server://log-cleared`.
- [ ] **Step 7: Run** `cargo test --locked` in `desktop/src-tauri`, and `npm test` and `npm run build` in `desktop`. All pass.
- [ ] **Step 8: Commit**

```bash
git add desktop/src-tauri desktop/src desktop/scripts/test-log-panel.mjs docs/sdd/SDD-02-herd-release-hardening.md
git commit -m "Keep recent server log lines and add the log panel and pop-out window"
```

### Task 11: Top card, switching and the API key

**Files:**

- Create: `desktop/src/components/home/TopCard.tsx`
- Create: `desktop/src/components/home/StartProgress.tsx`
- Modify: `desktop/src/lib/presetLaunch.ts` (the switch flow's retries and the start-failed outcome)
- Modify: `desktop/src/components/IntField.tsx`, `LlamaOptionsFields.tsx`, `MlxOptionsFields.tsx`, `ExtraArgsField.tsx`, `ExtensionControls.tsx` (a `tone` prop for marks; Settings placeholders reload)
- Modify: `desktop/src/components/OpenChatButton.tsx` (an optional `engine` prop; without it the button reads the store, so its current callers are unchanged)
- Create: `desktop/src-tauri/src/commands/chat_key.rs` (`copy_engine_key`)
- Modify: `desktop/src-tauri/src/commands/mod.rs` (`pub mod chat_key;`)
- Modify: `desktop/src-tauri/Cargo.toml`, `desktop/src-tauri/Cargo.lock` (`tauri-plugin-clipboard-manager` 2), `desktop/src-tauri/src/lib.rs` (plugin and command), `desktop/src/api/tauri.ts` (`api.copyEngineKey`)
- Modify: `docs/conventions.md`, `docs/windows-serving.md` (the key sentence and the Open chat paragraph), `docs/sdd/SDD-02-herd-release-hardening.md` (the "Added for Home" row from Task 4 gains `copy_engine_key`)
- Test: `desktop/scripts/test-top-card.mjs` (static render with `renderToStaticMarkup`; the header under Frontend test files); `desktop/scripts/test-preset-launch.mjs`; `desktop/scripts/test-field-states.mjs`; Rust tests in `chat_key.rs`

**Interfaces:**

- Consumes: `TopCard`, `slotHasServer`, `switchTarget` and `badgeLabel` (Task 8), `SignInServer` and `api.stopSignInServer` (Task 4), `rowState`/`startEnabled`/`contextOf`/`launchContext` and `markTone` (Task 6), the Home `CheckQueue` (Task 7) whose priority entry id `"top"` is the top card's configuration (so its answer carries the revision `startEnabled` needs), `api.startServer(config, confirmed, presetId)` (Task 5), `launchPreset` and `startPreviousConfig` from `lib/presetLaunch.ts` (whose new parameters are optional, so `pages/Presets.tsx` builds unchanged until Task 13 deletes it), and these existing components, ported from `pages/Server.tsx` with their behavior: `LlamaOptionsFields`, `MlxOptionsFields`, `IntField` (port), `ExtensionControlsView`, `HerdDefaultsNotice`, `DecisionPanel` (with `onAction` and `onRecheck`), `StopReasonPanel`, `RestartPreview` and `RESTART_CONTEXT`, `BindConfirmation`, `NonLoopbackWarning`, `MlxAccessNotice`, `OpenChatButton`, `MlxChatConnection`, `ServingDiagnostics`.
- Not ported: `ServerContextSummary` and `MemoryContextEstimate` (Task 13 deletes them). The card's context is `contextOf(check)`, or `launchContext(server.launch)` while running; free Herd shows only the model's own context line.
- Produces:
  - `export function TopCardView(props: { card: TopCard; view: RowView; decision: LaunchCheck | null; canStart: boolean; format: "GGUF" | "MLX"; badge: string | null; options: ReactNode; optionsOpen: boolean; running: { owner: "managed" | "sign_in" | "autostart" | "external"; model: string; endpoint: string; context: number | null; engine: "mlx" | "llamacpp"; keyStatus: CopyKeyStatus | null } | null; switchCheck: { headline: string } | null; stopping: string | null; previous: ServerConfig | null; onStart(): void; onStop(): void; onRecheck(): void; onAction(action: DecisionAction): void; onStartPrevious(): void; onSaveSetup(name: string): void; onCopyKey(): void; onClearSelection(): void }): JSX.Element` (pure, for tests). The card names its setup (`card.setupName`) and shows the badge as `<span data-badge className="ml-2 px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-300">` beside it, whatever the row state. A refused card renders `DecisionPanel` with `onAction`, so a refusal's actions are buttons. While `view.pending`, the recheck button reads "Checking again…" and is disabled; an answer shows "Checked HH:MM:SS" from `view.checkedAt`, zero-padded 24-hour local time built from `getHours()`, `getMinutes()` and `getSeconds()` with `padStart(2, "0")`. A `checking` view shows its `text` when it has one (a transient headline, such as the provider's file-check progress), else "checking fit…". With `previous`, the card shows **Start the previous configuration**.
    - A `running` card shows the running server: model, endpoint, context, **Stop**, and the chat controls below.
    - A `config` card with `running` set is the switch candidate while a server runs: one line "Running: <model> · <endpoint>" with **Stop** above the selected configuration, whose Start reads **Start server**. Its check line ends with "if you switch" only when `running.owner` is `managed` or `sign_in` (a switch target). The way back to the Running card is selecting the running row, or **Back to the running server**, which calls `onClearSelection`.
    - While `switchCheck` is set (a switch's own check is transient), the card shows Checking with `switchCheck.headline`, and Start is disabled and labelled "Checking…".
    - While `stopping` is set (a switch is stopping the running server), the card shows that text ("Stopping the running server…" or "Stopping the sign-in server…"), and Start is disabled and labelled "Switching…".
    - A `running` card whose owner is `sign_in` has a stop button that reads **Stop** and ends the task through Stop task (the container's `onStop`, below), an owner line "Started by Herd's sign-in task", and no context: that server has no launch record the desktop can read, so `running.context` is null.
    - `export function cardGate(view: RowView, canStart: boolean, editPending: boolean): { view: RowView; canStart: boolean }`: while an Options edit has not yet reached the queue (`editPending`), the view is Checking and Start is disabled, so the answer for the previous configuration never enables Start.
  - `export function TopCardContainer(props: { card: TopCard; queue: CheckQueue; signIn: SignInServer | null; signInConfig: ServerConfig | null; onConfigChange(config: ServerConfig): void; onSaved(): void; onClearSelection(): void; onServersChanged(): void }): JSX.Element` (wires state, ported from `pages/Server.tsx`: Start with the bind confirmation and refused status, the restart preview, save as setup, and **Save setup** through `api.updatePreset` when the card holds a saved setup). Start calls `queue.hold(true)`, awaits `queue.idle()`, and, when the start has ended, calls `queue.hold(false)`. Start uses the switch flow only while `switchTarget(server, signIn)` is not null: `managed` passes `runningId: server.id` with `previous` the running config; `sign_in` passes `runningId: null`, `signIn: true`, `previous` `signInConfig` (the bound preset's config, which Home passes) and the previous setup id `signIn.preset_id`, so **Start the previous configuration** starts that preset from the desktop as Herd's own server. Otherwise it is a plain Start, as on the Server page. `onStop`, on the Running card and on the switch candidate's "Running: …" line alike, calls `api.stopSignInServer()` when `running.owner` is `"sign_in"` and `api.stopServer(server.id)` when it is `"managed"`, and then calls `onServersChanged()`, so rows stop reading "if you switch" without waiting for the next poll. For `sign_in`, `running` is `{ owner: "sign_in", model: <file name of signInConfig.model_path>, endpoint: signIn.endpoint, context: null, engine, keyStatus }`. `onChecking` sets `switchCheck`, and `onStopping` sets `stopping`; both are cleared when `launchPreset` returns, and the container then calls `onServersChanged` so Home reads the sign-in server again at once. When `launchPreset` returns `refused` with a transient decision (a switch that gave up), the container releases the hold and calls `queue.recheck("top")`; until that answer arrives the card shows `checking` with the decision's headline when it carries `checking_files`, else `cant_check` with the headline and **Try again** (which rechecks `"top"`), plus **Start the previous configuration** when `previous` is set. A ported Start calls `api.clearServerLog()` where the Server page cleared its local log. Option edits call `onConfigChange` after `CHECK_DELAY_MS` (400 ms, from `launchCheck.ts`) without further edits; Home then updates the queue's `"top"` entry. Until then the container passes `cardGate(view, canStart, true)`. The log is not in the card; Home lays out `LogPanel` (Task 10) below the model list.
  - `StartProgress` steps, in order, from the server state and lifecycle events: "Checking fit", "Starting engine", "Loading model", "Ready". Failures keep the card with the reason and the log open. `export function exitView(evt: ExitEvent, stopRequested: boolean): { kind: "stopped" } | { kind: "policy_stop" } | { kind: "failed"; reason: string }`: a recorded stop reason is `policy_stop` (shown with `StopReasonPanel`); otherwise an exit after the user's own Stop is `stopped`, whatever its code; otherwise `failed` with the exit message.
  - In `presetLaunch.ts`: `export const SWITCH_RETRY_MS = 2000;`, `export interface LaunchClock { now(): number; sleep(ms: number): Promise<void> }`, `export const REAL_CLOCK: LaunchClock`; `PresetLaunchApi.startServer` gains the `presetId` argument of `api.startServer` (Task 5); `launchPreset`'s options gain `presetId?: string | null` (default `null`), passed to every `startServer` call after a check so a switch to a saved setup records it in `last_used` (the unconfirmed remote preview stays `api.startServer(config, undefined, presetId)`, so its `confirmed` argument is still `undefined`), `clock?: LaunchClock` (default `REAL_CLOCK`), `onChecking?(headline: string): void`, `signIn?: boolean` (default false: the running server is the sign-in task's, so the switch stops it with `api.stopSignInServer()`) and `onStopping?(): void` (called just before either stop); `PresetLaunchApi` gains `stopSignInServer(): Promise<void>`; the switch flow runs when `runningId != null` or `signIn`, and its stop step is `stopServer(runningId)` for Herd's own server, else `stopSignInServer()`, whose failure returns `stop_failed` and starts nothing; `startPreviousConfig` takes an optional fourth argument, the previous server's setup id (default `null`), and passes it the same way; `PresetLaunchOutcome` gains `{ kind: "start_failed"; error: string; previous: ServerConfig | null }`. The flow follows the Global Constraints' switch flow: a transient refusal of the replacing check, or of the Start, is retried every `SWITCH_RETRY_MS` until `TRANSIENT_GIVE_UP_MS` from the first transient refusal of that step (the replacing check and the Start after the stop each have their own window), calling `onChecking` with its headline; giving up returns `refused` with that transient decision. `previous` is set only once something was stopped, so a Start after the stop that is still transient at the end of its window returns `refused` with `previous`, and nothing more is checked or started. Both admits (`admit`, `admit_watched`) count as an admit. A start that throws after a stop returns `start_failed` with the error text (`e instanceof Error ? e.message : "The server could not be started."`).
  - Marks: `IntField`, `ExtraArgsField`, `LlamaOptionsFields`, `MlxOptionsFields` and `ExtensionControlsView` take `tone?: "error" | "note"` (default `"error"`). `"note"` draws the mark in zinc text with no rose border and `aria-invalid` false (unless the field has its own validation error). The top card passes `markTone(decision)`.
  - `LlamaOptionsFields` reads `api.getSettings()` again whenever `settingsRevision` or `pathsRevision` in the store changes.
  - Rust: `#[derive(Serialize)] #[serde(tag = "status", rename_all = "snake_case")] pub(crate) enum CopyKeyStatus { Copied, OwnKey, NoKey }`; `pub(crate) fn copy_key_with(read: impl FnOnce() -> HerdResult<Option<String>>, own_key: bool, write: impl FnOnce(String) -> HerdResult<()>) -> HerdResult<CopyKeyStatus>`; command `copy_engine_key(app, state) -> HerdResult<CopyKeyStatus>`, where `own_key` is `net::has_key_argument` over the Settings and the running managed server's Extra arguments, or, when no managed server runs (the sign-in task's server), over the Settings and the Extra arguments of the preset the task is bound to (`autostart_bound_preset_id()` in `commands/settings.rs`, on every platform), the preset the sign-in task launches, `read` is `engine_key::read_existing_key`, and `write` puts the key on the system clipboard with `tauri_plugin_clipboard_manager::ClipboardExt` (`app.clipboard().write_text(key)`), mapping a failure to `HerdError::System("Herd could not use the clipboard.")`. The webview gets no clipboard permission: `capabilities/default.json` is unchanged. TS: `type CopyKeyStatus = { status: "copied" | "own_key" | "no_key" }`, `api.copyEngineKey(): Promise<CopyKeyStatus>`.
  - The running llama.cpp card (managed or sign-in task's) shows **Open chat** (`TopCardView` passes `engine={running.engine}` to `OpenChatButton`, so the test needs no store platform) and **Copy API key**; after a click it shows "Key copied. Paste it into the chat page's key prompt.", "This launch passes its own API key option." or "Herd has no engine key file yet."; the MLX card shows **Connect a chat client** and neither button.

- [ ] **Step 1: Write the failing tests.**

In `chat_key.rs`:

```rust
#[test]
fn copying_the_key_returns_no_key_bytes() {
    let mut written = None;
    let status = copy_key_with(|| Ok(Some("synthetic-key-0123".into())), false, |key| { written = Some(key); Ok(()) }).unwrap();
    assert_eq!(serde_json::to_string(&status).unwrap(), r#"{"status":"copied"}"#);
    assert_eq!(written.as_deref(), Some("synthetic-key-0123"));
    let mut called = false;
    let own = copy_key_with(|| Ok(Some("synthetic-key-0123".into())), true, |_| { called = true; Ok(()) }).unwrap();
    assert_eq!(serde_json::to_string(&own).unwrap(), r#"{"status":"own_key"}"#);
    assert!(!called, "a launch with its own key option copies nothing");
    let none = copy_key_with(|| Ok(None), false, |_| Ok(())).unwrap();
    assert_eq!(serde_json::to_string(&none).unwrap(), r#"{"status":"no_key"}"#);
}
```

In `test-preset-launch.mjs` (switch flow), add `async stopSignInServer() { order.push(["stop_sign_in"]); },` to the api the existing `fake()` helper returns, then, after the helper:

```js
const { TRANSIENT_GIVE_UP_MS } = await load("src/lib/rowState.ts");
const clock = () => { const c = { t: 0, slept: [] }; c.now = () => c.t; c.sleep = async (ms) => { c.slept.push(ms); c.t += ms; }; return c; };
const later = { ...refuse, transient: true, headline: "Still checking." };
// a transient replacing check is checked again every 2 s and stops nothing until it admits
{ const { api, order } = fake(); const c = clock(); const seen = []; let n = 0;
  api.checkLaunch = async (_, replacing) => { order.push(["check", replacing]); return ++n < 3 ? later : admit; };
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous, clock: c, onChecking: (h) => seen.push(h) });
  assert.equal(out.kind, "started");
  assert.deepEqual(order, [["check", true], ["check", true], ["check", true], ["stop", 7], ["start", false]]);
  assert.deepEqual(c.slept, [2000, 2000]);
  assert.deepEqual(seen, ["Still checking.", "Still checking."]); }
// a replacing check still transient after the give-up stops nothing
{ const { api, order } = fake({ check: later }); const c = clock();
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous, clock: c });
  assert.deepEqual([out.kind, out.previous], ["refused", null]);
  assert.ok(!order.some(([step]) => step === "stop"), "nothing stopped");
  assert.ok(c.t >= TRANSIENT_GIVE_UP_MS && c.t < TRANSIENT_GIVE_UP_MS + 2000); }
// after the stop, a transient Start refusal is retried
{ const { api, order } = fake(); const c = clock(); let n = 0;
  api.startServer = async (_, confirmed) => { order.push(["start", confirmed]); return ++n < 2 ? { status: "refused", decision: later } : { status: "started" }; };
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous, clock: c })).kind, "started");
  assert.deepEqual(order, [["check", true], ["stop", 7], ["start", false], ["start", false]]); }
// a start error after the stop (a port taken in between) offers the previous configuration; nothing restarts by itself
{ const { api, order } = fake(); const c = clock();
  api.startServer = async (_, confirmed) => { order.push(["start", confirmed]); throw new Error("127.0.0.1:8080 is already in use."); };
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous, clock: c });
  assert.deepEqual([out.kind, out.error, out.previous], ["start_failed", "127.0.0.1:8080 is already in use.", previous]);
  assert.deepEqual(order, [["check", true], ["stop", 7], ["start", false]]); }
// a Start after the stop still transient at the end of its own window offers the previous configuration; nothing restarts by itself
{ const { api, order } = fake({ start: { status: "refused", decision: later } }); const c = clock();
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous, clock: c });
  assert.deepEqual([out.kind, out.previous], ["refused", previous]);
  assert.equal(order.filter(([step]) => step === "stop").length, 1);
  assert.ok(!order.slice(order.findIndex(([step]) => step === "stop") + 1).some(([step]) => step === "check"), "nothing is checked again after the stop");
  assert.ok(c.t >= TRANSIENT_GIVE_UP_MS && c.t < TRANSIENT_GIVE_UP_MS + 2000, "the Start's own window"); }
// the check's window and the Start's window are separate
{ const { api, order } = fake(); const c = clock(); let checks = 0, starts = 0;
  api.checkLaunch = async (_, replacing) => { order.push(["check", replacing]); return ++checks < 10 ? later : admit; };
  api.startServer = async (_, confirmed) => { order.push(["start", confirmed]); return ++starts < 10 ? { status: "refused", decision: later } : { status: "started" }; };
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous, clock: c })).kind, "started", "18 s of checks and 18 s of starts both fit in their own 30 s"); }
// a watched admit is an admit
{ const { api, order } = fake({ check: { ...admit, outcome: "admit_watched" } });
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous })).kind, "started");
  assert.deepEqual(order, [["check", true], ["stop", 7], ["start", false]]); }
// sign-in switch: the sign-in task's server is switched like Herd's own: check, Stop task, start
{ const { api, order } = fake(); const seen = [];
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: null, signIn: true, previous, clock: clock(), onStopping: () => seen.push("stopping") });
  assert.equal(out.kind, "started");
  assert.deepEqual(order, [["check", true], ["stop_sign_in"], ["start", false]]);
  assert.deepEqual(seen, ["stopping"], "the card shows the stop in progress"); }
// sign-in switch: a refused replacing check never stops the sign-in server
{ const { api, order } = fake({ check: refuse });
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, runningId: null, signIn: true, previous })).kind, "refused");
  assert.deepEqual(order, [["check", true]]); }
// sign-in switch: a transient replacing check that gives up stops nothing
{ const { api, order } = fake({ check: later }); const c = clock();
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: null, signIn: true, previous, clock: c });
  assert.deepEqual([out.kind, out.previous], ["refused", null]);
  assert.ok(!order.some(([step]) => step.startsWith("stop")), "nothing stopped"); }
// sign-in switch: a Start refused after Stop task offers the bound preset back; nothing restarts by itself
{ const { api, order } = fake({ start: { status: "refused", decision: refuse } });
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: null, signIn: true, previous });
  assert.deepEqual(order, [["check", true], ["stop_sign_in"], ["start", false]]);
  assert.deepEqual([out.kind, out.previous], ["refused", previous]); }
// sign-in switch: a Stop task that fails starts nothing
{ const { api, order } = fake();
  api.stopSignInServer = async () => { order.push(["stop_sign_in"]); throw new Error("the task has not stopped within five seconds"); };
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: null, signIn: true, previous });
  assert.equal(out.kind, "stop_failed");
  assert.deepEqual(order, [["check", true], ["stop_sign_in"]]); }
// without a switch target, Start is a plain Start
{ const { api, order } = fake();
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, runningId: null, previous: null })).kind, "started");
  assert.deepEqual(order, [["start", false]]); }
```

  The existing case "a temporary refusal preserves the running engine" now passes `clock: clock()` and expects `refused` after the give-up, with only `["check", true]` steps in `order`.

In `test-top-card.mjs`:

```js
const { TopCardView, cardGate } = await load("src/components/home/TopCard.tsx");
const { exitView } = await load("src/components/home/StartProgress.tsx");
const { LlamaOptionsFields } = await load("src/components/LlamaOptionsFields.tsx");
const base = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const cfg = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const card = { kind: "config", rowId: "setup:p1", config: cfg, label: "Last used", setupName: "Long context" };
const view = (kind, extra = {}) => ({ kind, text: "", context: 32768, rechecking: false, pending: false, checkedAt: null, ...extra });
const props = (extra = {}) => ({ card, view: view("fits"), decision: null, canStart: true, format: "GGUF", badge: null, options: createElement("div", null, "OPTIONS"), optionsOpen: false, running: null, switchCheck: null, stopping: null, previous: null,
  onStart() {}, onStop() {}, onRecheck() {}, onAction() {}, onStartPrevious() {}, onSaveSetup() {}, onCopyKey() {}, onClearSelection() {}, ...extra });
const html = (extra) => renderToStaticMarkup(createElement(TopCardView, props(extra)));
const startButton = (markup) => markup.match(/<button[^>]*>(?:Start server|Checking…|Switching…)<\/button>/)?.[0] ?? null;
const disabled = / disabled=""/;
assert.match(html(), /Fits · context 32,768/);
assert.doesNotMatch(startButton(html()), disabled);
assert.match(html(), /Long context/, "the card names its setup");
assert.match(html(), /GGUF/);
assert.match(startButton(html({ view: view("checking"), canStart: false })), / disabled=""[^>]*>Checking…/);
assert.match(html({ view: view("checking", { text: "Checked 7.4 GB of 18.6 GB so far." }), canStart: false }), /Checked 7\.4 GB of 18\.6 GB so far\./, "a checking card shows the provider's progress");
assert.equal(startButton(html({ view: view("not_measured") })), null);
assert.match(html({ view: view("not_measured") }), /Measure this model/);
assert.match(startButton(html({ canStart: false })), disabled, "a kept answer never enables Start");
// a switch's own transient check, and its give-up
assert.match(html({ switchCheck: { headline: "Still checking." } }), /Still checking\./);
assert.match(startButton(html({ switchCheck: { headline: "Still checking." } })), / disabled=""[^>]*>Checking…/);
assert.match(html({ view: view("cant_check", { text: "Still checking." }), canStart: false }), /Couldn(?:'|&#x27;)t check: Still checking\.[\s\S]*Try again/);
// an Options edit not yet checked never enables Start
assert.deepEqual([cardGate(view("fits"), true, true).view.kind, cardGate(view("fits"), true, true).canStart], ["checking", false]);
assert.deepEqual(cardGate(view("fits"), true, false), { view: view("fits"), canStart: true });
const refusal = { ...base, outcome: "refuse", headline: "Needs more memory.", actions: [{ label: "Use 8,192 tokens and recheck", patch: [{ field: "ctx_size", value: 8192 }] }] };
assert.match(html({ view: view("doesnt_fit"), decision: refusal, canStart: false }), /<button[^>]*>Use 8,192 tokens and recheck<\/button>/, "a refusal's actions are buttons");
assert.match(html({ view: view("fits", { pending: true }) }), /Checking again…/);
assert.match(html({ view: view("fits", { checkedAt: Date.UTC(2026, 10, 25, 12, 0, 5) }) }), /Checked \d\d:\d\d:\d\d/);
assert.match(html({ badge: "Bold" }), /<span data-badge[^>]*>Bold<\/span>/);
assert.doesNotMatch(html({ view: view("doesnt_fit"), badge: null }), /data-badge/);
assert.match(html({ view: view("doesnt_fit"), badge: "Bold" }), /data-badge/, "the badge does not depend on the row state");
const running = { owner: "managed", model: "a.gguf", endpoint: "127.0.0.1:8080", context: 16384, engine: "llamacpp", keyStatus: null };
const runningCard = { kind: "running", owner: "managed", rowId: "setup:p1" };
// a selection while Herd's own server runs: the running server stays shown with Stop, and Start is the switch
const candidate = html({ running });
assert.match(candidate, /Running: a\.gguf · 127\.0\.0\.1:8080/);
assert.match(candidate, /<button[^>]*>Stop<\/button>/);
assert.doesNotMatch(startButton(candidate), disabled);
assert.match(candidate, /if you switch/);
assert.match(candidate, /Back to the running server/);
assert.doesNotMatch(html({ running: { ...running, owner: "autostart" } }), /if you switch/, "an auto-start job Home cannot switch from makes no switch");
assert.doesNotMatch(html({ running: { ...running, owner: "external" } }), /if you switch/);
assert.match(html({ running: { ...running, owner: "sign_in" } }), /if you switch/, "the recognised sign-in server is a switch target");
// while a switch stops the running server, the card says so and Start waits
assert.match(html({ running: { ...running, owner: "sign_in" }, stopping: "Stopping the sign-in server…" }), /Stopping the sign-in server…/);
assert.match(startButton(html({ running: { ...running, owner: "sign_in" }, stopping: "Stopping the sign-in server…" })), / disabled=""[^>]*>Switching…/);
const signInCard = { kind: "running", owner: "sign_in", rowId: "setup:p1" };
const signInRunning = { ...running, owner: "sign_in", context: null };
assert.match(html({ card: signInCard, running: signInRunning }), /Started by Herd(?:'|&#x27;)s sign-in task/, "the owner line names Herd's sign-in task");
assert.match(html({ card: signInCard, running: signInRunning }), /<button[^>]*>Stop<\/button>/, "the sign-in server's stop button reads Stop");
assert.doesNotMatch(html({ card: signInCard, running: signInRunning, view: view("fits", { context: null }) }), /context \d/, "the sign-in task's server has no launch record, so no context");
assert.match(html({ running: signInRunning }), /<button[^>]*>Stop<\/button>/, "the switch candidate's running line has Stop too");
assert.match(read("../src/components/home/TopCard.tsx"), /stopSignInServer\(/, "Stop on a sign-in server ends the task");
assert.match(html({ card: runningCard, running }), /Stop[\s\S]*127\.0\.0\.1:8080|127\.0\.0\.1:8080[\s\S]*Stop/);
assert.match(html({ card: runningCard, running }), /context 16,384/, "values from the running server's launch record");
assert.match(html({ card: runningCard, running }), /Open chat/);
assert.match(html({ card: runningCard, running }), /Copy API key/);
assert.doesNotMatch(html({ card: runningCard, running: { ...running, engine: "mlx" } }), /Open chat|Copy API key/);
assert.match(html({ card: runningCard, running: { ...running, keyStatus: { status: "own_key" } } }), /passes its own API key option/);
assert.match(html({ previous: cfg, view: view("doesnt_fit"), decision: refusal, canStart: false }), /Start the previous configuration/);
// neutral marks for an admitted decision, with Options open
const options = { ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null };
const marked = createElement(LlamaOptionsFields, { options, onChange() {}, onValidity() {}, note: "", marks: { ctx_size: "Chosen automatically: 32,768 tokens fit." }, hints: {}, tone: "note" });
const open = html({ optionsOpen: true, options: marked, decision: { ...base, findings: [{ field: "ctx_size", value: "32768", provenance: null, limit: null, text: "Chosen automatically: 32,768 tokens fit." }] } });
assert.match(open, /Chosen automatically: 32,768 tokens fit\./);
assert.doesNotMatch(open, /rose-/);
assert.doesNotMatch(open, /aria-invalid="true"/);
// no second memory estimate, no bytes
assert.doesNotMatch(html({ view: view("doesnt_fit"), decision: refusal, canStart: false }), /Estimated memory fit/);
for (const k of ["fits", "tight", "checking", "doesnt_fit", "setup"]) assert.doesNotMatch(html({ view: view(k) }), /bytes/);
assert.doesNotMatch(html(), /rose-/);
// an exit after the user's own Stop is no failure
assert.deepEqual(exitView({ id: 3, code: 1, signal: null, message: "exited with code 1" }, true), { kind: "stopped" });
assert.deepEqual(exitView({ id: 3, code: 1, signal: null, message: "exited with code 1" }, false), { kind: "failed", reason: "exited with code 1" });
assert.deepEqual(exitView({ id: 3, code: 0, signal: null, message: "exited", stop_reason: { source: "herd", headline: "h" } }, true), { kind: "policy_stop" });
console.log("top card: ok");
```

In `test-field-states.mjs`:

```js
assert.match(read("../src/components/LlamaOptionsFields.tsx"), /useEffect\([\s\S]*?getSettings[\s\S]*?settingsRevision/, "placeholders reload after a Settings change");
const { IntField } = await load("src/components/IntField.tsx");
const note = renderToStaticMarkup(createElement(IntField, { name: "ctx_size", bounds: { min: 0, max: 1048576 }, value: null, onChange() {}, onValidity() {}, mark: "Chosen automatically.", tone: "note" }));
assert.match(note, /Chosen automatically\./);
assert.doesNotMatch(note, /rose-/);
assert.match(note, /aria-invalid="false"/);
const error = renderToStaticMarkup(createElement(IntField, { name: "ctx_size", bounds: { min: 0, max: 1048576 }, value: null, onChange() {}, onValidity() {}, mark: "Too large." }));
assert.match(error, /rose-/);
```

- [ ] **Step 2: Run to verify they fail.** `node scripts/test-top-card.mjs` (module missing), `node scripts/test-preset-launch.mjs` and `node scripts/test-field-states.mjs` (new assertions fail), `cargo test --locked copying_the_key` in `desktop/src-tauri` (no module `chat_key`). Expected: all FAIL.
- [ ] **Step 3: Add the clipboard plugin.** In `desktop/src-tauri`, run `cargo add tauri-plugin-clipboard-manager@2`, register `.plugin(tauri_plugin_clipboard_manager::init())` in `lib.rs` and the `copy_engine_key` command. `grep -n clipboard capabilities/default.json` must find nothing: only the backend uses the clipboard.
- [ ] **Step 4: Implement `TopCardView`, `StartProgress`, `TopCardContainer`, the `presetLaunch.ts` changes, the `tone` prop, the placeholder reload and `chat_key.rs`.** Port the start, bind confirmation, refusal, restart-preview and save-preset logic from `Server.tsx`, and replace two of its rules: Start on another configuration while a switch target runs (Herd's own server, or the sign-in task's server Herd recognises) is the switch flow through `launchPreset` (the Server page's Start returned early unless stopped, and locked its fields while a server ran), and a failed switch offers `startPreviousConfig` as the Presets page does today. The sign-in server's **Stop** calls `api.stopSignInServer()`, which ends the task by the same path as Settings' Stop task (on Windows the Server page never offered Stop task: it showed the sign-in task's server as `external`). Herd's half, the launcher's graceful stop, has landed; until the launch policy provider side that releases the launch's reservations in that stop has landed too, the Start after Stop task can be refused natively (Task 4, Hard dependency); the tests here fake the stop and do not depend on it.
- [ ] **Step 5: Update the docs.** In `docs/conventions.md`, after "Engine keys never travel through IPC, URLs or literal process arguments." add "The one exception is **Copy API key**: on the user's click the backend puts Herd's own engine key on the system clipboard and returns only a status; clipboard history tools may keep it." In `docs/windows-serving.md`, replace "copy the key locally from its file into that prompt." with "click **Copy API key** on Home's running card and paste the key into that prompt.", and keep the sentence that Herd does not place the key in a URL or populate browser authentication. Add `copy_engine_key` to SDD-02's "Added for Home" row (Task 4); the "Unchanged" row and its counts stay.
- [ ] **Step 6: Run** `node scripts/test-top-card.mjs`, `npm test` and `npm run build` in `desktop`; `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings` in `desktop/src-tauri`. Expected: all pass.
- [ ] **Step 7: Commit**

```bash
git add desktop/src/components/home/TopCard.tsx desktop/src/components/home/StartProgress.tsx desktop/src/lib/presetLaunch.ts desktop/src/components/IntField.tsx desktop/src/components/LlamaOptionsFields.tsx desktop/src/components/MlxOptionsFields.tsx desktop/src/components/ExtraArgsField.tsx desktop/src/components/ExtensionControls.tsx desktop/src/api/tauri.ts desktop/src-tauri/src/commands/chat_key.rs desktop/src-tauri/src/commands/mod.rs desktop/src-tauri/src/lib.rs desktop/src-tauri/Cargo.toml desktop/src-tauri/Cargo.lock desktop/scripts/test-top-card.mjs desktop/scripts/test-preset-launch.mjs desktop/scripts/test-field-states.mjs docs/conventions.md docs/windows-serving.md docs/sdd/SDD-02-herd-release-hardening.md
git commit -m "Add the Home top card with start progress, switching and the API key"
```

### Task 12: Model list, setups and the Measure panel

**Files:**

- Create: `desktop/src/components/home/ModelList.tsx`
- Create: `desktop/src/components/home/MeasurePanel.tsx`
- Test: `desktop/scripts/test-model-list.mjs`

**Interfaces:**

- Consumes: `HomeRow[]` and `switchTarget` (Task 8), `CheckQueue` (Task 7), `rowState` (Task 6), `DownloadPanel` and `formatBytes` (Task 9), existing preset API calls (`setDefaultPreset`, `deletePreset`), and the model deletion ported from `pages/Models.tsx`: `handleDeleteClick` with `api.modelUsage` and `api.deleteModel`, and `DeleteControls` with its additional confirmation for setups that name the model.
- Produces:
  - `export function ModelListView(props: { rows: HomeRow[]; views: Record<string, RowView>; selected: string | null; runningRowId: string | null; switching: boolean; engine: "mlx" | "llamacpp"; badges: Record<string, string>; setupBanner: string | null; incomplete: LocalModel[]; totalBytes: number; onSelect(id: string): void; onMeasure(id: string): void; onRecheck(id: string): void; onRecheckSetup(): void }): JSX.Element` (pure; `switching` is `switchTarget(server, signIn) !== null`, that is a switch target runs, not a switch under way) and `export function ModelList(props: { rows: HomeRow[]; queue: CheckQueue; checksLaunches: boolean; selected: string | null; badges: Record<string, string>; topView: RowView | null; runningRowId: string | null; switching: boolean; incomplete: LocalModel[]; totalBytes: number; onSelect(id: string): void; onEdit(id: string): void; onChanged(): void }): JSX.Element`. `ModelList` reads `engine` with `useAppStore((s) => s.platform?.engine)`, computes the views from the queue and `setupBanner(...)` from them and `topView`, and calls `onChanged` after a delete or a default change so Home reloads models and presets.
  - `export function setupBanner(views: RowView[], top: RowView | null, checksLaunches: boolean): string | null`: with `checksLaunches`, the text when at least one of the rows' views and `top` is `setup` and all those `setup` views have the same text; in free Herd, the top card's text when it is `setup`; else null. The list shows it once above the rows, with **Check again** (`onRecheckSetup`: rechecks every row in `setup` and the `"top"` entry when there is one) and a link to Settings. A `setup` row whose text is the banner's shows "—"; any other `setup` row shows "Setup problem: <text>" with **Check again** for that row, so no setup row is left without its text. Setup problems can differ between rows because the address, the port and the key option belong to each configuration: with a server Home cannot switch from on 127.0.0.1:8080 (another program, or the sign-in task's server where Herd cannot recognise it), rows on that port share the port banner (whose text names Herd's sign-in task as a possible holder) and rows on other ports show their fit. With the sign-in task's server Herd recognises, its port is no setup problem for a replacing check (Task 4), so those rows show their fit "if you switch" and its bound setup's row shows "Running".
- Row text: "✓ fits · context N", "◐ tight · context N", "✕ doesn't fit", "○ not measured yet", "Couldn't check: the headline" with **Try again** (calls `queue.recheck(id)`, and reads "Checking again…" while pending), "checking fit…", or the view's text when it has one (a transient headline, such as the provider's file-check progress); a rechecking row adds a small "rechecking" mark. Each answered row carries its check time as `title="Checked HH:MM:SS"` on its state text, in the top card's format (the top card shows it as visible text). While a server runs, the row whose config matches it (`runningRowId`) shows "Running"; only when `switching` is true (a switch target runs: Herd's own slot server, or the sign-in task's server Herd recognises) does every other fits or tight row end with "if you switch". Each model and setup row shows a zinc format tag, "GGUF" when `engine` is `llamacpp` and "MLX" when it is `mlx`, and its size in GB with one decimal. Setup rows show their badge (`badges[id]`) as the same neutral `data-badge` chip as the top card, under every row state. No row shows `MemoryContextEstimate`.
- Below the rows: models still downloading or incomplete (`incomplete`), with their state text and Delete, as on the Models page; the folder total (`formatBytes(totalBytes)` "total · in the configured models folder") with its link to Settings.
- `MeasurePanel` fixed text: "Herd can only promise a fit for models your launch policy provider has measured. This model hasn't been measured yet." Below it, the `unmeasured` finding's text.
- Setup rows have a menu: **Set as sign-in default**, **Edit** (calls `onEdit`: selects it into the top card with Options open, where **Save setup** writes it back), **Delete** with a two-step inline confirmation rebuilt in `ModelList` (the Presets page kept its own state for it).

- [ ] **Step 1: Write the failing test** `test-model-list.mjs` (the header under Frontend test files):

```js
const { ModelListView, setupBanner } = await load("src/components/home/ModelList.tsx");
const gb = 1024 ** 3;
const model = (name, size = 4.9 * gb) => ({ name, path: `/m/${name}`, size_bytes: size, context_length: 131072, incomplete: null });
const row = (id, kind, m, extra = {}) => ({ id, kind, model: m, preset: kind === "setup" ? { id: id.slice(6), name: "Long context" } : null, config: {}, isDefault: false, ...extra });
const a = model("a.gguf"), b = model("b.gguf", 12.1 * gb), c = model("c.gguf"), d = model("d.gguf"), e = model("e.gguf"), g = model("g.gguf");
const rows = [row("model:/m/a.gguf", "model", a), row("setup:p1", "setup", a), row("model:/m/b.gguf", "model", b), row("model:/m/c.gguf", "model", c), row("model:/m/d.gguf", "model", d), row("model:/m/e.gguf", "model", e), row("model:/m/g.gguf", "model", g)];
const v = (kind, extra = {}) => ({ kind, text: "", context: 32768, rechecking: false, pending: false, checkedAt: null, ...extra });
const views = { "model:/m/a.gguf": v("fits"), "setup:p1": v("doesnt_fit", { text: "needs about 6 GB more GPU memory" }), "model:/m/b.gguf": v("not_measured"),
  "model:/m/c.gguf": v("tight", { context: 8192 }), "model:/m/d.gguf": v("cant_check", { text: "Still checking." }), "model:/m/e.gguf": v("checking"), "model:/m/g.gguf": v("fits", { rechecking: true }) };
const props = (extra = {}) => ({ rows, views, selected: null, runningRowId: null, switching: false, engine: "llamacpp", badges: {}, setupBanner: null, incomplete: [], totalBytes: 40 * gb, onSelect() {}, onMeasure() {}, onRecheck() {}, onRecheckSetup() {}, ...extra });
const html = (extra) => renderToStaticMarkup(createElement(ModelListView, props(extra)));
const rowHtml = (markup, id) => markup.split(`data-row-id="${id}"`)[1].split("data-row-id=")[0];
const all = html();
assert.match(rowHtml(all, "model:/m/a.gguf"), /✓ fits · context 32,768/);
assert.match(rowHtml(all, "model:/m/c.gguf"), /◐ tight · context 8,192/);
assert.match(rowHtml(all, "setup:p1"), /✕ doesn(?:'|&#x27;)t fit[\s\S]*needs about 6 GB more GPU memory/);
assert.match(rowHtml(all, "model:/m/b.gguf"), /○ not measured yet[\s\S]*Measure/);
assert.match(rowHtml(all, "model:/m/d.gguf"), /Couldn(?:'|&#x27;)t check: Still checking\.[\s\S]*Try again/);
assert.match(rowHtml(all, "model:/m/e.gguf"), /checking fit…/);
assert.match(rowHtml(all, "model:/m/g.gguf"), /rechecking/);
assert.match(rowHtml(all, "model:/m/b.gguf"), /12\.1 GB/);
assert.match(rowHtml(html({ views: { ...views, "model:/m/d.gguf": v("cant_check", { pending: true }) } }), "model:/m/d.gguf"), /Checking again…/);
assert.match(rowHtml(html({ views: { ...views, "model:/m/e.gguf": v("checking", { text: "Checked 7.4 GB of 18.6 GB so far." }) } }), "model:/m/e.gguf"), /Checked 7\.4 GB of 18\.6 GB so far\./, "a checking row shows the provider's progress");
assert.match(rowHtml(html({ views: { ...views, "model:/m/a.gguf": v("fits", { checkedAt: Date.UTC(2026, 10, 25, 12, 0, 5) }) } }), "model:/m/a.gguf"), /title="Checked \d\d:\d\d:\d\d"/, "every answer has its time");
// if you switch only with a switch target
assert.match(rowHtml(html({ runningRowId: "model:/m/a.gguf", switching: true }), "model:/m/a.gguf"), /Running/);
assert.match(rowHtml(html({ runningRowId: "model:/m/a.gguf", switching: true }), "model:/m/c.gguf"), /if you switch/);
assert.doesNotMatch(html({ runningRowId: null, switching: false }), /if you switch/, "no switch target: no preview label");
// the recognised sign-in server: its bound setup's row runs, and rows on its port fit if you switch
const recognised = html({ views: { ...views, "model:/m/a.gguf": v("fits") }, runningRowId: "setup:p1", switching: true, setupBanner: null });
assert.match(rowHtml(recognised, "setup:p1"), /Running/);
assert.match(rowHtml(recognised, "model:/m/a.gguf"), /✓ fits · context 32,768[\s\S]*if you switch/);
assert.doesNotMatch(recognised, /already in use/);
// one setup banner
const setupViews = Object.fromEntries(rows.map((r) => [r.id, v("setup", { text: "llama-server not found" })]));
const banner = html({ views: setupViews, setupBanner: "llama-server not found" });
assert.equal(banner.split("llama-server not found").length - 1, 1);
assert.equal(banner.split("—").length - 1, rows.length);
assert.match(banner, /Check again/);
assert.equal(setupBanner(Object.values(setupViews), null, true), "llama-server not found");
assert.equal(setupBanner([v("fits"), v("setup", { text: "x" })], null, true), "x", "rows that fit do not hide a shared setup problem");
assert.equal(setupBanner([v("setup", { text: "a" }), v("setup", { text: "b" })], null, true), null, "different setup problems get no banner");
assert.equal(setupBanner([v("fits")], null, true), null);
// a setup row the banner does not cover shows its own text
const lone = html({ views: { ...views, "setup:p1": v("setup", { text: "port taken" }) }, setupBanner: null });
assert.match(rowHtml(lone, "setup:p1"), /Setup problem: port taken[\s\S]*Check again/);
// an unrecognised server's port is a setup problem: one banner, no "if you switch"
const port = "127.0.0.1:8080 is already in use, probably by Herd's sign-in task or another app.";
const signIn = html({ views: { ...views, "model:/m/a.gguf": v("setup", { text: port }), "setup:p1": v("setup", { text: port }) }, setupBanner: port, runningRowId: null, switching: false });
assert.equal(signIn.split("already in use").length - 1, 1);
assert.match(rowHtml(signIn, "model:/m/c.gguf"), /◐ tight · context 8,192/, "rows on other ports show their fit");
assert.doesNotMatch(signIn, /if you switch/);
assert.equal(setupBanner([], v("setup", { text: "port taken" }), false), "port taken", "free Herd: the top card's setup problem");
// format tag
for (const r of rows) assert.match(rowHtml(all, r.id), /GGUF/);
assert.match(rowHtml(html({ engine: "mlx" }), "model:/m/a.gguf"), /MLX/);
// badges: on their setup row only, under any state, neutral
const badged = html({ badges: { "setup:p1": "Bold" } });
assert.equal(badged.split("data-badge").length - 1, 1);
assert.match(rowHtml(badged, "setup:p1"), /<span data-badge[^>]*>Bold<\/span>/);
assert.doesNotMatch(all, /data-badge/);
assert.doesNotMatch(badged.match(/<span data-badge[^>]*>/)[0], /rose-|orange-|cyan-/);
// moved from Models: incomplete downloads, the folder total, deletion with its model reference check
assert.match(html({ incomplete: [{ ...model("h.gguf"), incomplete: "missing shard 2 of 3" }] }), /missing shard 2 of 3/);
assert.match(all, /40\.0 GB total/);
assert.doesNotMatch(all, /Estimated memory fit|bytes/);
assert.match(read("../src/components/home/ModelList.tsx"), /api\.modelUsage\(/, "deleting a model still asks about setups that name it");
console.log("model list: ok");
```

- [ ] **Step 2: Run** `node scripts/test-model-list.mjs` in `desktop` → FAIL (module missing).
- [ ] **Step 3: Implement `ModelListView`, `ModelList`, `setupBanner` and `MeasurePanel`.** `ModelList` subscribes to the queue and computes views with `rowState` (passing `pending: queue.pending(id)`) on each change and every 5 s, so a transient row moves to Can't check on time.
- [ ] **Step 4: Run** `node scripts/test-model-list.mjs`, `npm test`, `npm run build`. Expected: all pass.
- [ ] **Step 5: Commit**

```bash
git add desktop/src/components/home/ModelList.tsx desktop/src/components/home/MeasurePanel.tsx desktop/scripts/test-model-list.mjs
git commit -m "Add the Home model list with setups and the Measure panel"
```

### Task 13: Home page, navigation, and removing the old pages

**Files:**

- Create: `desktop/src/pages/Home.tsx`
- Modify: `desktop/src/store/appStore.ts` (`Page = "home" | "doctor" | "settings"`, initial `"home"`, a `setPage` that maps any other value to `"home"`)
- Modify: `desktop/src/components/Sidebar.tsx` (three items)
- Modify: `desktop/src/App.tsx` (routes)
- Modify: `desktop/src/pages/Doctor.tsx` (a System section with CPU, OS, memory and carve-out, ported from the Dashboard's system panel, with the carve-out written "<n> GB system RAM + <n> GB GPU carve-out", as a pure `export function SystemSection(props: { hardware: HardwareInfo | null; engine?: "mlx" | "llamacpp" }): JSX.Element` that `Doctor` renders with the hardware it reads)
- Modify: texts that name removed pages in kept files: `desktop/src/components/MlxChatConnection.tsx` ("Check the Server page"), `desktop/src/lib/chatConnection.ts` (both "on the Server page" texts), and the comments in `desktop/src/api/tauri.ts`, `desktop/src/components/LlamaOptionsFields.tsx`, `desktop/src/lib/fieldStates.ts` and `desktop/src/store/appStore.ts`
- Modify: Rust texts that name removed pages: `desktop/src-tauri/src/commands/doctor.rs` ("Open the Models page and click Download model." becomes "Open Home and click + Download."; "Open the Server page and click Start server." becomes "Open Home and click Start server."), the "the Server page or preset" label in `desktop/src-tauri/src/engine/llamacpp.rs`, `engine/mlx_options.rs` and `net.rs` (becomes "Home's Options or a saved setup"), and "Finish its download on the Models page, or delete it there." in `engine/llamacpp.rs` (becomes "Finish its download, or delete it under Your models on Home."); update the tests in `llamacpp.rs` that pin these texts; and the Rust comments that name the removed pages (in `commands/models.rs`, `commands/policy.rs`, `commands/system.rs`, `commands/system/nvidia.rs`, `launch_policy/slots.rs`, `engine/llamacpp.rs` and `engine/mlx_options.rs`), which change no behavior
- Delete: `desktop/src/pages/Dashboard.tsx`, `Models.tsx`, `Server.tsx`, `Presets.tsx` and components only they used, such as `StatusHero.tsx` and `HardwareCard.tsx`, and `ContextCapacity.tsx`, whose `useContextCapacity`, `MemoryContextEstimate` and `ServerContextSummary` have no user once Models and Server are gone (check each with `grep -rn` before deleting; `lib/contextCapacity.ts` and its test stay)
- Modify: existing tests that read or import deleted pages, pointing them at the moved logic or removing assertions that only covered removed layout: `test-download-feedback.mjs` (Task 9 already moved its Models parts), `test-extension-controls.mjs` (Server, Presets), `test-field-states.mjs` (Server, Presets), `test-launch-check.mjs` (Server; its "keys its check on Settings saves" assertion moves to `Home.tsx`), `test-policy-status.mjs` (StatusHero, Server; the policy stop is pinned on `TopCard.tsx`'s `StopReasonPanel`), `test-preset-launch.mjs` (Presets; its source assertions move to `TopCard.tsx`), and `test-chat-connection.mjs` (the changed texts)
- Create: `desktop/scripts/test-source-text.mjs`
- Modify: `CLAUDE.md` wherever it names the desktop pages (`grep -n "Dashboard\|Presets\|pages/\|StatusHero\|HardwareCard" CLAUDE.md`: the intro's page list, the component list and the `App.tsx` and `pages/` lines of the desktop tree become Home, Doctor and Settings), `README.md` (the platform table's page list, the Dashboard bullet, "available from Dashboard and Server"), `docs/windows-autostart.md` ("from the Server page"; and, after the Stop task sentence, "Starting another model or setup on Home while the task's server runs ends the task by Stop task first, once that launch's check admits it. The task then stays stopped until the next sign-in."), `docs/windows-serving.md` (the Server page and Dashboard sentences), `docs/settings-and-paths.md` (the Server page and presets sentences under Keep and restore), `docs/linux-feature-parity.md` (the current-state sentences under "Dashboard and chat" that say where the controls appear; its history table and validation record describe past work and stay), `docs/sdd/SDD-02-herd-release-hardening.md` (FR-34's poll and restart preview text) and `docs/ui-ux-follow-ups.md` (a new IMPLEMENTED entry for the Home screen, with the native acceptance below still open)
- Test: `desktop/scripts/test-home-page.mjs`

**Interfaces:**

- Consumes: everything above. `Home` creates one `CheckQueue` with `api.checkLaunch` and priority `"top"`, and feeds it `queueEntries(card, rows, features.checks_launches)`. It reads `api.signInServer()` (Task 4) when it opens, every `SIGN_IN_POLL_MS` while Herd's own slot is stopped, after a server starts or stops, and when `TopCardContainer` calls `onServersChanged`, and keeps the answer as `signIn` (null while the slot holds a server; a failed read is null). The poll reads again `SIGN_IN_POLL_MS` after the previous answer arrives (a `setTimeout` chain, not `setInterval`), so at most one `sign_in_server` read from the poll is in flight even when the scheduler is slow. It calls `setRevision(homeRevision(useRecheckRevision(true), pathsRevision, settingsRevision, serverKey(server, serverStatus, signIn)), switchTarget(server, signIn) !== null)`, so a Settings or paths save checks again, the rows check again when the sign-in task's server starts, stops or is recognised (and when any running server Home sees comes or goes), and rows are checked with `replacing_current` only while a switch target runs. It loads `loadControls("launch")` once and renders those groups with `ExtensionControlsView` in the top card's Options (no second `list_controls` call), passing `setupBadges(rows, groups)` to the list and `badgeLabel(groups, topConfig.extensions)` to the top card. It keeps the `PresetStore` from `api.listPresets()` (with `last_used`) and also updates the store's `presets` and `defaultPresetId`. It reloads models and presets on `download://*` completion and after a start, a save or a delete (`ModelList`'s `onChanged`), and computes `incomplete` and `totalBytes` from `api.listModels()` as `Models.tsx` does today (complete models become rows; `totalBytes` sums both lists). It passes `topCard(rows, store, server, serverStatus, selected, signIn)`, and `TopCardContainer` gets `signIn` and `signInConfig` (`presetConfig` of the preset `signIn.preset_id` names, or null). It passes `ModelList` the top card's view as `topView`, `runningRowId` from a `running` card (or, for a config card while a server runs, the row matching the running config, or `setup:<signIn.preset_id>` for the sign-in server), and `switching: switchTarget(server, signIn) !== null`. It checks the top card again when the window regains focus while it shows Setup problem. It clears the selection when a server starts (`selectionAfter`), so the card shows Running, and passes `onClearSelection` (which sets the selection to null) to `TopCardContainer`.
- Produces: `export function Home(): JSX.Element`, laid out top to bottom: `HardwareLine`, the top card, the setup banner and model list (scrolling) and `LogPanel` with `panelOpen(...)`, `autostart` true when `serverDisplay` is `autostart` or `signIn` is set, and `onPopOut={api.openLogWindow}`; `export function queueEntries(card: TopCard, rows: HomeRow[], checksLaunches: boolean): { id: string; config: ServerConfig }[]` (the `"top"` entry when the card is a config, then each row's entry only with `checksLaunches`); `export function homeRevision(recheck: string, pathsRevision: number, settingsRevision: number, server: string): string`; `export function serverKey(server: ServerState, status: ServerStatus | null, signIn: SignInServer | null): string`, which is `JSON.stringify([serverDisplay(server, status), signIn ? [signIn.endpoint, signIn.since] : null])`, so a sign-in server that restarts on the same endpoint also checks the rows again; `export const SIGN_IN_POLL_MS = 3000;` (the status poll's period); `export function selectionAfter(prev: ServerState, next: ServerState, selected: string | null): string | null` (null once `next` is a new server that is not stopped, else `selected`).

- [ ] **Step 1: Write the failing tests.** `test-home-page.mjs` (the header under Frontend test files):

```js
const { useAppStore } = await load("src/store/appStore.ts");
useAppStore.getState().setPage("models");
assert.equal(useAppStore.getState().page, "home");
const { Sidebar } = await load("src/components/Sidebar.tsx");
const side = renderToStaticMarkup(createElement(Sidebar));
assert.deepEqual([...side.matchAll(/>(Home|Doctor|Settings|Dashboard|Models|Server|Presets)</g)].map((m) => m[1]), ["Home", "Doctor", "Settings"]);
const { queueEntries, homeRevision, serverKey, selectionAfter } = await load("src/pages/Home.tsx");
const cfg = (model) => ({ model_path: model, host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} });
const rows = [{ id: "model:/m/a.gguf", kind: "model", config: cfg("/m/a.gguf") }, { id: "setup:p1", kind: "setup", config: cfg("/m/a.gguf") }];
const card = { kind: "config", rowId: "model:/m/a.gguf", config: cfg("/m/a.gguf"), label: "Selected", setupName: null };
assert.deepEqual(queueEntries(card, rows, false).map((e) => e.id), ["top"], "free Herd checks only the top card");
assert.deepEqual(queueEntries(card, rows, true).map((e) => e.id), ["top", "model:/m/a.gguf", "setup:p1"]);
assert.deepEqual(queueEntries({ kind: "running", owner: "managed", rowId: null }, rows, false), []);
// a switch candidate is a config card, so it has its "top" entry; whether it is checked as a replacement is the queue's revision flag
assert.deepEqual(queueEntries({ ...card, rowId: "setup:p1" }, rows, true).map((e) => e.id), ["top", "model:/m/a.gguf", "setup:p1"]);
const stopped = { id: 0, phase: "stopped", config: null, pid: null };
assert.equal(selectionAfter(stopped, { ...stopped, id: 4, phase: "starting" }, "setup:p1"), null, "a start clears the selection");
assert.equal(selectionAfter({ ...stopped, id: 4, phase: "ready" }, { ...stopped, id: 4, phase: "ready" }, "setup:p1"), "setup:p1", "a selection while a server runs stays");
assert.notEqual(homeRevision("k", 1, 1, "s"), homeRevision("k", 1, 2, "s"), "a Settings save checks again");
assert.notEqual(homeRevision("k", 1, 1, "s"), homeRevision("k", 2, 1, "s"), "a paths save checks again");
// a sign-in server change checks again
const signIn = { endpoint: "127.0.0.1:8080", preset_id: "p1", since: "7" };
const external = { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: null };
assert.notEqual(serverKey(stopped, external, signIn), serverKey(stopped, external, null), "the sign-in server is recognised, or stops being");
assert.notEqual(serverKey(stopped, external, signIn), serverKey(stopped, external, { ...signIn, since: "8" }), "a restarted sign-in server checks again");
assert.notEqual(serverKey(stopped, external, null), serverKey(stopped, null, null), "a server Home does not manage starts or stops");
assert.notEqual(serverKey(stopped, null, null), serverKey({ ...stopped, id: 4, phase: "starting" }, null, null), "Herd's own server starts");
assert.notEqual(homeRevision("k", 1, 1, serverKey(stopped, external, signIn)), homeRevision("k", 1, 1, serverKey(stopped, null, null)));
const { SystemSection } = await load("src/pages/Doctor.tsx");
const hardware = { gpus: [], cpu_name: "Example CPU", platform_family: "windows", os_name: "Example OS", os_version: "1.0", memory_bandwidth: null, gpu_name: null, gpu_memory_bytes: null, gpu_gtt_bytes: null, gpu_integrated: null,
  total_memory_gb: 80, used_memory_gb: 20, free_memory_gb: 60, system_memory_gb: 64, gpu_carveout_gb: 16, memory_pressure: "normal" };
const system = renderToStaticMarkup(createElement(SystemSection, { hardware, engine: "llamacpp" }));
assert.match(system, />System</);
assert.match(system, /Example CPU/);
assert.match(system, /Example OS/);
assert.match(system, /16 GB GPU carve-out/);
console.log("home page: ok");
```

`test-source-text.mjs`:

```js
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const src = fileURLToPath(new URL("../src/", import.meta.url));
function* sources(dir) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) yield* sources(path);
    else if (/\.(ts|tsx)$/.test(name)) yield path;
  }
}
const misdecoded = [];
for (const path of sources(src)) {
  const text = readFileSync(path, "utf8");
  if (text.includes("\u00C2") || text.includes("\uFFFD")) misdecoded.push(path.slice(src.length));
}
assert.deepEqual(misdecoded, [], "source text decoded wrongly (a stray U+00C2 or U+FFFD)");
console.log("source text: ok");
```

- [ ] **Step 2: Run** `node scripts/test-home-page.mjs` and `node scripts/test-source-text.mjs` in `desktop`. Expected: both FAIL; the source text check names `pages/Presets.tsx`, whose separator reads "Â·".
- [ ] **Step 3: Implement `Home.tsx`, update the store, sidebar and routes, fix the texts, delete the old pages and update their tests and the docs.** In SDD-02 FR-34, replace "the Server page checks with `replacing_current` set and shows what a restart would start beside the running launch" with "Home checks with `replacing_current` set while Herd's own server, or the sign-in task's server Herd recognises, runs and shows what a switch would start", "neither marks the locked fields, nor describes" with "neither marks the Options fields as errors, nor describes", and "While a launch form is open the desktop polls it every 5 s" with "While Home is open the desktop polls it every 5 s".
- [ ] **Step 4: Run the full checks**

Run in `desktop`: `npm test` and `npm run build`; in `desktop/src-tauri`: `cargo test --locked`; then, in `desktop`:

```bash
grep -rn "\"models\"\|\"server\"\|\"presets\"\|\"dashboard\"" src
grep -rn "Server page\|Models page\|Presets page\|Dashboard" src src-tauri/src ../README.md ../docs/windows-autostart.md ../docs/windows-serving.md ../docs/settings-and-paths.md
grep -rn "ServerContextSummary\|MemoryContextEstimate\|useContextCapacity\|StatusHero" src
grep -rn "badge" src
```

Expected: all tests pass and the build succeeds; the first grep finds no `setPage` call or `Page` value naming a removed page; the second and third find nothing; the fourth finds only the generic names `badge`, `data-badge`, `badgeLabel` and `setupBadges`. Read FR-34 in SDD-02 once more: it names Home, not the Server page, for the polls and the restart preview.

- [ ] **Step 5: Run the repository checks** with `/herd-checks`. Expected: pass.
- [ ] **Step 6: Commit**

```bash
git add -A desktop/src desktop/scripts desktop/src-tauri/src CLAUDE.md README.md docs/windows-autostart.md docs/windows-serving.md docs/settings-and-paths.md docs/linux-feature-parity.md docs/sdd/SDD-02-herd-release-hardening.md docs/ui-ux-follow-ups.md
git commit -m "Replace Dashboard, Models, Server and Presets with Home"
```

## Native acceptance (after Task 13, on the Windows workstation)

Not automated; recorded in `docs/ui-ux-follow-ups.md`:

- Open Herd: the last started model is on top; **Start server** starts it, and the progress steps appear in order.
- Pick another model: it moves to the top, its row's state matches the top card's fresh check, and Start starts it.
- An unmeasured model with no proven shortfall shows "not measured yet" and **Measure**, never a red banner with no way out.
- A model whose file is verified for the first time shows Checking with the provider's progress for as long as the verification runs, and then its real state.
- With Herd's own server running, rows read "if you switch"; selecting another row puts it in the top card with the running server still shown, and Start there checks, stops, then starts it, and the card shows the values the Start chose. A switch whose Start is refused after the stop offers **Start the previous configuration**, and nothing restarts by itself.
- With the sign-in task's server running, Home opens on the Running card, owned by Herd's sign-in task, and rows read "if you switch", those on its port included. Start on another row checks, shows "Stopping the sign-in server…", ends the task, waits for the port, then starts the row and shows the values the Start chose; the Running card then shows Herd's own server, and the task stays stopped until the next sign-in or until it is run from Task Scheduler. **Stop** on the sign-in server's Running card ends the task. A switch whose replacing check refuses leaves the sign-in server running. This check waits for other work. Herd's half, the launcher's graceful stop, has landed; until the launch policy provider side that releases the launch's reservations in that stop has landed too, the Start after Stop task can be refused because the stopped launch still holds its reservation, and the switch then ends with **Start the previous configuration**, which starts the bound preset from the desktop but will probably be refused for the same reason.
- With a server on the bound preset's port that Herd does not recognise as the sign-in task's (for example a llama-server started by hand, from another folder or from the same engine program), rows on that port show the one Setup banner naming the port, rows on other ports show their fit, and no row reads "if you switch".
- With the sign-in task's server running, read Herd's real task from the desktop user's standard (not elevated) token: its principal uses `InteractiveToken` and `LeastPrivilege`, `GetInstances(0)` on it returns exactly one instance, and that instance's `EnginePID` is the launcher's process id, the parent of the engine listening on the bound preset's address: the process with that id has the image of the binding's `exe_path` and the command line `--serve-preset "<bound id>"` after the program, as `launcher_arguments` writes it. Record the Windows build number, and that the desktop's own token sees the instance.
- With Herd's task registered outside Herd with `RunLevel` `Highest` and running, read it from the desktop user's standard (not elevated) token: record whether `GetInstances(0)` returns its instance and whether Home recognises its engine; if it does, a switch's Stop task ends it, or the card shows the stop's error and nothing starts. Record the Windows build number, then register the task from Herd again.
- While Herd's task runs but its launcher does not hold the bound preset's port (for example while it still waits for its model and engine files), Herd's launcher program started by hand with `--serve-preset` for another saved setup on the bound preset's address, whose files are present, and serving on that port leaves rows on that port the one Setup banner naming the port, no row reads "if you switch", and the task is not stopped. This uses another saved setup because, while the task's own launcher waits for the bound preset's missing files, a launcher started by hand for the same preset waits for the same files; the unit test covers the same-preset case through the instance's process id (`Some(Some(31))` in `only_the_engine_program_started_by_the_running_tasks_launcher_is_the_sign_in_engine`).
- With another program on Herd's port, the top card and the banner show one Setup problem with the program's port, and **Check again** clears it once the port is free.
- **Open chat** on a running llama.cpp server, then **Copy API key**: the key pasted into the chat page's prompt is accepted.
- The log panel opens when a start begins. **Pop out** opens one log window with the recent history, a second click focuses it, **Clear** in either window clears both, and **Stop** shows Stopped, not a failure.
- No raw byte counts anywhere; "Chosen automatically" and the marks inside Options are not rose.
- A missing engine program, and an unverifiable key on a non-loopback launch, each show as one Setup problem with its fix, before Start is clicked.
- **Check again** or **Try again** shows "Checking again…" until the answer arrives, and the top card shows the time of its answer.
- Every model row and saved setup shows its GGUF or MLX tag.
- After a refusal's action changes a Settings value, the Options fields' placeholders show the new Settings value without reopening Home.
- With a provider that marks a badge control, saved setups and the top card show the chosen option's label as a neutral badge, under every row state; free Herd shows none. The flag is in the Task 1 tag, but no provider marks a badge control yet, so this stays open until one does.
- Background checks for every row do not make the app laggy; how long a full pass takes is recorded.
- On Linux and macOS, at their own acceptance: with Herd's auto-start job serving, and again with Herd's own server running, **Pop out** shows the same lines as Home's log panel. The log window picks its log source from its own port poll, which does not follow the configuration Home shows, so until this passes it can show another log than Home there. Windows does not depend on it, since Home recognises the sign-in server there without the port poll.
- The log window runs under the main window's capability (`capabilities/default.json` lists both windows). With the log window popped out, a second **Pop out** focuses it, **Clear** in the pop-out clears both windows, and live lines keep arriving in it. A narrower capability of its own for the log window waits for this check.

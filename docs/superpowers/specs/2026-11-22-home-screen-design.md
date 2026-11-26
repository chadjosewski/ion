# Home screen redesign

Status: drafted 2026-11-22; amended on 2026-11-25 and 2026-11-26 with the owner's later decisions (see Decided by the owner). The launch policy provider work Home relies on has landed; the Home build follows this amendment.

## Why

The owner finds the desktop app confusing:

- Starting a model takes three tabs. **Select** on Models quietly sets the server's model and stays on Models; you have to know to open Server. **Launch** on Presets jumps to Server by another route.
- The tab order (Dashboard, Models, Server, Presets, Doctor, Settings) puts "start a server" between two tabs that both feed it.
- Between clicks it is not clear what is happening or what to do next. A launch check that refuses looks like a frozen page: during an earlier hands-on test the last-selected model (Llama-3.3-70B) had no measured profile, every check refused with a red banner, **Check again** repeated it, and the only way out was to pick another model. The banner and the context box contradicted each other ("the available budget is known" against "Estimated memory fit: Unavailable"), and budgets were shown as raw byte counts.
- Large areas of the screen carry little: the Dashboard's three cards and system panel, the Server page's two-column layout with an empty log.

What the owner wants, in their words: open Herd, see the previously selected model, click **Start server**. To use a different model, select it and click **Start server**, all from one screen, without wasted screen space.

## Goals

1. One **Home** screen replaces Dashboard, Models, Server and Presets. The sidebar has Home, Doctor and Settings.
2. The model that **Start server** will start is always on top (layout A, chosen by the owner). Your models are listed below it.
3. Every row says, before you click, whether the model fits now and what Herd would choose, using the row states below.
4. Every click gives visible feedback on the same screen: checking, checking again, starting (with its steps), running, stopped, refused (in words, with the next thing to do).
5. Saved setups (today's presets) appear under their model, not on their own tab.
6. The server log is always available for monitoring: a panel on Home and a pop-out window.

## Non-goals

- **Measure this model.** The button appears now (state "Not measured"), but the in-app measuring run is a separate project designed after this one. Until then the button explains how a model gets measured.
- No change to Doctor or Settings beyond the sidebar and links that pointed at removed pages.
- No change to what a launch policy provider decides. The launch policy (SDD-02 FR-34) keeps every rule; this redesign changes when checks run and how their answers are shown. Herd's own checks change in three ways: its core refusals carry the `provider_failure` and `setup` limit names (with a new `engine` finding on the watch refusal); `check_launch` reports setup problems as refusals (see Row states); and a replacing check with no server in Herd's own slot names the sign-in task's server as the one the launch replaces, when Herd recognises it (see Switching from the sign-in task's server).
- No new design system or framework. React 19, Tailwind v4 and the one Zustand store stay.
- No headless or web admin surface (SDD-03 is separate). Nothing here should make one harder.

## Anti-goals (a failure even if it technically works)

- A row that claims "fits" when Start would refuse, or a Start button enabled for a launch that is refused.
- A page that looks idle while something is happening, or that keeps showing an answer for a model or configuration that is no longer selected.
- Raw byte counts, internal field names (`model_path`) or limit names (`reduced_context`) as the main message.
- Background checks that make the app laggy, or that read several large model files at once.
- Stopping a running server for a switch whose new launch is already known to be refused.

## Constraints

- Desktop contracts in `docs/conventions.md` hold: zinc neutral, sky actions and navigation, cyan healthy or running, orange warnings and transitions, rose errors and destructive actions; inline two-step confirmations (never `window.confirm`); the Tauri IPC seam in `src/api/tauri.ts`; one store; page selection through state.
- Launch policy surface rules (SDD-02 FR-34): Start is disabled by a refusal that is not transient; a refusal is a decision, not an error; proposals Herd applied are shown with their reason; the restart preview while a server runs; recheck tokens and the 5 s / 15 s polls.
- Free Herd (no launch policy providers, every macOS MLX build, Linux without providers) has no fit information. Home must work there: rows show size and format only, and Start behaves as today, except that a refusal from the top card's check disables it: a setup refusal shows the Setup banner, and any other refusal (for example from this computer's launch policy) shows Doesn't fit with its text. While Herd recognises the sign-in task's server, the top card's Start switches from it, as below.
- Model storage: models are on local disks, the expected case. The design must not depend on where they are; a model on a network share works, with a slower first check.
- Public and private sources stay separate. The public app learns everything from launch checks and control descriptors; it does not read private measurement tables, and public code, tests and docs contain no provider's own labels or values.

## Approaches considered

1. **Rearrange existing parts, live check only for the model on top.** Rows show only cheap facts (measured or not, last result). Cheapest, but rows go stale and you still click a model to learn whether it fits. Rejected: it does not give "see what fits before you click".
2. **Live check for every row, in the background (chosen).** Herd checks each model when Home opens and again when a recheck could change the answer, one model at a time, with each model file verified once and trusted until it changes. This is the screen the owner described; with local disks and the file-trust change, a check after the first pass is a memory reading plus arithmetic.
3. **Rebuild the frontend from scratch.** Rejected: launch checks, logs and downloads work; the arrangement is the problem.

The owner chose approach 2 on 2026-11-22 and accepted the weaker file proof that comes with it (below).

## Design

### Layout (owner chose layout A)

```text
Home      ┌──────────────────────────────────────────────────────────────┐
Doctor    │ GPU 0 21.3/24 GB free · GPU 1 15.8/16 GB · RAM 41/64 GB      │  hardware: one line
Settings  ├──────────────────────────────────────────────────────────────┤
          │ Last used                                                    │
          │ Meta-Llama-3.1-8B-Instruct Q4_K_M  GGUF   [ Start server ]   │  top card
          │ ✓ Fits · context 32,768 chosen automatically · GPU 1         │
          │ ▸ Options (context, GPU layers, extra arguments)             │
          ├──────────────────────────────────────────────────────────────┤
          │ Your models                                   [ + Download ] │
          │ Llama-3.1-8B      GGUF  4.9 GB  ✓ fits · context 32,768  sel │
          │ gpt-oss-20b       GGUF 12.1 GB  ✓ fits · context 32,768      │
          │ Qwen3-30B-A3B     GGUF 18.6 GB  ◐ tight · context 8,192      │
          │   └ CPU long-context  [badge]  (saved setup)                 │
          │ Llama-3.3-70B     GGUF 39.6 GB  ○ not measured yet [Measure] │
          └──────────────────────────────────────────────────────────────┘
```

Figures are illustrative. The live mockup the owner picked is kept with the brainstorm notes. The Llama-3.3-70B row shows Not measured only when no proven shortfall refuses it (see Row states).

- **Top card.** The configuration Start will launch: model, its format, saved setup name if any, its setup badge if a provider supplies one, and the check result in one line. **Options** folds the launch fields (context, GPU layers, threads, extra arguments, extension controls, host and port) and is closed by default. A value an advisor chose shows "chosen automatically" with its reason, in neutral or cyan styling, never error styling. The same holds for every finding of an admitted decision, including the marks shown inside the Options fields: rose marks only a refusal that is not transient. Settings values shown as placeholders in the Options fields reload when Settings change, for example after a refusal's action patched Settings.
- **Model list.** One row per model in the models directory, with its saved setups indented under it. Each row shows the model's format (GGUF for llama.cpp, MLX for MLX) and its size in GB. Clicking a row or setup moves it into the top card (it does not start anything). While a server Home can switch from runs (Herd's own, or the sign-in task's server Herd recognises), selecting another row puts it in the top card as what a switch would start; the running server stays shown on the card, with **Stop**, and selecting its row again shows the Running card. **+ Download** opens the existing download panel inline above the list, keeping its preparing / progress / result / error feedback. Models still downloading or incomplete, model deletion with its confirmations, and the models folder's total size with its link to Settings move here from the Models page.
- **Hardware line.** Replaces the Dashboard cards and system panel. Detail (CPU, OS, carve-out) moves to Doctor.
- **No second memory estimate.** Home shows neither the Server page's context box (`ServerContextSummary`) nor the per-row memory-fit estimate (`MemoryContextEstimate`), with or without a provider: with one, the context comes from the decision's launch record, so no box can contradict the check; free Herd keeps only the model's own context line.

### Which configuration a row checks

- A model row checks **that model with the options last used for it**, or blank fields if it was never started, so automatic values apply where an advisor offers them.
- A saved setup row checks the setup exactly as saved.
- The top card checks what its Options currently hold, as the Server page does today.

**Last used (builder's call made by the designer).** Herd keeps two records, written by the desktop app only when it starts a server whose launch was admitted:

- the last started configuration (model path, options, setup id if any), which fills the top card when Home opens;
- per model, the options last started with it, which a model row checks.

The sign-in launcher (`--serve-preset`) writes neither. It stays a reader of settings and presets, so there is still only one writer. If a server is already running when Home opens (sign-in task or otherwise), the top card shows that server as Running, whatever the record says. While a server Home can switch from runs, selecting another row puts it in the top card as what a switch would start; the running server stays shown, with **Stop**. When a server starts, the selection is cleared, so the card shows Running. On first run the top card falls back to the default preset, then to the first model. Deleting presets leaves the record in place; a setup id that names no preset any more is ignored.

### Row states

| State | Shown when | Row | Top card's Start |
| --- | --- | --- | --- |
| Checking | No answer yet for this configuration; a transient refusal younger than 30 s; or a transient refusal marked `checking_files`, however long the file check takes | spinner, "checking fit…" or the transient headline (for `checking_files`, the progress) | disabled, labelled "Checking…" |
| Fits | Admitted, no `reduced_context` finding | "✓ fits · context N" (N from the launch record) | enabled |
| Tight | Admitted with a `reduced_context` finding | "◐ tight · context N", the finding's text in the top card | enabled |
| Doesn't fit | Refused, not transient, not one of the categories below | "✕ doesn't fit" plus the first finding's text | disabled; the decision's actions shown as buttons |
| Not measured | Refused with an `unmeasured` finding | "○ not measured yet" | replaced by **Measure this model** |
| Can't check | Transient refusals for 30 s, counted from the first one without `checking_files` since the last one with it; or a refusal the core marks `provider_failure` | "Couldn't check: the headline", **Try again** | disabled |
| Setup problem | A refusal whose finding carries `setup` (Herd's own checks below, registration and machine policy), or a check that fails with an error | "—" when the banner shows this row's text; otherwise "Setup problem: <text>" with **Check again** | disabled; one banner above the list with the fix, **Check again** and a link to Settings, when every setup problem shown has the same text |
| No fit information | Free Herd: no provider checks launches | size and format only | enabled, as today, unless the top card's check refuses |

**Categories are finding limit names, not text (designer's call).** The `limit` field already exists on findings, so none of this changes the launch policy surface version. Home never parses headline or finding text, and never prints a limit name.

- `unmeasured` (provider): no measured profile covers this model and shape. A model no profile covers reads Not measured only when nothing proves it cannot fit; when the provider proves a shortfall, the row reads Doesn't fit with that shortfall.
- `reduced_context` (provider, on an admitted decision): the advisor chose a context below the largest it would choose with more free memory. The finding's text says why, in words.
- `checking_files` (provider, on a transient refusal): a model file is still being verified. The refusal's headline says how far the check has got. Home keeps the row Checking for as long as each re-check returns such a refusal, and starts its 30 s give-up again at the first transient refusal without it.
- `provider_failure` (core): a provider panicked, returned a decision that failed validation, was cancelled, or asked for a watched start without a registered watch. Herd's core already builds these refusals; it adds the limit name.
- `setup` (core): a problem with this computer's setup, or with the launch's own address, port or key option. Herd's core marks registration problems, missing required extensions and untrusted machine policy files with it, and `check_launch` now runs Herd's own setup checks before any provider, in the order a start meets them: the bind address, the launch's own API key option, the port (unless Herd's own server holds it, or, for a replacing check, the sign-in task's server Herd recognises), the engine program and Herd's own key file. The first failure is a refusal with one `setup` finding, neither transient nor blocking a save, and no provider is asked. Start keeps its own errors for these checks; a port taken between the check and Start is still a start error. The address, the port and the key option belong to each configuration, so setup problems can differ between rows: one banner covers them when they share a text, and any other setup row shows its own text.

A provider that does not set its limit names still works: its refusals show as Doesn't fit and its admits as Fits. The conventions are added to SDD-02 FR-34 as optional provider limit names.

**Wording in findings.** Herd shows the finding's text as written; it does not compute shortfalls. Providers write their findings in words and GB ("needs about 6 GB more GPU memory on GPU 1"), not byte counts. Home's own figures (sizes, the hardware line) use GB with one decimal.

**Free Herd.** With no provider checking launches, rows run no checks. The top card keeps a check: Herd's setup checks, so a taken port or a missing engine shows as Setup problem, with its banner, before Start is clicked. Otherwise the check admits, unless this computer's launch policy refuses the launch, and Start behaves as today, except that it switches from the sign-in task's server when Herd recognises it.

### Background checks

- When Home opens, Herd queues a check for every row, top card first, then rows in list order. One check runs at a time.
- A row is checked again when its answer could change: the recheck key from `launch_recheck` moves, the hardware changes, Settings or paths are saved, Herd starts or stops a server, the running server Home sees changes (the sign-in task's server starts, stops or is recognised), the row's configuration changes, or the window regains focus. The existing 5 s token poll and 15 s hardware poll drive this, as they do for the Server page.
- Answers are kept per configuration (the form part of the existing `checkKey`, which includes whether the check replaces the running server). When only a recheck trigger moves and the configuration is unchanged, the row keeps its last answer with a small "rechecking" mark until the new answer arrives, as `useLaunchCheck` does today, so rows don't flicker. When the configuration itself changes, the row shows Checking.
- **Check again** and **Try again** show "Checking again…" until the answer arrives, even when it is unchanged. The top card shows the time its answer was checked, and each row carries its own check time on hover.
- Start always uses the top card's own fresh check: Start is enabled only by an answer for the current configuration and current trigger revision. A row's kept answer never enables Start, and an answer to a replacing check (a preview) never enables a plain Start: it enables only a switch's Start, which then makes its own fresh check. While an Options edit has not yet been checked, the top card shows Checking.
- While a server Home can switch from runs, rows are checked with `replacing_current` set and labelled as what a switch would start ("fits if you switch"). Home can switch from Herd's own server (one this app started, in Herd's server slot) and from the sign-in task's server once Herd recognises it (see Switching from the sign-in task's server). Any other running server (one Herd does not manage, or the sign-in task's server where Herd cannot recognise it) is not switched: rows are then checked on the live budget and carry no "if you switch" label, and a row on the port that server holds is a Setup problem, because a Start there would fail (its text names Herd's sign-in task as a possible holder). The running server's own row shows Running.
- After a server starts or stops, every row is checked again.
- While a Start or a switch is under way, from the click until the server has started or the start has failed, the queue starts no new check.
- Checks never block the UI thread or each other's display. A slow check shows Checking on its row only.

**Switching (Start on another configuration while a server Home can switch from runs).**

1. Herd makes a fresh replacing check (`replacing_current` set), never the kept row answer.
   - A transient refusal: nothing stops. The top card shows Checking with the headline, and Herd checks again every 2 s, for at most 30 s; then it stops retrying, stops nothing, and the card shows that configuration's own check state: Can't check, or Checking with progress while its answers carry `checking_files`.
   - A refusal that is not transient: nothing stops; the card shows the refusal.
   - An admit (with or without a watch): Herd stops the running server (Herd's own through its Stop, the sign-in task's through Stop task, below), then starts the new configuration. While it stops, the card shows the stop in progress.
2. After the stop, the Start's own decision is the real one, made on the budget the stop released.
   - A transient refusal: Herd starts again every 2 s, for at most 30 s counted from the Start's own first transient refusal; then the card shows Can't check with the headline and **Start the previous configuration**.
   - A refusal that is not transient, or a start error (for example a port that another program took in between): the card shows it, with **Start the previous configuration**, which starts the configuration that was running before the switch. After a switch from the sign-in task's server, that is the preset the task is bound to, started from the desktop as Herd's own server; the task itself stays stopped. Nothing restarts by itself.
   - Started: the card shows the values from the Start's own launch record, which may differ from the preview's.

**Switching from the sign-in task's server (owner decision 2026-11-25).** After sign-in, the sign-in task (the `--serve-preset` launcher, scheduled per user) runs the preset it is bound to, and its server holds that preset's port. Home treats that server like a switch: rows are checked as "if you switch", and Start on another row stops it and then starts the new configuration, with the check, stop and start steps above.

- **Recognising it.** Herd counts the server on the bound preset's address as the sign-in task's only when all of these hold: Herd's task binding names a preset that is still saved, and the address is that preset's host and port; the TCP listener on that address and port belongs to a process whose program is the engine program Herd's Settings resolve to; Herd can read that process's creation time; that process was started by the task's launcher (its parent process runs the program the task binding names, is not the desktop app itself, and is older than the engine); and Task Scheduler reports Herd's own task running, with exactly one running instance, whose process is that parent. The scheduler call is slow, so Herd asks it at most once per listening process (its process id and creation time) and keeps the answer; while the scheduler cannot be read, Herd asks again at most every 30 seconds, and the port stays a Setup problem meanwhile. Anything else on the port stays a Setup problem: another program, a llama-server started by hand (even from the same engine program), a process Herd cannot identify, or the task's server on a computer where Herd has no such proof. This build has the proof on Windows only; on Linux and macOS the sign-in task's port stays a Setup problem, as before.
- **What a check is told.** A replacing check with no server in Herd's own slot names the recognised engine process (its process id and creation time) as the server the launch replaces, so a launch policy provider can answer "if you switch". It carries no launch record: the launcher keeps none the desktop can read, and a record Herd assembled now could differ from what the launcher started. For such a check Herd's setup checks skip the address that server holds (the same port, on the same host or where either side serves on every address), as they skip the port of Herd's own server; a check that does not replace it still reports the port, because a plain Start there would fail. A row on the same port but another address is checked as usual, so another program holding it stays a Setup problem.
- **Stopping it.** Herd ends the task through the existing Stop task path for a switch from the sign-in task's server, whether or not it still recognises the engine at that moment (only when it cannot read the task's binding or the saved setups, which give the address to wait for, does it stop nothing and show that error), then waits at most 10 seconds for the engine process it recognised (if any) to exit and for the bound preset's port to be free. The card shows "Stopping the sign-in server…" meanwhile. Herd never stops it for a launch whose replacing check refused or stayed transient.
- **Races.** The server exits, or the task stops, between the check and the stop: Stop task finds nothing running, the port is free, and the Start's own decision is the real one. The task restarts in between: Stop task ends it whatever its process is, Herd then waits for the bound preset's port to be free, and again the Start decides. Herd cannot read the listener, the process or the scheduler at the moment of the stop: it still calls Stop task and waits for the port, so a server it could not read never runs beside the new one. A process id that another program reuses has another creation time, so Herd never takes that program for the engine. The stop is Stop task's: it signals the per-user stop event that every `--serve-preset` launcher of this user creates, then ends the task through Task Scheduler if it has not stopped, and it never ends a process by its id. That event is shared, so a switch from, or a **Stop** of, a running sign-in task also stops any other `--serve-preset` launcher this user runs in the same session (owner decision 2026-11-26); while Herd's task is neither queued nor running, Stop task signals nothing. Herd's own launcher program started by hand, or by any other scheduled task, is not the process Task Scheduler reports for Herd's task, so its engine is not recognised and its port stays a Setup problem. A stale instance the scheduler still reports could match only if the task's launcher had exited and its process id were reused by such a launcher while the scheduler still reports the old instance; Herd relies on the scheduler holding its action's process until the instance ends. A scheduler that loses track of a running launcher leaves the port a Setup problem, or ends a switch in the stop's error. The engine has not exited, or the port is still taken, at the end of the wait: the card shows the stop's error, and nothing starts. The 3 s poll can lag a sign-in server that has just started or stopped: until it catches up a row can show Setup problem or "if you switch" one poll late, and the Start's own fresh check decides.
- **After the switch.** The Running card shows Herd's own server as the owner. The sign-in task stays stopped until the next sign-in, or until the user runs it from Task Scheduler; Home does not restart it.
- **Dependency.** Stop task used to end the launcher before it released what its launch reserved with a launch policy provider, so a provider could still count the stopped server and refuse the Start that follows. Herd's half of the fix has landed with the Windows graceful stop: Stop task asks the launcher to stop, and the launcher ends its engine and lets launch policy extensions finish their end-of-launch work before it exits (a launcher that does not stop in time is still ended, and gets no end-of-launch call). Until the provider side that releases the launch's reservations in that work has landed too, a switch from the sign-in task's server can end in that refusal, with **Start the previous configuration**, which is likely to be refused for the same reason. Its native acceptance waits for that work; the unit and frontend tests do not.

### Model file trust (owner accepted a weaker proof)

Before this work, a launch policy provider re-read a whole model file to prove it is the file its measurements were made with, and the proof expired after 60 seconds, so checks kept re-reading large files.

Change: a provider verifies each file once per app run and trusts that result until the file's size or modification time changes (and for the engine program the same, as the recheck key already does). This trades the 60-second re-read for a cheaper identity check. The owner accepted on 2026-11-22 that this no longer catches a file replaced with one of identical size and modification time. The change and the owner's acceptance are recorded in the provider's own plan.

A long first verification (a large file, a slow disk) keeps running in the background. Checks that need it get a transient refusal marked `checking_files`, whose headline shows the progress, so the row shows Checking with that progress instead of turning into Can't check. A model already verified or rejected is answered at once and never waits behind another file's verification.

### Measure this model (interim)

Until the measuring project lands, **Measure this model** opens an inline panel with fixed public text: "Herd can only promise a fit for models your launch policy provider has measured. This model hasn't been measured yet." Below it, the `unmeasured` finding's text from the provider, which may say how measuring is done. The public build names no private tooling.

### Launch policy provider work (landed before Home is built)

These changes are in the launch policy provider, not this repository. They are implemented, because background checks for every row without them would re-read large model files every 60 seconds, which is the "laggy" anti-goal:

1. File trust per app run until size or modification time change, with a long first verification running in the background and shown as Checking with progress (above).
2. The `unmeasured`, `reduced_context` and `checking_files` limit names.
3. Finding texts in words and GB.
4. Scoring for replacing checks, so that a row checked while a server Home can switch from runs reads "fits if you switch" with the values a switch would choose, or a short transient refusal while the budget moves, never a silent admit.
5. A slow recheck-token call never marks admission busy for checks or starts.
6. One reading of free memory for each decision on a user's own setup, so a check and a Start of the same setup agree.

The provider takes Herd's limit-name constants and the setup badge flag from the public tag created after Home plan Task 1. Home does not ship with a fallback mode that checks only the top card.

### Setup badge

A launch policy provider may mark one of its launch-scope choice controls as the setup badge. Home then shows the label of the chosen option, or of the control's default when the setup leaves it unset, as a small neutral badge beside each saved setup's name and on the top card. The provider supplies the label; public Herd renders it as a generic badge and contains no labels of its own. A stored value that matches no option shows no badge. Free Herd, with no provider controls, shows no badge. The value is edited through the provider's controls in the top card's Options (the existing `ExtensionControls`). The badge does not depend on the row's check, so it stays the same under every row state. The badge flag is part of the public launch policy tag created after Home plan Task 1, so the provider's one pin move to that tag brings it; the flag is optional, and a provider that never sets it builds and behaves as before. No provider marks a badge control yet, so until one does no badge shows.

### Starting, running, stopping

- **Start server** on the top card starts it. The card turns into a progress card on the same screen: checking fit ✓ → starting engine → loading model → ready, driven by the existing lifecycle events and health probe. Failures stay on the card with the reason and the log open. An engine exit that follows the user's own **Stop** shows Stopped, not a failure, whatever its exit code.
- **Running:** the card shows model, endpoint, context (from the running server's launch record; the sign-in task's server has none, so no context is shown for it), **Open chat** with **Copy API key** (llama.cpp) or **Connect a chat client** (MLX), and **Stop**. **Copy API key** asks Herd's backend to put Herd's own engine key on the system clipboard, for the chat page's key prompt; the key never reaches the page, a URL or the log. When the launch passes its own key option, the card says so instead of copying. (Builder's choice; the owner may overrule it.) For the sign-in task's server, the owner line reads "Started by Herd's sign-in task", and the button still reads **Stop** but ends the task through Stop task. After a switch from it, the card shows Herd's own server as the owner, and the sign-in task stays stopped until the next sign-in or until the user runs it from Task Scheduler.

### Server log (owner decision 2026-11-22: panel and pop-out)

- **Panel on Home.** A **Server log** panel fills the lower part of Home. It opens by itself when a start begins and stays open while the server starts, runs, and after it stops or fails, so the last lines stay readable. It has **Clear**, a collapse toggle and **Pop out**. It follows new lines unless you've scrolled up, and resumes following when you scroll back to the bottom. The model list scrolls above it. With no server and no lines, the panel is collapsed to its title bar. While the sign-in task's server runs (one Herd recognises, or Herd's auto-start job on Linux), the panel shows that server's log from the auto-start log file.
- **Pop-out window.** **Pop out** opens the log in its own window (native title bar, resizable, its size remembered while Herd runs), which you can put beside Herd or on another monitor. A second click focuses the existing window instead of opening another. The panel on Home stays available; both show the same lines, and **Clear** in either clears both.
- **History.** Herd's backend keeps the last 500 log lines (the limit the desktop uses today), including Herd's own `[herd]` lifecycle lines, so a window opened mid-run, or reopened, shows recent history instead of starting empty. Classification stays content-based (`[herd]` lifecycle lines, errors, warnings), as today.
- **Save as setup** on the top card replaces "Save current config as preset"; when the card holds a saved setup, **Save setup** writes the edited Options back to it. **Set as sign-in default**, **Edit** and inline-confirmed **Delete** move to a setup row's menu.

### Navigation and removed pages

- Sidebar: Home, Doctor, Settings. Home is the start page.
- Links and texts that pointed at Models, Server or Presets (Dashboard quick actions, "Check the Server page", "No models available. Download one from the Models page first.") are updated or removed, in the app and in the repository's docs.
- The store's `page` values for removed pages go away; a `setPage` call with an old value opens Home.

## Decided by the owner

- One screen; layout A; Doctor and Settings stay separate (2026-11-22).
- Row states as listed, including **Measure this model** for unmeasured models (2026-11-22).
- Redesign first; Measure this model is a later, separate project (2026-11-22).
- Approach 2, background checks for every row, with the weaker file proof (2026-11-22).
- A server log panel on Home, open while a server starts or runs, plus a pop-out log window (2026-11-22).
- Build Home after the native testing then under way (2026-11-22).
- The launch policy provider's UI needs are built once, as part of Home: its controls in Home's Options, and the hands-on findings of that testing (progress during checks, "Chosen automatically" in neutral styling, no raw byte counts, refusals with a next step) (2026-11-22).
- Models now live on a local drive; local disks are the expected case (2026-11-25).
- The provider work listed above lands before Home ships, and is implemented: file trust per app run with background verification shown as Checking with progress, the provider limit names, texts in words and GB, scoring for replacing checks, the recheck-token fix and one reading for user setups (2026-11-25).
- A model file still being verified is marked `checking_files`; Home keeps such rows Checking without the 30 s give-up, and applies the give-up again from the first transient refusal without it (2026-11-25).
- Home plan Task 1 is merged alone and tagged `launch-policy-v1.5`; the provider takes its limit names from that tag (2026-11-25).
- The setup badge flag is part of Home plan Task 1, so `launch-policy-v1.5` carries every addition Home makes to the launch policy surface and the provider moves its pin once (2026-11-25).
- Switching while Herd's own server runs is check, stop, then start, as described under Switching (2026-11-25).
- The sign-in task's server is treated like a switch: once Herd recognises it, rows read "if you switch", and Start on another row checks, stops it through Stop task, then starts, as described under Switching from the sign-in task's server. A row reads "if you switch" only while Home can switch from the running server; any other holder of a row's port is a Setup problem (2026-11-25).
- After a failed switch, Home offers to start the previous configuration again; nothing restarts automatically (2026-11-25).
- Herd's core reports port, bind address, API key and engine program problems as `setup` refusals from `check_launch`; a port taken after the check stays a start error (2026-11-25).
- Saved setups show a setup badge whose label the provider supplies; public Herd renders it generically, contains no labels of its own, and shows none without a provider; the value is edited through the provider's controls in the top card's Options (2026-11-25).
- The remaining hands-on findings are part of Home: neutral marks for admitted findings inside Options, Open chat with the API key, a GGUF/MLX tag, a check for mis-decoded text, Settings placeholders that reload, visible feedback and a time for a recheck, no contradicting context box, no limit names printed, and SDD-02 FR-34 describing Home's polls (2026-11-25).
- Only the launcher the scheduled task started may be recognised (2026-11-26).
- A switch from, or a **Stop** of, a running sign-in task goes through Stop task as it is: its shared stop event also stops any other `--serve-preset` launcher this user runs in the same session, and no process is ended by its id (2026-11-26).

## Left to the builder

- Component breakdown, which existing components are reused or split, and file layout.
- Exact copy for each state, within the rules above (plain words, GB not bytes, a next step for every refusal).
- Where "last used" is stored (settings file field or its own small file), keeping the existing path rules in `docs/settings-and-paths.md`.
- Queue implementation (frontend scheduler over `check_launch` or a backend queue), provided one check runs at a time and the UI stays responsive.
- How **Copy API key** reaches the clipboard, provided the key never crosses IPC to the webview (the owner may overrule the choice).
- Test plan: frontend checks in `scripts/test-*.mjs` for row-state mapping and stale-answer suppression; Rust tests for any new command or stored field; `npm run build` and `cargo test --locked`.

# Home screen redesign

Status: draft for owner approval, 2026-11-22. Build after the SP8 checkpoint, as the UI part of SP8 Phase 4.

## Why

The owner finds the desktop app confusing:

- Starting a model takes three tabs. **Select** on Models quietly sets the server's model and stays on Models; you have to know to open Server. **Launch** on Presets jumps to Server by another route.
- The tab order (Dashboard, Models, Server, Presets, Doctor, Settings) puts "start a server" between two tabs that both feed it.
- Between clicks it is not clear what is happening or what to do next. A launch check that refuses looks like a frozen page: during the SP8 checkpoint the last-selected model (Llama-3.3-70B) had no measured profile, every check refused with a red banner, **Check again** repeated it, and the only way out was to pick another model. The banner and the context box contradicted each other ("the available budget is known" against "Estimated memory fit: Unavailable"), and budgets were shown as raw byte counts.
- Large areas of the screen carry little: the Dashboard's three cards and system panel, the Server page's two-column layout with an empty log.

What the owner wants, in their words: open Herd, see the previously selected model, click **Start server**. To use a different model, select it and click **Start server**, all from one screen, without wasted screen space.

## Goals

1. One **Home** screen replaces Dashboard, Models, Server and Presets. The sidebar has Home, Doctor and Settings.
2. The model that **Start server** will start is always on top (layout A, chosen by the owner). Your models are listed below it.
3. Every row says, before you click, whether the model fits now and what Herd would choose, using the row states below.
4. Every click gives visible feedback on the same screen: checking, starting (with its steps), running, stopped, refused (in words, with the next thing to do).
5. Saved setups (today's presets) appear under their model, not on their own tab.
6. The server log is always available for monitoring: a panel on Home and a pop-out window.

## Non-goals

- **Measure this model.** The button appears now (state "Not measured"), but the in-app measuring run is a separate project designed after this one. Until then the button explains how a model gets measured.
- No change to Doctor or Settings beyond the sidebar and links that pointed at removed pages.
- No change to what a launch check decides. The launch policy (SDD-02 FR-34) keeps every rule; this redesign changes when checks run and how their answers are shown.
- No new design system or framework. React 19, Tailwind v4 and the one Zustand store stay.
- No headless or web admin surface (SDD-03 is separate). Nothing here should make one harder.

## Anti-goals (a failure even if it technically works)

- A row that claims "fits" when Start would refuse, or a Start button enabled for a launch that is refused.
- A page that looks idle while something is happening, or that keeps showing an answer for a model or configuration that is no longer selected.
- Raw byte counts or internal field names (`model_path`) as the main message.
- Background checks that make the app laggy, or that read several large model files at once.

## Constraints

- Desktop contracts in `docs/conventions.md` hold: zinc neutral, sky actions and navigation, cyan healthy or running, orange warnings and transitions, rose errors and destructive actions; inline two-step confirmations (never `window.confirm`); the Tauri IPC seam in `src/api/tauri.ts`; one store; page selection through state.
- Launch policy surface rules (SDD-02 FR-34): Start is disabled by a refusal that is not transient; a refusal is a decision, not an error; proposals Herd applied are shown with their reason; the restart preview while a server runs; recheck tokens and the 5 s / 15 s polls.
- Free Herd (no launch policy providers, every macOS MLX build, Linux without providers) has no fit information. Home must work there: rows show size and quantization only, and Start behaves as today.
- Model storage: the owner will move models from the NAS to a local drive after SP8. The design must not depend on either; local disks are the expected case.
- Public and private sources stay separate. The public app learns everything from launch checks; it does not read private measurement tables.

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
          │ Meta-Llama-3.1-8B-Instruct Q4_K_M         [ Start server ]   │  top card
          │ ✓ Fits · context 32,768 chosen automatically · GPU 1         │
          │ ▸ Options (context, GPU layers, extra arguments)             │
          ├──────────────────────────────────────────────────────────────┤
          │ Your models                                   [ + Download ] │
          │ Llama-3.1-8B      4.9 GB  ✓ fits · context 32,768  selected  │
          │ gpt-oss-20b      12.1 GB  ✓ fits · context 32,768            │
          │ Qwen3-30B-A3B    18.6 GB  ◐ tight · context 8,192            │
          │   └ CPU long-context (saved setup)                           │
          │ Llama-3.3-70B    39.6 GB  ○ not measured yet     [ Measure ] │
          └──────────────────────────────────────────────────────────────┘
```

Figures are illustrative. The live mockup the owner picked is kept with the brainstorm notes.

- **Top card.** The configuration Start will launch: model, saved setup name if any, and the check result in one line. **Options** folds the launch fields (context, GPU layers, threads, extra arguments, extension controls, host and port) and is closed by default. A value an advisor chose shows "chosen automatically" with its reason, in neutral or cyan styling, never error styling.
- **Model list.** One row per model in the models directory, with its saved setups indented under it. Clicking a row or setup moves it into the top card (it does not start anything). **+ Download** opens the existing download panel inline above the list, keeping its preparing / progress / result / error feedback.
- **Hardware line.** Replaces the Dashboard cards and system panel. Detail (CPU, OS, carve-out) moves to Doctor.

### Which configuration a row checks

- A model row checks **that model with the options last used for it**, or blank fields if it was never started, so automatic values apply where an advisor offers them.
- A saved setup row checks the setup exactly as saved.
- The top card checks what its Options currently hold, as the Server page does today.

**Last used (builder's call made by the designer).** Herd keeps two records, written by the desktop app only when it starts a server whose launch was admitted:

- the last started configuration (model path, options, setup id if any), which fills the top card when Home opens;
- per model, the options last started with it, which a model row checks.

The sign-in launcher (`--serve-preset`) writes neither. It stays a reader of settings and presets, so there is still only one writer. If a server is already running when Home opens (sign-in task or otherwise), the top card shows that server as Running, whatever the record says. On first run the top card falls back to the default preset, then to the first model.

### Row states

| State | Shown when | Row | Top card's Start |
| --- | --- | --- | --- |
| Checking | No answer yet for this configuration, or a transient refusal younger than 30 s | spinner, "checking fit…" or the transient headline | disabled, labelled "Checking…" |
| Fits | Admitted, no `reduced_context` finding | "✓ fits · context N" (N from the launch record) | enabled |
| Tight | Admitted with a `reduced_context` finding | "◐ tight · context N", the finding's text in the top card | enabled |
| Doesn't fit | Refused, not transient, from a provider, not one of the categories below | "✕ doesn't fit" plus the first finding's text | disabled; the decision's actions shown as buttons |
| Not measured | Refused with an `unmeasured` finding | "○ not measured yet" | replaced by **Measure this model** |
| Can't check | A transient refusal still transient after 30 s, or a refusal the core marks `provider_failure` | "Couldn't check: the headline", **Try again** | disabled |
| Setup problem | A core refusal that concerns every launch (port, bind, key, engine binary trust) | rows show "—" | disabled; one banner above the list with the fix and a link to Settings |
| No fit information | Free Herd: no provider checks launches | size and quantization only | enabled, as today |

**Categories are finding limit names, not text (designer's call).** The `limit` field already exists on findings, so none of this changes the launch policy surface version. Home never parses headline or finding text.

- `unmeasured` (provider): no measured profile covers this model and shape.
- `reduced_context` (provider, on an admitted decision): the advisor chose a context below the largest it would choose with more free memory. The finding's text says why, in words.
- `provider_failure` (core): a provider panicked, timed out non-transiently, returned a decision that failed validation, or was cancelled. Herd's core already builds these refusals; it adds the limit name.
- Core refusals that are the same for every launch (port, bind, key, binary trust) get limit names from the core so Home can show them once as Setup problem.

A provider that does not set its limit names still works: its refusals show as Doesn't fit and its admits as Fits. The conventions are added to SDD-02 FR-34 as optional provider limit names.

**Wording in findings.** Herd shows the finding's text as written; it does not compute shortfalls. Providers write their findings in words and GB ("needs about 6 GB more GPU memory on GPU 1"), not byte counts. The private provider's texts change accordingly (see Private provider work).

**Free Herd.** With no provider checking launches, rows run no checks. The top card keeps today's check (the core's port, bind, key and trust checks), and a core refusal there shows as Setup problem.

### Background checks

- When Home opens, Herd queues a check for every row, top card first, then rows in list order. One check runs at a time.
- A row is checked again when its answer could change: the recheck key from `launch_recheck` moves, the hardware changes, Herd starts or stops a server, the row's configuration changes, or the window regains focus. The existing 5 s token poll and 15 s hardware poll drive this, as they do for the Server page.
- Answers are kept per configuration (the form part of the existing `checkKey`). When only a recheck trigger moves and the configuration is unchanged, the row keeps its last answer with a small "rechecking" mark until the new answer arrives, as `useLaunchCheck` does today, so rows don't flicker. When the configuration itself changes, the row shows Checking.
- Start always uses the top card's own fresh check: Start is enabled only by an answer for the current configuration and current trigger revision. A row's kept answer never enables Start.
- While Herd runs a server, rows are checked with `replacing_current` set and labelled as what a switch would start ("fits if you switch"). The running server's own row shows Running.
- Checks never block the UI thread or each other's display. A slow check shows Checking on its row only.

### Model file trust (owner accepted a weaker proof)

Today a launch policy provider re-reads a whole model file to prove it is the file its measurements were made with, and the proof expires after 60 seconds, so checks keep re-reading large files.

Change: a provider verifies each file once per app run and trusts that result until the file's size or modification time changes (and for the engine program the same, as the recheck key already does). This trades the 60-second re-read for a cheaper identity check. The owner accepted on 2026-11-22 that this no longer catches a file replaced with one of identical size and modification time. The change and the owner's acceptance are recorded in the private plan that owns the provider.

### Measure this model (interim)

Until the measuring project lands, **Measure this model** opens an inline panel with fixed public text: "Herd can only promise a fit for models your launch policy provider has measured. This model hasn't been measured yet." Below it, the `unmeasured` finding's text from the provider, which may say how measuring is done. The public build names no private tooling.

### Private provider work (lands before Home ships)

These changes are in the private provider, not this repository. They are part of this plan and land first, because background checks for every row without them would re-read large model files every 60 seconds, which is the "laggy" anti-goal:

1. File trust until size or modification time change (above).
2. The `unmeasured` and `reduced_context` limit names.
3. Finding texts in words and GB.

Home does not ship with a fallback mode that checks only the top card.

### Starting, running, stopping

- **Start server** on the top card starts it. The card turns into a progress card on the same screen: checking fit ✓ → starting engine → loading model → ready, driven by the existing lifecycle events and health probe. Failures stay on the card with the reason and the log open.
- **Running:** the card shows model, endpoint, context, **Open chat** (llama.cpp) or **Connect a chat client** (MLX), and **Stop**.

### Server log (owner decision 2026-11-22: panel and pop-out)

- **Panel on Home.** A **Server log** panel fills the lower part of Home. It opens by itself when a start begins and stays open while the server starts, runs, and after it stops or fails, so the last lines stay readable. It has **Clear**, a collapse toggle and **Pop out**. It follows new lines unless you've scrolled up, and resumes following when you scroll back to the bottom. The model list scrolls above it. With no server and no lines, the panel is collapsed to its title bar.
- **Pop-out window.** **Pop out** opens the log in its own window (native title bar, resizable, remembered size), which you can put beside Herd or on another monitor. A second click focuses the existing window instead of opening another. The panel on Home stays available; both show the same lines, and **Clear** in either clears both.
- **History.** Herd's backend keeps the last 500 log lines (the limit the desktop uses today), so a window opened mid-run, or reopened, shows recent history instead of starting empty. Classification stays content-based (`[herd]` lifecycle lines, errors, warnings), as today.
- **Save as setup** on the top card replaces "Save current config as preset". **Set as sign-in default**, **Edit** and inline-confirmed **Delete** move to a setup row's menu.

### Navigation and removed pages

- Sidebar: Home, Doctor, Settings. Home is the start page.
- Links that pointed at Models, Server or Presets (Dashboard quick actions, "Check Settings", "No models available. Download one from the Models page first.") are updated or removed.
- The store's `page` values for removed pages go away; a stored or deep-linked old value opens Home.

## Decided by the owner

- One screen; layout A; Doctor and Settings stay separate (2026-11-22).
- Row states as listed, including **Measure this model** for unmeasured models (2026-11-22).
- Redesign first; Measure this model is a later, separate project (2026-11-22).
- Approach 2, background checks for every row, with the weaker file proof (2026-11-22).
- A server log panel on Home, open while a server starts or runs, plus a pop-out log window (2026-11-22).
- Build after the SP8 checkpoint; models move to a local drive after SP8 (2026-11-22).
- SP8 Phase 4's UI is built once, as part of Home: card control in Home's Options, the kind of each setup (preset kind, server kind), and the checkpoint UI findings (progress during checks, "Chosen automatically" in neutral styling, no raw byte counts, refusals with a next step). Phase 4's engine-side work stays in SP8, and SP8 closes when Home ships (2026-11-22).

## Left to the builder

- Component breakdown, which existing components are reused or split, and file layout.
- Exact copy for each state, within the rules above (plain words, GB not bytes, a next step for every refusal).
- Where "last used" is stored (settings file field or its own small file), keeping the existing path rules in `docs/settings-and-paths.md`.
- Queue implementation (frontend scheduler over `check_launch` or a backend queue), provided one check runs at a time and the UI stays responsive.
- Test plan: frontend checks in `scripts/test-*.mjs` for row-state mapping and stale-answer suppression; Rust tests for any new command or stored field; `npm run build` and `cargo test --locked`.

# Herd desktop development

The primary application is `desktop/`. Read `CLAUDE.md` for the existing project
context, `docs/conventions.md` for desktop rules, and
`docs/windows-process-lifecycle.md` for the Windows process contract.
`docs/sdd/README.md` indexes the owning technical contracts for SDD-01–04.
Private program companions own estimates, course/calendar context and historical
checkpoints; do not copy them or raw acceptance artifacts into this repo. It stays
private until release, then becomes public with its full history.
The legacy shell TUIs in `mac/`, `Linux-AMD/` and `Windows-Nvidia/` are
read-only reference. The repository carries no project agents or skills; run
`/herd-checks` before calling a change done.

- Preserve user changes in local settings and untracked working directories.
- Use the approved milestone plan. Keep incomplete acceptance evidence explicit.
- Commit as `Chad Josewski <cjosewski@gmail.com>`.
- Codex may commit and push reviewed changes and milestone baseline tags within
  approved task scope. Run relevant checks and update GitHub issues at meaningful
  checkpoints. Preserve unrelated changes and private source boundaries. Do not
  force-push, delete remote refs, publish releases, spend money, or run the deferred
  Windows/macOS sweep without explicit authorization.
- Route Windows inference engines through `process::windows::spawn_engine`.
  Diagnostic tools and installers must not join the engine's lifetime job.
- Hide Windows diagnostic consoles through `process::hide_console`; resolve
  inbox tools through `process::system32` when adding their call sites.
- Cross-platform parity is explicitly authorized: carry shared desktop updates
  into each supported platform's next build/test pass, including the November 8
  Mac usability/context increment on Windows and Linux. Share user workflows and
  safety contracts; retain MLX/Vulkan/CUDA capabilities and native service
  mechanisms. See `docs/platform-parity.md` for source coverage and build evidence.
- Keep decision logic independently testable. Exercise Windows process lifetime
  with actual child processes and bounded waits, including failure paths.
- Store raw workstation evidence outside this repository. Do not commit
  tokens, account/group details, GPU identifiers, private source documents or models.

From `desktop/`: `npm ci`, `npm run build`. From `desktop/src-tauri/`:
`cargo test --locked`. Use the existing lockfiles and preserve the declared Rust
version until the release-hardening toolchain work verifies a replacement.

## Subagent Workflow

Use subagents when independent tasks can run in parallel.
Delegate bounded exploration, review, and validation tasks.
Give each subagent a clear scope and expected output.
Assign non-overlapping file ownership when delegating edits.
The main agent integrates results, resolves conflicts, and runs
the required final checks. Use a single agent for small changes.

# Herd desktop development

The primary application is `desktop/`. Read `CLAUDE.md` for the existing project
context, `docs/conventions.md` for desktop rules, and
`docs/windows-process-lifecycle.md` for the Windows process contract.
The legacy shell-TUI skills apply only to `mac/`, `Linux-AMD/` and
`Windows-Nvidia/`; do not load them for desktop work.

- Preserve user changes in local settings and untracked working directories.
- Use the approved milestone plan. Keep incomplete acceptance evidence explicit.
- Commit as `Chad Josewski <cjosewski@gmail.com>`; pushes remain the owner's step.
- Route Windows inference engines through `process::windows::spawn_engine`.
  Diagnostic tools and installers must not join the engine's lifetime job.
- Hide Windows diagnostic consoles through `process::hide_console`; resolve
  inbox tools through `process::system32` when adding their call sites.
- Keep Linux/macOS behavior unchanged unless the approved requirement names it.
- Keep decision logic independently testable. Exercise Windows process lifetime
  with actual child processes and bounded waits, including failure paths.
- Store raw workstation evidence outside this public repository. Do not commit
  tokens, account/group details, GPU identifiers, private source documents or models.

From `desktop/`: `npm ci`, `npm run build`. From `desktop/src-tauri/`:
`cargo test --locked`. Use the existing lockfiles and preserve the declared Rust
version until the release-hardening toolchain work verifies a replacement.

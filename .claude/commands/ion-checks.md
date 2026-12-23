---
description: Verify an ion desktop change before calling it done, committing or closing a milestone
argument-hint: "[full]"
---

Run the ion checks on the current branch and report the result as a table. Fix nothing unless I ask. These checks cover `desktop/` only, not the legacy shell TUIs.

Mode: `$ARGUMENTS` (empty means quick).

## Quick mode (default)

1. Run `git status --short --branch` and `git diff --stat main...HEAD` plus the working-tree diff. Note which areas changed: `desktop/src-tauri/`, `desktop/crates/`, `desktop/Cargo.toml` or `desktop/Cargo.lock` (Rust), `desktop/src/` or `desktop/scripts/` (frontend), lockfiles, docs only.
2. Rust changed: from `desktop/`, run `cargo fmt --all --check`, then `cargo test --locked --workspace`. Record the passed, failed and ignored counts. A test that disappeared needs a named reason.
3. Frontend changed: from `desktop/`, run `npm ci` only if `package-lock.json` changed, then `npm run build` and `npm test`.
4. Docs only: skip builds and say so.
5. Repository hygiene on the staged and unstaged diff:
   - `.claude/settings.local.json` is not tracked (`git ls-files .claude` lists only `settings.json` and `commands/ion-checks.md`).
   - No machine paths or account names were added (`/Users/`, `/home/`, `/run/media/`, `/mnt/`, `C:\Users`, `C:/Users`, `/c/Users/`, `_Repos`).
   - No added `TODO`, `#[ignore]`, `.skip(` or `.only(` without a stated reason.
   - No added `window.confirm`, `String(e)` error text or silent `.catch(() => {})`.
   - The exclusion guard is installed: `python -I -S ~/.aia-private/guard/aia_guard.py selftest` exits 0. If it is missing, report it as "not installed" rather than failed.

## Full mode (`/ion-checks full`, at milestone close)

Everything in quick mode, then:

6. From `desktop/`, run `cargo clippy --locked --workspace --all-targets -- -D warnings`, the command hosted CI runs on all three runners. A warning fails the check, as it fails CI.
7. Run `desktop/scripts/check-launch-policy.sh` (on Windows under Git Bash) if the launcher or launch-policy code changed. It takes several minutes.
8. List which platforms still need a native run (Windows, Linux WSL2 clone, macOS) for this change, following `docs/platform-parity.md`. A platform passes only if its checks ran on it.

## Output

A table with one row per check: check, platform, result (pass, fail, not run), and the reason for any fail or not run. End with a one-line verdict: ready to commit, fix first, or needs a native run on another platform.

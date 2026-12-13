# P5-04 smoke test: Windows workstation

Template; fill a copy outside the repository (see [README](README.md)).
Install over the previous Herd build on the workstation, with autostart
installed before the upgrade, following [docs/install.md](../../install.md#windows).

| Field | Value |
| --- | --- |
| Herd version and tag | |
| Release run URL | |
| Tester, date (UTC) | |
| Windows edition and build | |
| Account type | administrator |
| Previous Herd build installed (version, how installed) | |
| Autostart installed before the upgrade (setup name) | |
| GPU driver version | |

Result: **pass / fail** (circle one). A failed step is a fail; note why.

## 1. Before the upgrade

- [ ] Settings shows the previous version: ______
- [ ] `schtasks /query /tn "Herd Server (<USERNAME>)"` exit code: ______ (expect 0)
- [ ] `autostart.json` and `autostart-task.xml` exist in `%LOCALAPPDATA%\com.herd.app`: yes / no
- [ ] Settings, presets and models folder noted (paths, number of saved setups): ______

## 2. Download and verify

- [ ] Downloaded `Herd_<version>_x64-setup.exe` and `SHA256SUMS.txt` from the release page
- [ ] `Get-FileHash` check from docs/install.md printed: ______ (expect `<file>: OK`)

## 3. Install over the previous build

- [ ] SmartScreen shown: yes / no. Steps taken: ______
- [ ] Reinstall page choice (uninstall first / do not uninstall): ______
- [ ] Elevation prompts during install (list each, or "none"): ______ (expect none)
- [ ] License page showed the Herd LICENSE: yes / no
- [ ] Installed folder: ______ (expect `%LOCALAPPDATA%\Herd`)
- [ ] `THIRD-PARTY-NOTICES.md` present in the installed folder: yes / no

## 4. Upgrade kept the configuration and the task (GAP-01.1 h)

- [ ] Settings shows the new version: ______ (expect the tag's version)
- [ ] Settings, saved setups and models folder unchanged from step 1: yes / no
- [ ] `schtasks /query /tn "Herd Server (<USERNAME>)"` exit code: ______ (expect 0)
- [ ] Task action runs the installed `herd.exe --serve-preset <id>` (Task Scheduler → Actions): yes / no
- [ ] Settings → Auto-start on login shows the task installed, bound to: ______
- [ ] **Settings → Apps → Installed apps** lists exactly one Herd entry: yes / no. Entries seen: ______

## 5. Doctor

- [ ] Doctor run; screenshot file name: ______
- [ ] Failing or warning rows and what was done about each: ______
- [ ] Engine found (path, version): ______ (expect b12110 in the pinned folder)

## 6. Start and complete (CHK-completion)

- [ ] Model used (repo, file, size): ______
- [ ] Start server reached the running state: yes / no, after ______ s
- [ ] `CHK-completion` command as in docs/install.md, run on loopback with the engine key
- [ ] `choices[0].message.content` (non-empty): ______

## 7. Download hosts (CHK-hosts)

During one model download:

- [ ] `Get-NetTCPConnection -OwningProcess (Get-Process herd).Id` remote addresses and the host names they resolve to: ______
- [ ] Every host is loopback, Hugging Face or a host the download redirected to: yes / no
- [ ] Hosts to copy into docs/install.md "Network access": ______

## 8. Sign-in

- [ ] Signed out and in again; the task ran (Task Scheduler last run result): ______
- [ ] `CHK-completion` against the autostart server: content ______

## 9. Stop, quit, uninstall

- [ ] Stop server: the engine process (`llama-server.exe`) ended: yes / no
- [ ] Start again, then quit Herd: the engine ended with it: yes / no
- [ ] With Herd open, started the uninstall and chose Cancel at "Herd is running": Herd still installed, and `schtasks /query /tn "Herd Server (<USERNAME>)"` exit code ______ (expect 0)
- [ ] With Herd closed and only the sign-in task's server running, "Herd is running" prompts during the uninstall (list each, or "none"): ______
- [ ] Uninstalled from Settings → Apps; "delete application data" box: ticked / not ticked
- [ ] Elevation prompts during uninstall: ______ (expect none)
- [ ] `schtasks /query /tn "Herd Server (<USERNAME>)"` exit code: ______ (expect 1)
- [ ] No `herd.exe` or `llama-server.exe` process left: yes / no

## 10. What remains after uninstall

- [ ] `%LOCALAPPDATA%\Herd` exists: yes / no (expect no)
- [ ] `%APPDATA%\com.herd.app` contents: ______
- [ ] `%LOCALAPPDATA%\com.herd.app` contents (expect `autostart.json`, `autostart-task.xml`, `engine.key`, `engines`, `logs`): ______
- [ ] `%APPDATA%\io.github.cjosewski.herd`, `%LOCALAPPDATA%\io.github.cjosewski.herd`: ______
- [ ] Models folder and token file untouched: yes / no

## 11. Reinstall restores autostart

- [ ] Installed the same version again into the same folder
- [ ] `schtasks /query /tn "Herd Server (<USERNAME>)"` exit code: ______ (expect 0)
- [ ] Settings → Auto-start on login → Remove, then uninstall: task query exit code ______ (expect 1), and `autostart.json` gone: yes / no

## Notes

______

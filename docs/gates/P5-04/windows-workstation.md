# P5-04 smoke test: Windows workstation

Template; fill a copy outside the repository (see [README](README.md)).
Install over the previous ion build on the workstation, with autostart
installed before the upgrade, following [docs/install.md](../../install.md#windows).
For v0.1.0, the first ion release, there is no previous ion release. The
workstation may still have a Herd build: in it choose Settings → Auto-start on
login → Remove, uninstall Herd, and check that
`schtasks /query /tn "Herd Server (<USERNAME>)"` exits 1. Then build an ion
installer from a named `main` commit (`npm run tauri build` in `desktop/`; CI
builds no installer), install it and install autostart in it; that build is
the previous ion build, and its commit goes in the "Previous ion build" row.
It is also version 0.1.0: steps 1 and 4 both read 0.1.0, and the reinstall
page in step 3 is the same-version page, so record that page and the choice
taken.

| Field | Value |
| --- | --- |
| ion version and tag | |
| Release run URL | |
| Tester, date (UTC) | |
| Windows edition and build | |
| Account type | administrator |
| Previous ion build installed (version, how installed) | |
| Autostart installed before the upgrade (setup name) | |
| GPU driver version | |

Result: **pass / fail** (circle one). A failed step is a fail; note why.

## 1. Before the upgrade

- [ ] Settings shows the previous version: ______
- [ ] `schtasks /query /tn "ion Server (<USERNAME>)"` exit code: ______ (expect 0)
- [ ] `autostart.json` and `autostart-task.xml` exist in `%LOCALAPPDATA%\com.ion-llm.app`: yes / no
- [ ] Settings, presets and models folder noted (paths, number of saved setups): ______

## 2. Download and verify

- [ ] Downloaded `ion_v<version>_x64-setup.exe` and `SHA256SUMS.txt` from the release page
- [ ] `Get-FileHash` check from docs/install.md printed: ______ (expect `<file>: OK`)

## 3. Install over the previous build

- [ ] SmartScreen shown: yes / no. Steps taken: ______
- [ ] Reinstall page choice (uninstall first / do not uninstall): ______
- [ ] Elevation prompts during install (list each, or "none"): ______ (expect none)
- [ ] License page showed the ion LICENSE: yes / no
- [ ] Installed folder: ______ (expect `%LOCALAPPDATA%\ion`)
- [ ] `THIRD-PARTY-NOTICES.md` present in the installed folder: yes / no

## 4. Upgrade kept the configuration and the task (GAP-01.1 h)

- [ ] Settings shows the new version: ______ (expect the tag's version)
- [ ] Settings, saved setups and models folder unchanged from step 1: yes / no
- [ ] `schtasks /query /tn "ion Server (<USERNAME>)"` exit code: ______ (expect 0)
- [ ] Task action runs the installed `ion-llm.exe --serve-preset <id>` (Task Scheduler → Actions): yes / no
- [ ] Settings → Auto-start on login shows the task installed, bound to: ______
- [ ] **Settings → Apps → Installed apps** lists exactly one ion entry: yes / no. Entries seen: ______

## 5. Doctor

- [ ] Doctor run; screenshot file name: ______
- [ ] Failing or warning rows and what was done about each: ______
- [ ] Engine found (path, version): ______ (expect b12110 in the pinned folder)

## 6. Start and complete (CHK-completion)

- [ ] Model used (repo, file, size): ______
- [ ] Start server reached the running state: yes / no, after ______ s
- [ ] `CHK-completion` command as in docs/install.md, run on loopback with the engine key
- [ ] `choices[0].message.content` (non-empty): ______
- [ ] A setup saved before the upgrade starts from Home: yes / no. If ion asked about options first, which: ______
- [ ] **Open chat**, with the key from **Copy API key** pasted into the page, answers a question: yes / no
- [ ] `curl.exe -s -i -H "Origin: http://localhost:3000" http://127.0.0.1:8080/health` shows this `Access-Control-Allow-Origin` header, or none: ______ (expect neither `*` nor `http://localhost:3000`)
- [ ] `http://localhost:3000` saved in Settings → Server defaults → Allowed web pages and the server started again: the same command shows `Access-Control-Allow-Origin: http://localhost:3000`: yes / no. Field cleared again: yes / no
- [ ] One quant of a model that sees pictures downloaded together with its picture file, the file chosen as **Picture file** on Basics: a question about a picture attached in **Open chat** got a right answer: yes / no. Repo and files: ______
- [ ] One start with **Model name** set, **Thinking** Off, **Repeated text** On and Settings → Server defaults → **Usage figures** on: `/v1/models` with the key shows the name, `/metrics` answers with the key and gives 401 without it: yes / no
- [ ] A setup with `--slot-save-path <an empty folder>` in Extra arguments: **Start server** asks before anything starts, and **Confirm start** starts it: yes / no

## 7. Download hosts (CHK-hosts)

During one model download:

- [ ] `Get-NetTCPConnection -OwningProcess (Get-Process ion-llm).Id` remote addresses and the host names they resolve to: ______
- [ ] Every host is loopback, Hugging Face or a host the download redirected to: yes / no
- [ ] Hosts to copy into docs/install.md "Network access": ______

## 8. Sign-in

- [ ] Signed out and in again; the task ran (Task Scheduler last run result): ______
- [ ] `CHK-completion` against the autostart server: content ______
- [ ] Windows Security → Protection history shows no alert about ion since step 3, looked at 15 minutes or more after ion's first start and again after this sign-in: yes / no. An alert is a fail; its name: ______

## 9. Stop, quit, uninstall

- [ ] Stop server: the engine process (`llama-server.exe`) ended: yes / no
- [ ] Start again, then quit ion: the engine ended with it: yes / no
- [ ] With ion open, started the uninstall and chose Cancel at "ion is running": ion still installed, and `schtasks /query /tn "ion Server (<USERNAME>)"` exit code ______ (expect 0)
- [ ] With ion closed and only the sign-in task's server running, "ion is running" prompts during the uninstall (list each, or "none"): ______
- [ ] Uninstalled from Settings → Apps; "delete application data" box: ticked / not ticked
- [ ] Elevation prompts during uninstall: ______ (expect none)
- [ ] `schtasks /query /tn "ion Server (<USERNAME>)"` exit code: ______ (expect 1)
- [ ] No `ion-llm.exe` or `llama-server.exe` process left: yes / no

## 10. What remains after uninstall

- [ ] `%LOCALAPPDATA%\ion` exists: yes / no (expect no)
- [ ] `%APPDATA%\com.ion-llm.app` contents: ______
- [ ] `%LOCALAPPDATA%\com.ion-llm.app` contents (expect `autostart.json`, `autostart-task.xml`, `engine.key`, `engines`, `logs`): ______
- [ ] `%APPDATA%\io.github.cjosewski.ion-llm`, `%LOCALAPPDATA%\io.github.cjosewski.ion-llm`: ______
- [ ] Models folder and token file untouched: yes / no

## 11. Reinstall restores autostart

- [ ] Installed the same version again into the same folder
- [ ] `schtasks /query /tn "ion Server (<USERNAME>)"` exit code: ______ (expect 0)
- [ ] Settings → Auto-start on login → Remove, then uninstall: task query exit code ______ (expect 1), and `autostart.json` gone: yes / no

## Notes

______

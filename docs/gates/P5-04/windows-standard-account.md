# P5-04 smoke test: Windows standard account

Template; fill a copy outside the repository (see [README](README.md)).
A fresh install and autostart from a standard (non-administrator) local
account on the workstation, following [docs/install.md](../../install.md#windows).
This run is the evidence for SDD-02 NFR-5: it must record no elevation
prompt.

| Field | Value |
| --- | --- |
| Herd version and tag | |
| Release run URL | |
| Tester, date (UTC) | |
| Windows edition and build | |
| Account type | standard local account, never signed in to Herd before |

Result: **pass / fail** (circle one). Any elevation prompt is a fail.

## 1. Download and verify

- [ ] Downloaded the installer and `SHA256SUMS.txt` while signed in as the standard account
- [ ] `Get-FileHash` check printed: ______ (expect `<file>: OK`)

## 2. Install

- [ ] SmartScreen shown: yes / no. Steps taken: ______
- [ ] Elevation prompts (list each, or "none"): ______ (expect none)
- [ ] Installed folder: ______ (expect this account's `%LOCALAPPDATA%\Ion`)
- [ ] **Settings → Apps → Installed apps** lists one Herd entry for this account: yes / no

## 3. Engine and Doctor

- [ ] Engine archives checked and extracted into this account's `%LOCALAPPDATA%\com.ion-llm.app\engines\llama.cpp\b12110-win-cuda-13.4-x64` without elevation: yes / no
- [ ] Doctor run; screenshot file name: ______
- [ ] Failing or warning rows and what was done about each: ______

## 4. Start and complete (CHK-completion)

- [ ] Model used: ______ (a models folder this account can read)
- [ ] `engine.key` created in this account's `%LOCALAPPDATA%\com.ion-llm.app`: yes / no
- [ ] `choices[0].message.content` (non-empty): ______

## 5. Autostart

- [ ] Saved the setup, set it as the sign-in default, Settings → Auto-start on login → Install
- [ ] Elevation prompts: ______ (expect none)
- [ ] `schtasks /query /tn "Ion Server (<USERNAME>)"` exit code: ______ (expect 0)
- [ ] Signed out and in; `CHK-completion` against the autostart server: content ______

## 6. Download hosts (CHK-hosts)

- [ ] Remote hosts during one model download: ______

## 7. Stop, quit, uninstall

- [ ] Stop server ended the engine: yes / no
- [ ] Quit Herd ended the engine: yes / no
- [ ] Uninstall elevation prompts: ______ (expect none)
- [ ] `schtasks /query /tn "Ion Server (<USERNAME>)"` exit code after uninstall: ______ (expect 1)

## 8. What remains after uninstall

- [ ] `%APPDATA%\com.ion-llm.app` contents: ______
- [ ] `%LOCALAPPDATA%\com.ion-llm.app` contents: ______
- [ ] Other accounts' Herd installs and tasks unchanged: yes / no

## Notes

______

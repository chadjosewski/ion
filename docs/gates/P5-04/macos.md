# P5-04 smoke test: macOS qualification host

Template; fill a copy outside the repository (see [README](README.md)).
Install the dmg on the macOS qualification host (Apple Silicon), following
[docs/install.md](../../install.md#macos).

| Field | Value |
| --- | --- |
| ion version and tag | |
| Release run URL | |
| Tester, date (UTC) | |
| macOS version, chip, memory | |
| Previous ion install, if any | |

Result: **pass / fail** (circle one). A failed step is a fail; note why.

## 1. Download and verify

- [ ] Downloaded `ion_v<version>_aarch64.dmg` and `SHA256SUMS.txt` from the release page in a browser. Not with `gh release download`, which sets no quarantine flag, so Gatekeeper would not check the app
- [ ] `shasum -a 256 --ignore-missing -c SHA256SUMS.txt` printed: ______ (expect `<file>: OK`)

## 2. Install

- [ ] Opening the dmg showed the ion LICENSE as a license agreement; chose Agree: yes / no
- [ ] Dragged ion to Applications
- [ ] `codesign -dv /Applications/ion.app` reports `Signature=adhoc`: ______
- [ ] First open refused; opened through System Settings → Privacy & Security → Open Anyway: yes / no. Messages seen: ______
- [ ] Elevation or password prompts (list each, or "none"): ______
- [ ] `/Applications/ion.app/Contents/Resources/THIRD-PARTY-NOTICES.md` present: yes / no

## 3. MLX environment

- [ ] `python3 --version`: ______
- [ ] `mlx-lm` version installed (copy into docs/install.md): ______
- [ ] Settings → Paths → Python venv folder: ______ (expect empty, so ion uses `~/.ion-llm/mlx-venv`)

## 4. Doctor

- [ ] Doctor run; screenshot file name: ______
- [ ] Failing or warning rows and what was done about each: ______

## 5. Start and complete (CHK-completion)

- [ ] Model used (repo, size): ______
- [ ] Time from Start to the first successful completion: ______ s
- [ ] `CHK-completion` without an Authorization header, on loopback
- [ ] `choices[0].message.content` (non-empty): ______
- [ ] If an earlier ion was installed: a setup saved in it starts from Home: yes / no / none was installed
- [ ] `curl -s -i -H "Origin: http://localhost:3000" http://127.0.0.1:8080/health` shows this `Access-Control-Allow-Origin` header, or none: ______ (expect neither `*` nor `http://localhost:3000`)
- [ ] `http://localhost:3000` saved in Settings → Server defaults → Allowed web pages and the server started again: the same command shows `Access-Control-Allow-Origin: http://localhost:3000`: yes / no. Field cleared again: yes / no

## 6. Download hosts (CHK-hosts)

During one model download:

- [ ] `pids=$(pgrep -d, -x ion-llm) && lsof -i -n -P -a -p "$pids"` remote hosts, every line's COMMAND `ion-llm` (with `-n` every host shows as an IP address; name each with `host <address>` (Hugging Face's CDN gives a CDN server name); an address with no reverse name prints "not found": record the bare address): ______
- [ ] Every host is loopback, Hugging Face or a host the download redirected to: yes / no
- [ ] Hosts to copy into docs/install.md "Network access": ______

## 7. Autostart

- [ ] Settings → Auto-start on login → Install; `~/Library/LaunchAgents/com.ion-llm.app.plist` exists: yes / no
- [ ] Logged out and in; `CHK-completion` against the autostart server: content ______
- [ ] Settings → Auto-start on login → Remove; the plist is gone: yes / no

## 8. Stop, quit, uninstall

- [ ] Stop server: the `mlx_lm.server` process ended: yes / no
- [ ] Start again, then quit ion: the engine ended with it: yes / no
- [ ] Moved ion.app to the Trash; elevation or password prompts: ______
- [ ] No ion or `mlx_lm.server` process left: yes / no

## 9. What remains after uninstall

- [ ] `~/Library/Application Support/com.ion-llm.app` contents: ______
- [ ] `~/Library/Logs/com.ion-llm.app` contents: ______
- [ ] `~/Library/WebKit/io.github.cjosewski.ion-llm`, `~/Library/Caches/io.github.cjosewski.ion-llm`: ______
- [ ] `~/Library/LaunchAgents/com.ion-llm.app.plist` exists: yes / no (expect no)
- [ ] MLX environment, models and token untouched: yes / no

## Notes

______

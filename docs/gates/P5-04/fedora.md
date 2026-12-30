# P5-04 smoke test: Fedora qualification host

Template; fill a copy outside the repository (see [README](README.md)).
Install the rpm on the Fedora qualification host (AMD, Vulkan), following
[docs/install.md](../../install.md#linux).

| Field | Value |
| --- | --- |
| ion version and tag | |
| Release run URL | |
| Tester, date (UTC) | |
| Fedora release, kernel, GPU, memory | |
| Previous ion install, if any | |

Result: **pass / fail** (circle one). A failed step is a fail; note why.

## 1. Download and verify

- [ ] Downloaded `ion-llm-v<version>-1.x86_64.rpm` and `SHA256SUMS.txt` from the release page
- [ ] `sha256sum --ignore-missing -c SHA256SUMS.txt` printed: ______ (expect `<file>: OK`)
- [ ] `rpm -qpR ion-llm-v<version>-1.x86_64.rpm` dependencies, all resolvable on this release: ______ (SDD-02 R-02.9)

## 2. Install

- [ ] `sudo dnf install ./ion-llm-v<version>-1.x86_64.rpm` output summary: ______
- [ ] Elevation prompts (list each, or "none"): ______ (expect only the `sudo` for the package)
- [ ] `rpm -qf --qf '%{NAME}\n' /usr/bin/ion-llm` prints the package name: ______
- [ ] `THIRD-PARTY-NOTICES.md` installed (`rpm -ql <package> | grep THIRD-PARTY`): ______
- [ ] ion starts from the applications menu: yes / no

## 3. Engine

- [ ] llama.cpp `b12110` built with Vulkan as docs/install.md says: yes / no. Problems: ______
- [ ] llama-server binary saved in Settings → Paths: ______
- [ ] After the first Start, `stat -c %a ~/.local/share/com.ion-llm.app/engine.key` prints: ______ (expect `600`)
- [ ] Extra arguments carry no `--api-key` or `--api-key-file` (ion's key is in use): yes / no

## 4. Doctor

- [ ] Doctor run; screenshot file name: ______
- [ ] Failing or warning rows and what was done about each: ______
- [ ] Engine shown (path, version): ______ (expect the b12110 build, not `/usr/bin/llama-server`)

## 5. Start and complete (CHK-completion)

- [ ] Model used (repo, file, size): ______
- [ ] Start server reached the running state: yes / no, after ______ s
- [ ] `choices[0].message.content` (non-empty): ______
- [ ] If an earlier ion was installed: a setup saved in it starts from Home: yes / no / none was installed
- [ ] **Open chat**, with the key from **Copy API key** pasted into the page, answers a question: yes / no
- [ ] `curl -s -i -H "Origin: http://localhost:3000" http://127.0.0.1:8080/health` shows this `Access-Control-Allow-Origin` header, or none: ______ (expect neither `*` nor `http://localhost:3000`)
- [ ] `http://localhost:3000` saved in Settings → Server defaults → Allowed web pages and the server started again: the same command shows `Access-Control-Allow-Origin: http://localhost:3000`: yes / no. Field cleared again: yes / no

## 6. Download hosts (CHK-hosts)

During one model download:

- [ ] `pids=$(pgrep -d, -x ion-llm) && lsof -i -n -P -a -p "$pids"` remote hosts, every line's COMMAND `ion-llm` (with `-n` every host shows as an IP address; name each with `getent hosts <address>` (Hugging Face's CDN gives a CDN server name); an address with no reverse name prints nothing: record the bare address): ______
- [ ] Every host is loopback, Hugging Face or a host the download redirected to: yes / no
- [ ] Hosts to copy into docs/install.md "Network access": ______

## 7. Autostart

- [ ] Settings → Auto-start on login → Install; `systemctl --user status ion-llm.service`: ______
- [ ] Logged out and in; `CHK-completion` against the autostart server: content ______
- [ ] Settings → Auto-start on login → Remove; the unit file is gone: yes / no

## 8. Stop, quit, uninstall

- [ ] Stop server: the `llama-server` process ended: yes / no
- [ ] Start again, then quit ion: the engine ended with it: yes / no
- [ ] `sudo dnf remove <package>`; elevation prompts: ______
- [ ] No `ion-llm` or `llama-server` process left: yes / no

## 9. What remains after uninstall

- [ ] `~/.config/com.ion-llm.app` contents: ______
- [ ] `~/.local/share/com.ion-llm.app` contents: ______ (expect `engine.key` among them)
- [ ] `~/.local/state/com.ion-llm.app/logs` contents: ______
- [ ] `~/.local/share/io.github.cjosewski.ion-llm`, `~/.cache/io.github.cjosewski.ion-llm`: ______
- [ ] `~/.config/systemd/user/ion-llm.service` exists: yes / no (expect no)
- [ ] Engine build, models and token untouched: yes / no

## Notes

______

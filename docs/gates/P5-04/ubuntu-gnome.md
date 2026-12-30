# P5-04 smoke test: Ubuntu GNOME

Template; fill a copy outside the repository (see [README](README.md)).
Install the deb with `apt` in a terminal on an Ubuntu GNOME desktop (AMD,
Vulkan), following [docs/install.md](../../install.md#linux) and its
[Ubuntu known issues](../../install.md#on-ubuntu). It fills the qualification
row "Ubuntu GNOME".

| Field | Value |
| --- | --- |
| ion version and tag | |
| Release run URL | |
| Tester, date (UTC) | |
| Ubuntu release, session (Wayland or X11), GPU, memory | |
| Previous ion install, if any | |

Result: **pass / fail** (circle one). A failed row is a fail; note why.

| Window | Do | Expect | Seen |
| --- | --- | --- | --- |
| Terminal | Download `ion-llm_v<version>_amd64.deb` and `SHA256SUMS.txt` from the draft; `sha256sum --ignore-missing -c SHA256SUMS.txt` | `<file>: OK`; first 12 characters of the digest on that file's `SHA256SUMS.txt` line: ______ | |
| Files | With ion not installed, open the `.deb` (App Center opens) and install it there. This row checks only App Center's first install; the terminal install below is the one this run uses | **Install** is clickable and asks for the password; ion then appears in Activities | |
| Terminal | `sudo apt remove "$(dpkg -S /usr/bin/ion-llm \| cut -d: -f1)"` | The package is removed | |
| Terminal | `sudo apt install ./ion-llm_v<version>_amd64.deb` | No elevation prompt other than `sudo`'s password (none if `sudo` still has it cached); apt finishes without errors | |
| Activities | Search for ion and start it | ion's window opens on Home | |
| ion | Open **Doctor**; work through failing rows | No failing row left, or each one listed with what was done; screenshot file name: ______ | |
| Terminal | During one model download (**+ Download**), `pids=$(pgrep -d, -x ion-llm) && lsof -i -n -P -a -p "$pids"` (CHK-hosts); with `-n` every host shows as an IP address; name each with `getent hosts <address>` (Hugging Face's CDN gives a CDN server name); an address with no reverse name prints nothing: record the bare address | Every line's COMMAND is `ion-llm`; only loopback, Hugging Face or a host the download redirected to; hosts seen: ______ | |
| ion | Select the downloaded small model, **Start server**; send the request in [Check and start](../../install.md#check-and-start-2) | A non-empty `choices[0].message.content`: ______ | |
| ion | In a Wayland session (`echo $XDG_SESSION_TYPE` in a terminal prints `wayland`), with the server running, choose **Copy API key**; paste into another app, such as Text Editor, and compare with `cat ~/.local/share/com.ion-llm.app/engine.key` | The paste is the key; record only whether it matches, never the key | |
| ion | Choose **Open chat**, paste the key when the page asks for it, and ask a question | The page answers | |
| Terminal | `curl -s -i -H "Origin: http://localhost:3000" http://127.0.0.1:8080/health` | An `Access-Control-Allow-Origin` header that is neither `*` nor `http://localhost:3000`, or none: ______ | |
| ion, Terminal | Save `http://localhost:3000` in **Settings → Server defaults → Allowed web pages**, start the server again, repeat the command, then clear the field | `Access-Control-Allow-Origin: http://localhost:3000` | |
| ion | Save a preset, set it as the auto-start default, **Settings → Auto-start on login → Install** | Settings shows the service installed | |
| Terminal | `systemctl --user is-enabled ion-llm.service` | `enabled` | |
| GNOME | Sign out and in; then in a terminal `systemctl --user is-active ion-llm.service` and the same request | `active`; a non-empty completion | |
| ion | **Settings → Auto-start on login → Remove**; quit ion | The service is gone; the engine stops | |
| Terminal | `sudo apt remove "$(dpkg -S /usr/bin/ion-llm \| cut -d: -f1)"`; `command -v ion-llm` | The package is removed; no output | |
| Terminal | `ls -A ~/.config/com.ion-llm.app ~/.local/share/com.ion-llm.app ~/.local/state/com.ion-llm.app/logs ~/.local/share/io.github.cjosewski.ion-llm ~/.cache/io.github.cjosewski.ion-llm`; `test -e ~/.config/systemd/user/ion-llm.service; echo $?` | ion's data and the web data stay, `engine.key` among them ([what remains](../../install.md#uninstall-2)); `1` for the unit; contents: ______ | |
| Terminal | Look at the engine build (`~/llama.cpp`), the models folder (`~/models`, or the one chosen in Settings) and `~/.cache/huggingface/token` | All untouched | |

## Notes

______

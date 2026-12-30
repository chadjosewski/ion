# Security

## Reporting a vulnerability

Report a vulnerability privately through GitHub: on this repository's
**Security** tab, choose **Report a vulnerability**. Do not open a public
issue for it. Include the ion version, the operating system and the steps
that show the problem.

Fixes go into the next release. Only the latest release is supported.

## What ion is

ion assumes one trusted user on one machine. It starts, stops and probes a
local inference engine (llama.cpp's `llama-server` or MLX's `mlx_lm.server`).
It is not in the inference path: the engine serves port 8080 itself, and
ion does not authenticate, audit or route requests to it. Request audit,
approval and routing belong to a gateway in front of the engine, not to
ion. ion's logs and crash records are diagnostics, not an audit record.

## What protects the engine port

- The default bind is `127.0.0.1:8080`, reachable only from this machine.
- Binding to any other address needs an explicit confirmation, recorded on
  the setup for that address, and an engine API key, on every path: Start,
  saved setups, autostart and the Windows sign-in launcher. MLX has no key
  option, so ion never binds MLX beyond loopback.
- On Windows and Linux, ion creates a random engine key readable only by
  your account (`%LOCALAPPDATA%\com.ion-llm.app\engine.key`;
  `~/.local/share/com.ion-llm.app/engine.key` on Linux) and passes it to every
  llama-server it starts with `--api-key-file`, so every request to the model
  needs it. `/health` and the files of the built-in chat page need no key.
  Older builds, b10010 for one, also list the model without it, which can show
  the path of its file.
  A key option in Extra arguments replaces ion's key; ion refuses a blank
  `--api-key` value but does not read a key file you name, so that file's
  contents are yours to check.
- Engine options that let a model or a client run programs, change or read
  files, reach other servers or open the server to the internet (`--tools`,
  `--agent`, `--mcp-servers-config`, `--connect`, `--trust-remote-code` on MLX
  and others) need an explicit confirmation, recorded on the setup for what it
  allows and for its address, on every path as above. ion asks again when a
  launch would allow more, or when the host or the MCP servers changed. ion
  v0.3.1 and earlier turn such options on without asking. See
  [Options that act on this computer](docs/configuration.md#options-that-act-on-this-computer).
- Other web pages cannot read the engine's answers. Both engines answer any
  page by default; from v0.4.0, ion names the server's own address as the only
  one, with `--cors-origins` for llama-server and `--allowed-origins` for MLX, on
  every path that starts a server. A browser then withholds the answers from
  every other page, on this computer or elsewhere. Pages you name in **Settings →
  Server defaults → Allowed web pages** may read the answers, but not while
  llama-server's tools or MCP servers are on. The engine's own option in Extra
  arguments, a llama.cpp `config.ini` or `LLAMA_ARG_CORS_ORIGINS` replaces ion's
  limit (see [Web pages that may read the
  answers](docs/configuration.md#web-pages-that-may-read-the-answers)). An
  engine without the option, llama-server before b10010 or mlx-lm before
  0.31.2, still starts, and ion's log says that nothing is limited. ion v0.3.1
  and earlier set no such limit.
- ion starts the MLX engine without downloads, so a request cannot make it fetch
  a model from the internet (see [MLX runs without
  downloads](docs/configuration.md#mlx-runs-without-downloads)). v0.3.0 and
  earlier did not do this.
- To reach an engine from another machine, prefer an SSH forward to the
  loopback port over binding to `0.0.0.0`.

## Secrets

- ion's own secret is the engine key on Windows and Linux. **Save token**
  in Settings also writes a Hugging Face token you paste into the token file
  that other Hugging Face tools share (owner-only on Linux and macOS; on
  Windows it takes the folder's permissions).
- The Hugging Face token comes from `HF_TOKEN` or the Hugging Face token file
  that other Hugging Face tools share; only whether one exists reaches the
  window. **Clear token** deletes that shared file, which signs every
  Hugging Face tool on the machine out.
- ion's log never holds a token, an API key, a key fragment or an
  `Authorization` value; launch arguments are logged with every value other
  than a few reviewed option names written as `[redacted]`.
- `autostart.log` on Windows holds the engine's own output, which can contain
  local paths and model output; review it before sharing.

## Network

At run time ion connects to loopback and to the hosts a user action names,
such as Hugging Face for a download you start. It sends no telemetry, uploads
nothing and has no update check. The window loads no remote content.

## Supply chain

Releases are built only by `.github/workflows/release.yml` from a `v*` tag on
a commit of `main`, or of the version's own `release/X.Y` branch, whose CI
passed. Build jobs have a read-only token; only
the job that creates the draft release can write, and it runs no build code.
Every GitHub Action is pinned to a full commit SHA. Dependencies are locked
(`Cargo.lock`, `package-lock.json`) and checked by `cargo deny` and
`npm audit` in CI. Each release lists SHA-256 sums of its files in
`SHA256SUMS.txt`, and `THIRD-PARTY-NOTICES.md` lists the third-party
components and their licenses.

## Not protected in v0.4.0

- **The engine port against other local processes** on MLX machines
  (macOS), which have no key. Any program running on the machine can send
  requests to a loopback MLX engine and read its answers. In v0.3.1 and earlier
  so can a web page open in a browser on the Mac, where the browser lets it send
  the request. Such a request can also name another model, as the next point says.
- **Requests that name another model** to an MLX engine. The engine loads the
  model a request names, not only the one you started, and a model can hold
  Python code, which mlx-lm before 0.32 runs without asking, as your account.
  - In v0.3.0 and earlier, the engine also downloads a model that is not on the
    disk. A program on the Mac, or a web page open in a browser on it, could
    therefore make the engine run code from the internet. Since v0.3.1 ion
    starts the engine without downloads, which stops that.
  - A model already on the disk is still loaded, from any folder your account
    can read or from the Hugging Face cache, and its Python code can still run
    with mlx-lm before 0.32. The version ion recommends, 0.31.2, is one of
    these. With `--trust-remote-code` in Extra arguments it can run with every
    version. Keep only model folders whose source you trust.
  - Starting without downloads does not stop the engine from fetching pictures.
    Some versions of mlx-lm newer than the recommended one (seen in 0.32.2, not
    in 0.31.2) fetch the web address of a picture that a chat request names,
    from the internet or from your own network. That runs no code.
- **Web pages that use a loopback MLX engine without reading its answers.** The
  limit on web pages is kept by the browser, on the answers: where the browser
  lets a page you visit send a request at all, the engine carries it out. That
  costs time and power, and the request can name another model or, with some
  newer versions of mlx-lm, the web address of a picture, as said above.
- **Web pages that point their own name at this computer** (DNS rebinding).
  To the browser such a page and a loopback MLX engine then have one address,
  so the page can read the answers. MLX does not check the name it is called
  by. On Windows and Linux the engine key keeps such a page, and one of the
  kind above, from using the model.
- **A llama.cpp `config.ini` that another user of the PC wrote.** On Windows
  llama-server also reads `%PROGRAMDATA%\llama.cpp\config.ini`, which any user
  of the PC can create. A line there can give the server a second API key beside
  ion's, or replace the limit on web pages. ion does not warn about either.
  llama-server names the file (`using config file`), but not what it sets, in the
  first lines of its output: in the server log on Home, or in `autostart.log`
  after a start at sign-in.
- **Addresses that a request with a picture names.** With a picture file,
  llama-server fetches an `http` or `https` address that a request names, from
  this computer, so also from your own network or from this computer itself. It
  can hand data it cannot read as a picture to `ffprobe`. Anyone with the engine
  key can do this; give the key only to people you trust. See
  [Picture file](docs/configuration.md#picture-file).
- **The engine binary you choose.** A `llama-server` path or Python
  environment set in Settings is trusted as given.
- **Options you confirmed.** A server with tools, MCP servers or a shared folder
  does what the option allows for everyone who can reach it and has the key (with
  `--path`, the folder's start page needs no key), and a text the model reads can
  make it use a tool. A request can also send a tool
  to a running container or to a computer that your SSH keys open. ion does not
  limit, watch or record any of that. It notices a changed
  `--mcp-servers-config` file, not a changed program the file names, nor an
  option of this kind that is newer than its list (llama-server b12110). With
  `--connect`, llama-server prints the code others connect with, and it is then
  in `autostart.log` and the server log.
- **What a model repository holds.** ion fetches GGUF and MLX files from one
  commit and checks them against the hashes Hugging Face lists. That detects
  wrong bytes, not a repository that itself holds a harmful file. A file listed
  without a hash of its content is checked by size only. The check belongs to
  the download: starting a server does not check the model file, whether ion
  downloaded it or you put it in the models folder yourself. An MLX model can
  hold Python code, which mlx-lm before 0.32 runs when it loads the model, also
  when you start that model yourself. ion does not look for such code.
- **Installers are not code-signed.** Windows installers are unsigned and the
  macOS app is signed ad hoc and not notarized; check every download against
  `SHA256SUMS.txt` (see [docs/install.md](docs/install.md)).

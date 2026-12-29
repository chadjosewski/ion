# Linux desktop features carried into the Windows port (November 2026)

The Windows port incorporates the desktop changes from the original Llama Manager repository's `37bf6c7..a22d2fc` range. The `desktop/` tree at `37bf6c7` is identical to the GitHub baseline at `7aaecf7`; the range contains 12 commits affecting that tree. This page records that transfer, made on November 6, 2026 onto what was then the Windows branch and is now part of `main`, with adaptations for its newer settings and process lifecycle code.

The integration preserves editable paths, settings and preset relocation, shared Hugging Face authentication, UNC model locations, and Windows Job Object containment. The original Linux shell scripts are not replaced by this transfer.

## Downloading and deleting models

In Models, **Cancel** stops the current download and keeps downloaded data. Start the same download again to resume matching partial files. Cancellation also works while waiting for network metadata or a stalled response; ion finishes pending file writes before releasing the download. Only one model download is admitted at a time. A cancellation does not carry over to a later download.

Every file comes from the one commit the repository had when the download began. Partial files and their manifests are retained for resume. A file counts as downloaded only when its content has the hash Hugging Face lists; without a listed hash, only a file ion itself received whole counts. ion checks a file already in the folder once and records the result, so later downloads do not read it again unless its size or time changes. A file with wrong content is discarded, and the installed file stays. The shards of a split set are replaced together, once all of them are downloaded and checked; while a server uses the model, ion refuses the replacement and keeps the checked files for the next attempt. A replacement cut off by a crash is undone or finished when ion next lists, starts, deletes or downloads the model.

With one quant of a GGUF repository that has a picture file (projector), the form first offers it, and downloads it last when it is chosen. See [Downloading the picture file](configuration.md#downloading-the-picture-file).

A replaced file goes only when ion can prove that it wrote it. Otherwise ion renames it with `.before-update` at the end, names it with its size in the finished message, and never deletes it. The message appears after every download into that folder while such files are there. Once this version of ion has checked a folder, a small file you edit there, such as a README, stays in use while the repository's version is unchanged. The first download into a folder from an earlier version may set a file you had already edited aside as `.before-update`.

An MLX model changes only as a whole, once every file of the new version is downloaded and checked. Until then the installed version stays as it is and can be started, and a first download is not listed as a model that can be loaded. An unfinished MLX download has its own row, from which it can be deleted without the installed version. The same rules apply to replaced files, to a model in use and to a change cut off by a crash. In addition:

- A repository without a `config.json` or without a `.safetensors` file at its top level, with numbered weight files missing that `mlx_lm` would load, or with two names that differ only in upper and lower case is refused before anything is written. Weight files with irregular numbers are accepted when the repository's `model.safetensors.index.json` names exactly those files.
- Files of the old version that the new one no longer has are deleted when ion can prove that it wrote them, and otherwise renamed with `.before-update`. So is a weight file at the top level that `mlx_lm` would load together with the new ones, and, in a folder no download by this version has finished in, a configuration or tokenizer file that the new version does not have.
- The weights a model from an earlier version of ion is updated from are kept as `.before-update` files once, because those downloads left no record. Delete them when you no longer need them.
- Even when nothing else changes, weight files of another set, numbered or whole, which an earlier version of ion could leave beside the current ones, are renamed with `.before-update`.
- Your other files, such as notes, adapters and subfolders, are never touched.

Public repositories can be downloaded without a token. Private and gated repositories use the token saved in Settings, with access still subject to the repository's permissions. See [Settings, paths and Hugging Face access](settings-and-paths.md).

Model deletion uses inline confirmation. The confirmation names every file the delete removes, with the numbered shards of one set as one entry that says how many they are, and gives their total size. For a model in an ion download folder or an MLX model folder it also counts what else in that folder stays and names the first few; kept folders are named as folders, and their size is not known. For a GGUF file anywhere else it says nothing about the other files there, and the delete does not touch them. The weights go, every shard of a split set and their partial downloads with them; so does metadata ion downloaded whose content its download manifest proves unchanged. In an ion download folder, metadata goes, or is offered, only when no other model's weight or partial download is in the folder. Metadata that came with the model but cannot be proven unchanged (in an MLX model an edited `config.json`, or a tokenizer file of up to 10 MB that Hugging Face keeps in large storage; the small files of a download from before ion recorded them) is offered with an unticked checkbox and stays unless it is ticked. Other edited files, larger tokenizer files, unknown files, subfolders and other models' files stay, and a folder is removed only once it is empty. ion's own record of a download is not listed: it goes with the folder once nothing else is left in it. If the files change after the confirmation is shown, the backend refuses the delete and the confirmation must be opened again. If a preset, the default preset or an installed autostart configuration references the model, ion names those references and requires an additional confirmation. Deletion does not rewrite those configurations, so update or remove the references afterward.

Active use is a stronger restriction: the backend refuses deletion when ion is starting, serving or stopping that model, when a recognized external inference server is serving it, or while any model download is active. A server uses every local model file its command line loads: the main model, a draft model, a vision projector, extra shards, LoRA adapters and control vectors, and for `mlx_lm.server` its draft model and adapter. For its own server ion keeps the files that server was started with, Extra arguments from Settings and `LLAMA_ARG_*` variables ion passes on to llama-server included, so a later change in Settings does not matter. A relative path is read from the server's working folder; when that folder cannot be read, any model with that file name counts as in use. The numbered GGUF shards in one folder with the same base name and shard count are one model, their partial downloads included. An MLX model folder is also in use while a server loads one of the weights at its top level, which the delete would remove; a weight in a subfolder, which stays, does not count, and neither does any weight when the listed model is only a link to the folder. A preset, or the auto-start preset, that names the model in its own Extra arguments counts as a reference to it, and so do the Extra arguments in Settings. External process detection depends on the operating system exposing its command line, and for a server ion did not start does not see a model named only through an environment variable. A model named only in llama.cpp's `config.ini` is not seen for any server; an advisory usage check cannot prevent another process from starting afterward. The backend repeats the active-use check at deletion time.

## Server controls and chat

The server controls now perform their displayed actions; they are in Home's server panel, which has since replaced the Dashboard. The hardware line, now at the right end of the status bar on every page, refreshes its memory readings every five seconds and when the displayed server state changes. The readings use each platform's existing hardware probe; this does not complete Windows GPU detection.

**Open chat** opens the running llama-server's built-in chat page in the default browser. It uses the displayed endpoint and translates wildcard bind addresses into a local browser address. ion opens only loopback addresses, so for a server bound to a specific LAN address the card shows that address to open in a browser instead of the button. The control appears in Home's server panel, while a llama.cpp server runs. MLX has no built-in chat page, so it continues to use an OpenAI-compatible client.

Traveller AI has been removed from the ion desktop UI, Doctor and launch commands. Historical Traveller entries in the legacy shell TUIs remain outside this transfer.

On Linux and macOS, ion can recognize its own autostart server and stop it through the platform service manager. It does not take ownership of an unrelated server. Stopping an autostart service from Home does not uninstall it; it can run at the next login. Linux also clears a failed systemd unit before reporting the current autostart state. These are platform-specific implementations, not Windows Task Scheduler support.

## Scope and remaining work

| Area | Scope of this transfer |
| --- | --- |
| Desktop feature commits | Cancel/resume, model usage confirmation, Dashboard controls and memory refresh, built-in chat, Traveller removal, public downloads, autostart ownership, Linux CPU label and Vite watcher cleanup |
| Existing Windows work | Editable paths, shared HF token handling and Windows process lifetime protection are retained |
| Windows GPU probe | Since implemented: see [Windows serving](windows-serving.md#gpu-and-storage-reporting). At the transfer it was still P1-02 milestone MS3 work; Dashboard refresh alone does not provide a CUDA device probe |
| Windows login autostart | Since implemented: see [Windows autostart and installation](windows-autostart.md). At the transfer it was still P1-02 milestone MS4 work; Linux systemd and macOS LaunchAgent handling are not Task Scheduler implementation |
| Legacy shell work | Not imported; the source's new unified-memory context tiers are AMD-specific TUI behavior, not a Windows desktop feature |
| MCP image support | Optional llama.cpp source patch preserved separately; requires engine and model qualification below |

The obsolete `fedora-port-handoff.md` described an earlier, unmerged branch state. This document replaces it as the account of the later desktop transfer. The 12 desktop commits do not include the separate legacy context-tier change, documentation-only handoff cleanup, or engine image patch.

Validation on the integrated branch: 165 Windows Rust tests passed, the native and frontend production builds passed, and Linux `cargo check --locked --offline` passed. A Windows walkthrough loaded a model from a network share, opened the built-in chat, displayed active-server and preset usage in the deletion confirmation, cancelled that confirmation, and stopped the server from the Dashboard. At the time, Linux/macOS runtime checks and the remaining Windows milestone acceptance were still due; the [README status table](../README.md#status) now says which release each platform's smoke test last passed on, and the checks still open are in [outstanding native checks](platform-parity.md#outstanding-native-checks).

## Optional MCP image patch

The source's image support change is preserved at [`patches/llama.cpp/mcp-images.patch`](../patches/llama.cpp/mcp-images.patch). It changes llama-server's native MCP bridge so image results can reach the built-in WebUI. Copying this patch into ion does not modify an installed engine or enable vision in a text-only model.

The existing `b8702` engine predates the required native MCP bridge and remains unchanged. The patch passes `git apply --check` against `b12110`'s exact `server-mcp.cpp` preimage. A focused MSVC harness using the extracted function passes all 14 cases after patching, compared with 9 of 14 on the baseline. This qualifies the source change and function behavior only: it is not a full engine build, a Windows CUDA integration test or an end-to-end vision demonstration.

Qualification identifiers:

- `server-mcp.cpp` Git blob before patch: `65e39179dfac36770ed552af90e8b7de99f09739`
- Git blob after patch: `338b37267863bf6f89ae5d26dae6b897ffdbfb92`
- Patch SHA-256 with LF line endings: `9b0a452e1ecd159068e70db635c2b7b4eea62b564cd30c6e5ca9da13ee1bd141`

The intended setup is:

1. Build and qualify a compatible llama.cpp engine with the patch applied. Keep the current engine available until the replacement passes its checks.
2. Obtain a vision-capable model and its matching multimodal projector (`mmproj`), and configure the MCP server that supplies image results.
3. Point ion's engine path at the qualified executable. Choose the projector as **Picture file** on Basics ([Picture file](configuration.md#picture-file)) or name it in **Extra arguments**, and supply the MCP options that build supports in **Extra arguments**, in Settings or the preset. ion has no dedicated MCP controls; changing the engine path alone is insufficient.
4. Open the engine's built-in chat and verify an actual MCP image result reaches the model and produces a grounded response. A visible image in the browser alone does not prove the model consumed it.

An engine upgrade, vision-model selection, projector configuration and live MCP validation remain separate work. The new **Open chat** button does not by itself satisfy them.

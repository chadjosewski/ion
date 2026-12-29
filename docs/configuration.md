# Configuration

ion keeps its configuration in a few JSON files. The desktop app writes them
through Settings and Home; you can also read them, and edit them by hand
while ion is closed. This page lists every field. [Install](install.md)
covers setting ion up, and
[Settings, paths and Hugging Face access](settings-and-paths.md) covers how
the Settings page saves, moves and recovers these files.

Absent keys take their defaults, so an older file loads unchanged. ion keeps
keys it does not recognize when it saves `settings.json` or `presets.json`.

## Where files live

`com.ion-llm.app` is ion's data folder on every platform. It is independent of
the app identifier `io.github.cjosewski.ion-llm`, which names only the window's
web data. That web data holds one piece of ion's state: the positions of Home's
movable dividers, kept in the window's local storage. Deleting the web data
(the uninstaller's application-data box on Windows, or the web data folder
itself) resets the dividers to their defaults and touches nothing else.

| What | macOS | Linux | Windows |
| --- | --- | --- | --- |
| `paths.json`, `settings.json`, `presets.json`, `settings.lock`, `presets.lock`, `models.lock` | `~/Library/Application Support/com.ion-llm.app/` | `$XDG_CONFIG_HOME/com.ion-llm.app/` (default `~/.config/com.ion-llm.app/`) | `%APPDATA%\com.ion-llm.app\` |
| Autostart record and local data | `~/Library/Application Support/com.ion-llm.app/` | `$XDG_DATA_HOME/com.ion-llm.app/` (default `~/.local/share/com.ion-llm.app/`) | `%LOCALAPPDATA%\com.ion-llm.app\` (`autostart.json`, `autostart-task.xml`) |
| ion's log, `ion-llm.<date>.jsonl`, one per UTC day, 14 kept | `~/Library/Logs/com.ion-llm.app/` | `$XDG_STATE_HOME/com.ion-llm.app/logs/` (default `~/.local/state/com.ion-llm.app/logs/`) | `%LOCALAPPDATA%\com.ion-llm.app\logs\`, beside `autostart.log` |
| Engine API key | none: MLX has no key and stays on loopback | `$XDG_DATA_HOME/com.ion-llm.app/engine.key` (default `~/.local/share`), created and passed by ion | `%LOCALAPPDATA%\com.ion-llm.app\engine.key`, created and passed by ion |
| Engines ion finds without a setting | – | `~/.local/bin/`, `PATH` and `~/llama.cpp/build/bin/` | `%LOCALAPPDATA%\com.ion-llm.app\engines\llama.cpp\<build>\` |
| Models | `~/models`, or the Models folder in Settings | same | `%USERPROFILE%\models`, or the Models folder in Settings |
| Hugging Face token | `HF_TOKEN`, else the token file (below) | same | same, under `%USERPROFILE%` |
| MLX environment | the Python venv folder in Settings, else `~/.ion-llm/mlx-venv` (the legacy `~/traveller-referee-env` while it is the only one with `bin/python`) | – | – |
| Policy-stop record, written when a launch policy extension stops a server | `~/Library/Application Support/com.ion-llm.app/policy-stop.json` | `$XDG_DATA_HOME/com.ion-llm.app/policy-stop.json` (default `~/.local/share`) | `%LOCALAPPDATA%\com.ion-llm.app\policy-stop.json` |
| Launch policy file, writable only by administrators | `/Library/Application Support/Ion/required-extensions.json` | `/etc/ion-llm/required-extensions.json` | `%ProgramFiles%\ion\required-extensions.json` |

The Settings page shows the resolved paths. `settings.json` and `presets.json`
can be moved (**Settings → Paths**); `paths.json`, the lock files and the
local data folder stay where the table says. The token file is the first of:
`$HF_TOKEN_PATH`, `$HF_HOME/token`, `$XDG_CACHE_HOME/huggingface/token`,
`~/.cache/huggingface/token`.

## `paths.json`

Written by **Settings → Paths → Save paths**. Once it exists, it is where ion
looks for the other files.

| Key | Type | Meaning |
| --- | --- | --- |
| `models_dir` | string, absolute path | The models folder: discovery, downloads and deletion use it. |
| `venv_path` | string or null | macOS: the Python virtual environment that holds `mlx-lm`. Null uses `~/.ion-llm/mlx-venv`, or the legacy `~/traveller-referee-env` while it is the only one with `bin/python`. |
| `llama_server_path` | string or null | Linux and Windows: the `llama-server` executable. Null lets ion search (Windows: its engines folder, then `PATH`, then `~/llama.cpp/build/bin`; Linux: its known build trees, then `~/.local/bin` when `PATH` does not name it, then `PATH`, then `~/llama.cpp/build/bin`. When `PATH` names `~/.local/bin`, `PATH`'s own order decides: with `/usr/bin` first, a `llama-server` there wins). Set this path to choose one. |
| `presets_path` | string, absolute path | Where `presets.json` is. |
| `settings_path` | string, absolute path | Where `settings.json` is. |

Paths are taken as written: no `~` or environment variable is expanded.

## `settings.json`

Server defaults, saved with **Settings → Save defaults**. Every field of
ion's `Settings` type:

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `default_host` | string | `"127.0.0.1"` | The address a new setup binds to. Anything other than loopback (`127.0.0.0/8`, `::1`, `localhost`) needs a confirmation and an engine key; MLX never leaves loopback. |
| `default_port` | number | `8080` | The port a new setup listens on. ion always passes `--port`. |
| `llama_server_path` | string or null | null | An older place for the engine path. Once `paths.json` exists, its `llama_server_path` is used instead; Settings shows a notice when the two differ. |
| `ctx_size` | number or null | `16384` on Windows, `32768` elsewhere | Context size (`--ctx-size`) when a setup sets none. llama.cpp only. |
| `n_gpu_layers` | number or null | null on Windows (the engine fits layers; `999` if it cannot), `999` elsewhere | GPU layers (`--n-gpu-layers`) when a setup sets none. llama.cpp only. |
| `threads` | number or null | null | CPU threads (`--threads`) when a setup sets none; null leaves the engine's default. llama.cpp only. |
| `extra_args` | string or null | null | Extra arguments added to every llama.cpp launch, before a setup's own (see [Extra arguments](#extra-arguments)). |
| `recommended_flags` | boolean | `true` | Adds flash attention, mmap off (`--load-mode none` or `--no-mmap`) and `--log-prefix`, each only in the form the engine's `--help` lists. llama.cpp only. |
| `autostart_recovery` | boolean or null | null | Whether the auto-start launcher restarts a crashed server. Null (never set) counts as on; a first install sets `false`. Written only by **Settings → Auto-start**; Save defaults keeps it. |
| `extensions` | object | absent | Values of launch policy extensions, keyed by extension id. Absent with no extension. |
| `revision` | string | absent | Never stored. The desktop's copy of Settings carries the revision of the file text it was read from, and a save sends it back so only the fields that copy changed are written (see [Saving beside another window](settings-and-paths.md#saving-beside-another-window)). A `revision` key in the file is ignored and kept as written. |
| `ion_defaults` | object | absent | Which launch defaults still hold ion's shipped value, as field name to that value. Written by the desktop app; see [ion defaults](settings-and-paths.md#ion-defaults). |
| `defaults_notice` | boolean | absent | Set when the desktop app first recorded `ion_defaults`, until its one-time notice is dismissed. |

## `presets.json`

Saved setups, the auto-start default and the last started configuration. Shape:

```json
{
  "presets": [
    {
      "id": "p1734000000000000000",
      "name": "Qwen3 8B",
      "model_path": "D:\\models\\qwen3-8b\\Qwen3-8B-Q4_K_M.gguf",
      "host": "127.0.0.1",
      "port": 8080,
      "created_at": 1734000000,
      "ctx_size": 16384,
      "n_gpu_layers": null,
      "threads": null,
      "extra_args": "--jinja",
      "advanced": { "flash_attention": "on", "temperature": 0.7 }
    }
  ],
  "default_id": "p1734000000000000000",
  "last_used": {
    "config": { "model_path": "…", "host": "127.0.0.1", "port": 8080 },
    "preset_id": "p1734000000000000000",
    "per_model": { "…": { "ctx_size": 16384 } }
  }
}
```

| Key | Meaning |
| --- | --- |
| `presets` | The saved setups, in the order Home lists them. |
| `default_id` | The auto-start default: the setup autostart serves. Null when there is none. |
| `last_used` | What the desktop app last started: `config` (a launch configuration, the setup fields below without `id`, `name` and `created_at`, plus an optional `preset_id`), `preset_id` (the setup it came from, if any) and `per_model` (the options last started with each model, keyed by model path). Written after a successful start, without any `--api-key` value. |

Each setup:

| Key | Type | Meaning |
| --- | --- | --- |
| `id` | string | Unique id (`p` and the creation time in nanoseconds). Autostart refers to the setup by it. |
| `name` | string | The name Home shows. |
| `model_path` | string | The model file (GGUF) or folder (MLX). |
| `host`, `port` | string, number | The address the engine binds to. |
| `created_at` | number | Seconds since 1970 (UTC). |
| `ctx_size`, `n_gpu_layers`, `threads` | number or null | As in `settings.json`; null takes the Settings value. llama.cpp only. |
| `extra_args` | string or null | This setup's Extra arguments, after the Settings ones. |
| `advanced` | object, optional | Typed llama.cpp options from the **Runtime** and **Generation** tabs of Home's server panel, and **Model name** from **Basics**; each absent key leaves the engine's own default. Keys and the option each sets: `batch_size` `--batch-size`, `ubatch_size` `--ubatch-size`, `flash_attention` `--flash-attn`, `cache_type_k` `--cache-type-k`, `cache_type_v` `--cache-type-v`, `parallel` `--parallel`, `load_mode` `--load-mode` (or `--mlock`/`--no-mmap` on builds without it), `temperature` `--temp`, `top_p` `--top-p`, `top_k` `--top-k`, `min_p` `--min-p`, `repeat_penalty` `--repeat-penalty`, `seed` `--seed`, `max_tokens` `--predict`, `presence_penalty` `--presence-penalty`, `frequency_penalty` `--frequency-penalty`, `cache_ram_mib` `--cache-ram`, `context_checkpoints` `--ctx-checkpoints`, `stop_strings` `--reverse-prompt`, `kv_unified` `--kv-unified`/`--no-kv-unified`, `kv_unified_per_slot` `--kv-unified-per-slot`, `split_mode` `--split-mode`, `cpu_moe` `--cpu-moe`, `n_cpu_moe` `--n-cpu-moe`, `devices` `--device`, `tensor_split` `--tensor-split`, `main_gpu` `--main-gpu`, `model_alias` `--alias` (see [Model name](#model-name)), `reasoning` `--reasoning` and `reasoning_budget` `--reasoning-budget` (see [Thinking](#thinking)). |
| `nonloopback_confirmed_at`, `nonloopback_confirmed_host` | string, optional | When, and for which host, a bind beyond loopback was confirmed. A setup whose host changes without a new confirmation loses both, and autostart refuses it. |
| `extensions` | object, optional | Launch policy extension values, keyed by extension id. |

## Model name

llama.cpp only. The name clients see for the model, in `/v1/models` and in each
answer. With the field blank they see what llama-server shows by itself: the
model file's path, with its folders. The name changes only what clients see:
ion still knows the model by its file, for the running server on Home, for
deletes and for auto-start.

- Each setup has its own name. Settings has no default, because one name for
  every model would be wrong.
- Spaces around the name are dropped. A comma is refused, because llama-server
  would read it as several names and show the first in alphabetical order.
- llama-server adds up the names it is given, so a server with a Model name must
  get no other. `--alias` or `-a` in Extra arguments as well is refused. A
  `LLAMA_ARG_ALIAS` environment variable is left out of that launch. A
  llama.cpp `config.ini` that names the model stops Check and Start until its
  `alias` (or `a`, `LLAMA_ARG_ALIAS`) line is removed or Model name is cleared.
- The field shows when the engine build lists `--alias`.

## Thinking

llama.cpp only. Some models write out their reasoning before they answer. That
can improve the answer, but it takes time and tokens, and those tokens count
towards **Max tokens**: a low limit can leave an empty answer. Two fields on
**Generation** control it. Neither does anything for a model that cannot think;
such a model starts and answers as before. The behaviour below was tested with
llama.cpp b12110.

| Field | Values |
| --- | --- |
| **Thinking** | On or Off asks the model to think or not. Blank leaves it to the engine, which lets a model that can think do so. |
| **Thinking limit (tokens)** | A whole number from −1. The engine ends the thinking there and the model answers. Blank and −1 are no limit. |

- To avoid thinking, set Thinking to Off rather than the limit to 0. With 0,
  some models think in their answer instead, and one whose chat template opens
  the thinking itself can ignore 0 while it follows 1.
- Off works through the model's chat template. A model that always thinks can
  ignore it; the limit may still work there. Beside Off, the limit counts only
  when a model thinks anyway, for example because a request asks it to.
- Older llama.cpp builds (before b8287) have no `--reasoning`, so Thinking is
  not shown, and take only −1 or 0 as the limit; ion offers no other value
  there. 0 is then the switch that asks a model not to think. It works through
  the chat template, which some of these builds, b6153 for one, use only with
  `--jinja` in Extra arguments. This comes from their source, not from a test.
- A client's request can ask otherwise. `chat_template_kwargs` with
  `enable_thinking` turns thinking on or off, and `reasoning_effort: "none"`
  turns it off unless Thinking is On. `reasoning_budget_tokens`, or
  `thinking.budget_tokens` in `/v1/messages`, replaces the limit, also with a
  higher one.
- A field that is set comes before the environment variables
  `LLAMA_ARG_REASONING` and `LLAMA_ARG_THINK_BUDGET` and the same settings in a
  llama.cpp `config.ini`. With a blank field, those still apply.
- `--reasoning` or `-rea` in Extra arguments is refused beside Thinking, and
  `--reasoning-budget` beside the limit. So is `--chat-template-kwargs` with
  `enable_thinking` beside Thinking, because the engine would follow it instead.
- With `--no-jinja` in Extra arguments, neither field does anything.
- Each field shows when the engine build lists its option, or when a value is
  saved.

## Extra arguments

Extra arguments are split into words the way Start passes them to the
engine; no shell runs and nothing is expanded.

- **Linux and macOS**: POSIX quoting. Whitespace separates words; single
  quotes keep their contents as typed; double quotes too, except that `\`
  escapes `$`, `` ` ``, `"` and `\` inside them; outside quotes `\` escapes the
  next character. `#` is an ordinary character.
- **Windows**: whitespace separates words; single or double quotes group a
  word and are removed; a backslash is an ordinary character, so
  `C:\models\x.gguf` stays as written.
- JSON values go in single quotes: `--chat-template-kwargs '{"reasoning_effort":"low"}'`.
  Bare JSON is refused, because the split would remove its double quotes.
- An unclosed quote (or, on Linux and macOS, a trailing backslash) is refused.
- `--host`, `--port`, `-m` and `--model` are refused, also as `--flag=value`:
  ion sets them from the setup.
- Prefer `--api-key-file <path>` to `--api-key <value>`: a literal key is
  visible in the process list. ion never writes a key value to its log or to
  `last_used`.

## Models folder on another drive

ion reads one models folder (**Settings → Paths → Models folder**). To keep
the default `~/models` while the files live elsewhere, link it:

- Linux and macOS: `ln -s <folder on the other drive> ~/models`. A dangling link (the
  drive is not mounted) counts as a missing folder; ion does not fall back
  to another one.
- Windows: `mklink /J "%USERPROFILE%\models" "D:\models"` in Command Prompt
  creates a junction. Junctions have not been tested with ion; choosing
  `D:\models` in Settings is the tested route. Mapped drive letters may be
  absent at sign-in, so autostart should use a local path or a UNC path
  (`\\server\share\models`) the account can read.

Changing the folder does not move model files or update the model paths in
saved setups.

## Windows autostart files

`autostart.json` records which setup and which `ion-llm.exe` the sign-in task
runs; `autostart-task.xml` is the task definition ion registered. ion
writes both when Settings installs autostart and deletes both when Settings
removes it. Uninstalling ion keeps them, so installing ion again into the
same folder restores the task. Do not edit them; ion checks the task against
`autostart.json` before it changes or stops it, and so does the installer.

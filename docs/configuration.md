# Configuration

ion keeps its configuration in a few JSON files. The desktop app writes them
through Settings and Home; you can also read them, and edit them by hand
while ion is closed. This page lists every field. [Install](install.md)
covers setting ion up, and
[Settings, paths and Hugging Face access](settings-and-paths.md) covers how
the Settings page saves, moves and recovers these files.

Absent keys take their defaults, so an older file loads unchanged. ion keeps
keys it does not recognize when it saves `settings.json` or `presets.json`,
except inside a setup's `advanced` and inside `last_used`: an older ion removes
the options it does not know from there. v0.3.1 and earlier, for example, remove
**Model name**, **Thinking**, **Thinking limit**, **Repeated text** and **Picture
file**. Copy `presets.json` before you go back to an older version.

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
| Engines ion finds without a setting | – | `~/.local/share/com.ion-llm.app/engines/llama.cpp/<build>/` (or below `$XDG_DATA_HOME`), `~/.local/bin/`, `PATH` and `~/llama.cpp/build/bin/` | `%LOCALAPPDATA%\com.ion-llm.app\engines\llama.cpp\<build>\` |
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
| `llama_server_path` | string or null | Linux and Windows: the `llama-server` executable. Null lets ion search (Windows: its engines folder, then `PATH`, then `~/llama.cpp/build/bin`; Linux: its engines folder, then its known build trees, then `~/.local/bin` when `PATH` does not name it, then `PATH`, then `~/llama.cpp/build/bin`. When `PATH` names `~/.local/bin`, `PATH`'s own order decides: with `/usr/bin` first, a `llama-server` there wins). Set this path to choose one. |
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
| `allowed_web_pages` | string or null | null | The web pages that may read a server's answers, as addresses separated by spaces or commas (see [Web pages that may read the answers](#web-pages-that-may-read-the-answers)). |
| `recommended_flags` | boolean | `true` | Adds flash attention, mmap off (`--load-mode none` or `--no-mmap`) and `--log-prefix`, each only in the form the engine's `--help` lists. llama.cpp only. |
| `metrics` | boolean | `false` | Passes `--metrics`, so a monitoring tool can read the server's usage figures (see [Usage figures for monitoring tools](#usage-figures-for-monitoring-tools)). llama.cpp only. |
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
| `advanced` | object, optional | Typed llama.cpp options from the **Runtime** and **Generation** tabs of Home's server panel, and **Model name** and **Picture file** from **Basics**; each absent key leaves the engine's own default. Keys and the option each sets: `batch_size` `--batch-size`, `ubatch_size` `--ubatch-size`, `flash_attention` `--flash-attn`, `cache_type_k` `--cache-type-k`, `cache_type_v` `--cache-type-v`, `parallel` `--parallel`, `load_mode` `--load-mode` (or `--mlock`/`--no-mmap` on builds without it), `temperature` `--temp`, `top_p` `--top-p`, `top_k` `--top-k`, `min_p` `--min-p`, `repeat_penalty` `--repeat-penalty`, `seed` `--seed`, `max_tokens` `--predict`, `presence_penalty` `--presence-penalty`, `frequency_penalty` `--frequency-penalty`, `cache_ram_mib` `--cache-ram`, `context_checkpoints` `--ctx-checkpoints`, `stop_strings` `--reverse-prompt`, `kv_unified` `--kv-unified`/`--no-kv-unified`, `kv_unified_per_slot` `--kv-unified-per-slot`, `split_mode` `--split-mode`, `cpu_moe` `--cpu-moe`, `n_cpu_moe` `--n-cpu-moe`, `devices` `--device`, `tensor_split` `--tensor-split`, `main_gpu` `--main-gpu`, `model_alias` `--alias` (see [Model name](#model-name)), `reasoning` `--reasoning` and `reasoning_budget` `--reasoning-budget` (see [Thinking](#thinking)), `spec_type` `--spec-type` (only `ngram-mod`; see [Repeated text](#repeated-text)), and `mmproj` `--mmproj` (see [Picture file](#picture-file)). |
| `nonloopback_confirmed_at`, `nonloopback_confirmed_host` | string, optional | When, and for which host, a bind beyond loopback was confirmed. A setup whose host changes without a new confirmation loses both, and autostart refuses it. |
| `options_confirmed` | object, optional | What was confirmed of the [options that act on this computer](#options-that-act-on-this-computer): `confirmed_at` (when), `host` (for which address) and `grants` (what was allowed: tool names, folders and files, and a hash in place of a value that can hold keys). Another host, or a launch that allows more, needs a new answer. An answer ion cannot read counts as none. |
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
- The field shows when the engine build lists `--alias`. With another build, a
  name that is already set can only be cleared.

## Thinking

llama.cpp only. Some models write out their reasoning before they answer. That
can improve the answer, but it takes time and tokens, and those tokens count
towards **Max tokens**: a low **Max tokens** can leave an empty answer. Two fields on
**Generation** control it. Neither does anything for a model that cannot think;
such a model starts and answers as before. The behaviour below was tested with
llama.cpp b12110.

| Field | Values |
| --- | --- |
| **Thinking** | On or Off asks the model to think or not. Blank leaves it to the engine, which lets a model that can think do so. |
| **Thinking limit (tokens)** | A whole number from −1. The engine ends the thinking there and the model answers. Blank and −1 are no limit. |

- To avoid thinking, set Thinking to Off rather than the limit to 0. With 0,
  some models think in their answer instead, and one whose chat template opens
  the thinking itself can ignore 0 while it follows 1. If the model ignores Off
  too, set the limit to 1.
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
  turns it off unless Thinking is On. `reasoning_budget_tokens` from 0 up, or
  `thinking.budget_tokens` in `/v1/messages`, replaces the limit, also with a
  higher one; `thinking` of type `enabled` without a number sets 10,000.
- A field that is set comes before the environment variables
  `LLAMA_ARG_REASONING` and `LLAMA_ARG_THINK_BUDGET` and the same settings in a
  llama.cpp `config.ini`. With a blank field, those still apply.
- `--reasoning` or `-rea` in Extra arguments is refused beside Thinking, and
  `--reasoning-budget` beside the limit. So is `--chat-template-kwargs` with
  `enable_thinking` beside Thinking, because the engine would follow it instead.
- With `--no-jinja` in Extra arguments, neither field does anything.
- Each field shows when the engine build lists its option, or when a value is
  saved.

## Repeated text

llama.cpp only. **Repeated text** on **Runtime** can speed up answers that
repeat text of the conversation, such as code copied with one change. On starts
the engine with `--spec-type ngram-mod`: it guesses the next words from text it
has already seen, earlier requests included, and the model checks the guesses
together. It needs no second model file. Blank changes nothing.

Measured with llama.cpp b12110 on Windows, on one GeForce RTX 5070 Ti (Llama 3.1 8B,
Q4_K_M) and on two of them (Qwen3 30B A3B, Q4_K_M), in tokens per second:

| One request at a time (**Parallel slots** 1; Qwen3 with **Thinking** Off) | Without | With On |
| --- | --- | --- |
| Llama, code repeated with one change | 142 to 144 | 579 to 820 |
| Llama, ordinary text | 145 | 137 to 145 |
| Qwen3, code repeated with one change | 202 to 211 | 518 to 731 |
| Qwen3, ordinary text | 201 to 215 | 212 to 213 |

The gain was larger when the server had already answered another question about the
same code: 820 instead of 579 to 592 for Llama, 731 instead of 518 to 543 for Qwen3,
in one run each. A list copied with a change in every line, and code repeated with a
comment on each line, gained nothing or next to nothing.

| Four requests at once, two of them repeating code (Llama, **Parallel slots** blank) | Without | With On |
| --- | --- | --- |
| Each of the two that repeat code | 106 to 108 | 391 to 622 |
| Each of the two ordinary ones, while the others repeat | 106 to 108 | 64 to 73 |
| Each of the two ordinary ones, over the whole answer | 106 to 109 | 111 to 117 |
| All four together | 372 to 391 | 405 to 417 |

So the ordinary answers were slower while the others repeated text, and faster again
once those had ended.

**With Parallel slots set to 4, leave it off if only some requests repeat text.** The
ordinary answers then fell to between 53 and 65 while the others repeated text. With
that setting the engine also dropped to about 50 in most runs when only two of the
four were still answering, with On and without it, and with On those two often had
most of their answer left. Over the whole answer they reached 52 to 114 with On and
98 to 107 without, and all four together 196 to 407 with On and 357 to 390 without.

On the card, On took 2 MiB more memory for Llama with **Parallel slots** at 1, and
42 MiB with 4. For Qwen3 it was about 60 MiB on average; other programs used the
second card too, so this is not exact. The engine also took about 50 MiB more of the
computer's memory with one slot, and about 80 MiB with four.

The figures below are from the same llama.cpp build and small models, on a CPU that
also did other work:

| Answer, in tokens per second | Without | With On |
| --- | --- | --- |
| Code repeated with one change | 15 to 28 | 28 to 80 |
| Code repeated with a comment on each line | 7 to 25 | 15 to 18 |
| Ordinary text, one request at a time | 9 to 30 | 11 to 20 |
| Ordinary text, while other requests repeated text | 14 to 22 | 7 to 16 |

- For an ordinary answer the engine made no guess, so there was nothing to gain.
  Nor was there a clear gain for the code with a comment on each line: only 19
  of 128 guessed tokens were right.
- It can also make an answer slower: with four parallel slots, the ordinary
  answers lost speed in every round while the repeating ones gained.
- The text of an answer can change, even with a fixed seed and a temperature
  of 0. Many answers stayed the same, but some differed from the one without
  it, and a question asked again on the same server was answered differently.
- On the CPU it took more memory: about 50 MiB with one slot. With four it was 160 MiB
  when two of them repeated text and 220 MiB when all four did. The model had
  1 billion parameters.
- It worked with parallel slots, `--context-shift` and a picture file.
- The engine can start and serve without it, for example with an embedding
  model. While a server started with On runs, **Observed request values** on
  **Live** says what the engine reports: on, that it runs without it, or not
  known when it does not answer.
- Each parallel slot needs room for 65 tokens in one batch. With less, b12110
  stops in the middle of an answer, so ion refuses to start: raise **Batch
  size** or lower **Parallel slots**. The default Batch size, 2048, is enough
  for 31 slots. With `--embedding` or `--rerank` in Extra arguments the engine
  uses **Micro-batch size** as the batch too; its default, 512, is enough for 7
  slots. ion counts automatic slots as four, and does not see a batch
  size or a number of slots that a llama.cpp `config.ini` sets.
- The engine adds up the kinds of guessing that are set in several places
  instead of using one. So `--spec-type` or `--spec-default` in Extra arguments
  is refused beside On.
- Newer engine builds do not use a draft model beside On: b12110 loaded an
  ordinary one and made no use of it. Without On, b11000 and b12110 choose the
  kind of guessing for some draft models by themselves, but only while none is
  set. An older build, b9200, uses both. What these builds do with other draft
  models and what b9200 does is read from their source, not tried. So
  `--spec-draft-model` (`-md`) and `--spec-draft-hf` (`-hfd`) in Extra arguments,
  in every spelling, are refused beside On, with every build.
- A start on this computer is also refused beside On when an environment
  variable (`LLAMA_ARG_SPEC_TYPE`, `LLAMA_ARG_SPEC_DRAFT_MODEL`,
  `LLAMA_ARG_SPEC_DRAFT_HF_REPO`) or a llama.cpp `config.ini` sets one of these.
  With the field blank, all of them work as before.
- The field shows when the engine build lists `ngram-mod` and its own options
  (b9200 does, b8600 does not, by their source), or when a value is saved.

## Picture file

llama.cpp only. A model that can look at pictures comes as two files: the model
and a smaller one, the multimodal projector, often named `mmproj-….gguf`.
**Picture file** on Basics, in Home's server panel, chooses the second one for a
setup. It is saved in the setup's `advanced` options in `presets.json`:

```json
"advanced": { "mmproj": "D:\\models\\SmolVLM\\mmproj-SmolVLM-256M-Instruct-Q8_0.gguf" }
```

ion then starts llama-server with `--mmproj` and that file, and clients can send
pictures in `/v1/chat/completions`. The behaviour below was tested with
llama.cpp b12110.

- The key is absent by default, and ion never adds it by itself. A setup without it starts
  as before, also when a projector lies beside the model.
- The list has the files ion found near the model that may belong to it, with
  **(best guess)** at the likeliest one by its name, its place and its precision,
  when ion can tell. **None** is the default. **Path** beside it takes the full path of
  any other file, and **List** goes back.
- A saved file that is gone or refused stays in the field until another one,
  **None** or **Reset** is chosen. The reason shows beside it once a check or a
  start has refused the file.
- The field shows when the engine build has `--mmproj`, or when a file is saved.
- **Vision**, or a small picture where the list is narrow, marks each model on
  Home for which ion found such a file. It says that the file is there, not that
  the two work together or how well the model sees.
- When a preset names a picture file, Doctor has a line **Picture files** under
  Models. It judges each of those files as a start would, together with the
  Extra arguments and the engine's options, and names the presets whose file is
  missing or refused, with the reason. A file that cannot be read within ten
  seconds, for example on a network drive that does not answer, is named too.
- Before a start, at Check and at sign-in, ion reads the start of the file and
  refuses one that is missing, cannot be read, is not a GGUF file, is cut off, or
  is a model instead of a projector. It also refuses a projector whose width is
  another than the model's, unless Extra arguments, an environment variable or a
  llama.cpp `config.ini` could make the engine load another model, or Extra
  arguments change the model's metadata (`--override-kv`). The refusal
  names the file; at sign-in, ion's log says only that the picture file was
  refused, because that log holds no paths. The engine itself finds these
  problems only after it has loaded the whole model.
- What the file's start does not show is left to the engine: damaged contents, a
  kind of projector the engine build does not know, or two files of the same
  width that do not belong together. Such a pair may start and answer wrongly.
- `--mmproj`, `-mm`, `--mmproj-url`, `-mmu`, `--mmproj-auto`, `--no-mmproj` and
  `--no-mmproj-auto` in Extra arguments are refused beside it. A setup that uses
  them without `mmproj` keeps working as before.
- With an address beside the file, llama-server downloads into that file. A
  `LLAMA_ARG_MMPROJ_URL` environment variable is therefore left out of that
  launch, and a llama.cpp `config.ini` with `mmproj-url` (or `mmu`) stops Check
  and Start until that line is removed.
- The picture file needs memory of its own, somewhat more than its size.
  llama-server counts it when it fits the model to the graphics cards
  (`--fit`). ion itself neither measures it nor says that a setup fits. With a
  launch policy extension that checks the fit, that answer is the extension's,
  and only it can say whether the picture file is counted.
- A complete projector with `mmproj` in its name is not listed as a model, so it
  has no delete of its own. One with another name is listed; its delete names the
  setups that use it and waits while a server uses it. Deleting a model leaves the
  projectors in its folder, except for one that ion downloaded, when you tick it:
  see [Deleting the picture file](#deleting-the-picture-file).

Pictures come from whoever can use the server. ion checks none of them; the
engine reads them. An address in a request (`http://` or `https://`) makes the
server fetch it, at most 10 MB in 10 seconds, also from your own network. Data
that it cannot read as a picture goes to `ffprobe`, when that program is
installed. A request cannot name a file on this computer: llama-server refuses
that without `--media-path`, which ion does not offer. Leave it out of Extra
arguments, and let only people you trust use such a server.

### Downloading the picture file

When a Hugging Face repository has a picture file, **Start download** for one
quant first shows what it offers, and nothing is downloaded yet. The same step
fetches the picture file later for a model that is already there. A repository
without one, a blank quant filter (every file) and MLX downloads have no such
step.

- The list names each picture file with its precision, its size and what is in
  the folder under its name. A file counts as one when its name contains
  `mmproj` and ends in `.gguf`, and when ion would find it for this model. The
  text below adds up what is still to download and how long that takes at
  100 Mbit/s.
- ion preselects a file that is already there, whole or partly, unless its name
  points to another model; else the likeliest by name, folder and precision. When
  nothing says that a file belongs to the model, none is preselected. **No picture file** downloads the model alone.
- The picture file comes from the same version of the repository and is checked
  like the model's files. It is fetched last: when it fails or is cancelled, the
  model is complete, and the message names the missing file. Start the same
  download again to continue it.
- All quants of a repository share one folder, so the second one uses the picture
  file that is there.
- A file of that name that ion did not download, or that was changed since, is
  never replaced: it cannot be chosen, or the download stops there and says so.
  An older version ion downloaded itself is replaced; the list says so when ion
  can tell before the download.
- When only picture files match a quant, nothing is downloaded, and ion says so.
  A blank quant filter downloads every file of such a repository.
- When the installed model has a newer version, **Only the picture file** leaves
  the model as it is.
- Downloading changes no setup. Pictures stay off until a setup names the file.
- While the picture file is only partly downloaded, **Your models** lists it as an
  incomplete picture file, which can be deleted there. A whole one is not
  listed; it can go with the last model of its folder, as the next section says.

### Deleting the picture file

When you delete the last model of a folder that ion downloaded, the question also
offers the picture file there, with its name and size. It stays unless you tick
its box. That box is apart from the one for other files that came with a model.
When ion downloaded several picture files there, one box takes all of them, and
there is no box while a server uses one of them.

- ion offers a file only when its record of the download lists it, with the size
  the file still has and a time less than two seconds from its own (some disks
  round times), and when it can read it as a projector. It does not read the whole
  file again, so a change that kept the size and that time goes unnoticed. That
  record also lists a file you put there yourself when a download found it to be
  the same as the repository's.
- ion does not offer it while another model may need it: any other model in that
  folder, whole or partly downloaded, or one in the models folder that ion would
  pair with it by name. A model in that folder that a download renamed with
  `.before-update`, or `.before-update-2` and so on, at the end counts too: delete or move that file first if you
  no longer need it. Nor does ion offer it when it cannot look through the whole
  folder, when an interrupted delete left files there, or when an interrupted
  update there is not finished. A setup that names it does not stop the offer.
- The question names what uses the file: setups, Extra arguments in Settings and
  auto-start. With the box ticked, these need the second confirmation, as those of
  the model do. While a server uses the file it has no box and stays; the model
  can still be deleted when no server uses that.
- Files such as `README.md` that ion downloaded with the model, and that are
  unchanged, are deleted with the last model when no picture file, whole or partly
  downloaded, stays in the folder. With an offered picture file they stay or go.
  When nothing else is left, the folder goes too.
- ion first moves the files aside. When one cannot be moved, for example because a
  program has it open, ion puts the others back and deletes nothing. If a file
  cannot be put back, or cannot be removed after that, the message names it and
  where it is.

A picture file that is not offered stays, with its folder; remove it by hand when
you no longer need it. So does one you kept when you deleted the last model. To
have it offered again, download one of the repository's models to that folder.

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
- Options that let a model or a client run programs, change files or open this
  computer to others need your confirmation; see [Options that act on this
  computer](#options-that-act-on-this-computer). Settings says so beside its
  field, because they then apply to every setup.

## Options that act on this computer

Some engine options let a model, or anyone who uses the server, do more than
get answers: run programs, change or read files, reach other servers, or open
the server to other computers. From v0.4.0, ion asks before it starts a server
with one of them. For llama-server (the list is that of b12110):

| Option | What it allows |
| --- | --- |
| `--tools`, `--agent` (`-ag`) | The tools named, or all: run programs, change files, read files. They act on this computer, and also in any running Docker or Podman container, or on any computer your SSH keys open, that a request names (header `x-tool-runtime`). `--agent` also turns on the MCP proxy. |
| `--tools-runtime` | Where the tools run when a request names no place: a container or another computer. It keeps no request from naming another. Asked only while a tool is on. |
| `--mcp-servers-config`, `--mcp-servers-json` | Starts the programs named there, for the model and every client to use. |
| `--ui-mcp-proxy` (`--webui-mcp-proxy`) | Every client can reach other servers through this computer. |
| `--connect`, `--connect-code` | Opens the server to other computers over the internet, to whoever has the code: yours, or one that llama-server makes at each start. llama-server writes either to its log. `--connect-code` is asked about only together with `--connect`. |
| `--media-path`, `--path` | Every client can have the pictures, sound and video in that folder read, or read its files. |
| `--slot-save-path` | Every client can write files into that folder. |

For MLX it is `--trust-remote-code`: programs in a model's folder run on your
Mac, and a request can name another model than the one you started.

ion looks for them wherever the engine does: Extra arguments in Settings and of
the setup, the `LLAMA_ARG_*` variables, a llama.cpp `config.ini`, and what a
launch policy extension adds. An option that is switched off again, such as
`--agent` followed by `--no-agent`, is not asked about, also when one is in
Settings and the other in the setup. To tell an option from the value of the one
before it, ion reads the engine's `--help`. When that fails, whatever is unclear
counts as turned on, so ion asks.

**The question.** **Start server**, **Switch to this**, **Start the previous
configuration** and saving a setup ask in the server panel, on the line where
ion asks about network access. It names the options, and then says what each one
allows, with its value and where it is set. The line is cut when it is too long;
point at it, or move to it with the Tab key, to read all of it.
ion shows the value of `--mcp-servers-json` and the code of `--connect-code`
neither in the question nor in the launch arguments, and does not write them to
its own log. With `--connect`, llama-server itself writes the code to its output,
so it is in the server log and in `autostart.log`. When the setup also listens beyond this computer, the one
question covers both. What a launch policy extension adds is known only after
your answer, so it can take a second question, which names everything again. A
running server is not stopped before you answer. Only when the check before the
stop gives no answer in time, or something changes between it and the start, can
the question come after the stop. ion then offers the stopped
server's configuration again.

**How long the answer holds.** It is saved with the setup. ion asks again when
the setup would allow more than you confirmed: another option, another tool,
another folder, file or place where the tools run, another code, another host, or
any change of the MCP servers' file or JSON. This is so too when the change is in Settings, a variable or `config.ini`,
which every setup shares: each setup then needs its own answer. A changed port
or temperature, or an option taken away, does not ask again, except
`--tools-runtime` and `--connect-code`: without them the tools run on this
computer, or llama-server makes a code of its own. A start whose unsaved changes
turn on something you have not confirmed asks each time; the setup then keeps the
answer only for its saved options and for what a launch policy extension added. A
start without a saved setup keeps no answer, so it asks each time.

ion reads the file that `--mcp-servers-config` names, and asks again when its
contents changed. A start fails with a message when ion cannot read that file or
a `config.ini`.

**What ion does not notice:**

- a changed program that an MCP server file names, or changed files in a folder
  you confirmed;
- a file changed between ion's check and the moment the engine reads it;
- an option of the same kind that a newer llama-server adds: the list is
  b12110's;
- a script that you set as the engine and that adds options itself.

**Auto-start.** Nobody can answer at sign-in, so ion does not start a setup
without the answer; see [Windows
autostart](windows-autostart.md#setups-that-need-an-answer-first).
**Set as auto-start default** asks first.

ion does not ask about options that only make the engine itself load, fetch or
write something: a model or projector from a URL or Hugging Face, a chat template
file, a log file or a grammar file. The model and clients cannot use those.

## MLX runs without downloads

macOS only. The MLX server loads the model that a request names, and would
download one that is not on the disk. ion therefore starts it with
`HF_HUB_OFFLINE=1`, from Home and at sign-in, and takes `MLXLM_USE_MODELSCOPE`,
which chooses another download site, out of its environment. Downloads you start
in ion are not affected.

- A client can still name another model that is on the disk, by its folder or, if
  it is in the Hugging Face cache, by its repository name. The server answers a
  request for any other model with an error.
- `--draft-model` in Extra arguments takes a model folder, or the name of a
  repository that is already in the Hugging Face cache. With any other name the
  start does not succeed. Download the model first, then name its folder.
- `--adapter-path` takes a folder, as before. The server never downloaded
  adapters.
- `HF_HUB_OFFLINE=0` in ion's environment has no effect, although the server's own
  error message suggests it. There is no setting that allows the downloads.
- With `--trust-remote-code` in Extra arguments, tokenizer code that a model takes
  from another repository must already be in the Hugging Face cache. Otherwise the
  start does not succeed, and the server's error speaks of a failed connection.
- This does not cover pictures. Some versions of mlx-lm newer than the recommended
  one (seen in 0.32.2, not in 0.31.2) fetch the web address of a picture that a
  chat request names.

ion adds a line to the log in three cases only: a `--draft-model` that is no folder
on this computer, `HF_HUB_OFFLINE` turned off, and ModelScope turned on. The line
is in the server log after a start from Home, and in ion's log after a start at
sign-in. [SECURITY.md](../SECURITY.md) says what a request can still do.

## Web pages that may read the answers

A web page open in your browser can send requests to a server on this
computer. The engine tells the browser which pages may read its answers, and
both engines name any page by default. From v0.4.0, ion names only the server's own
address, `http://127.0.0.1:<port>`, however the server starts: from Home, at
sign-in, or when ion brings the previous server back. The launch arguments
show it as ion's, or as Settings' once you name pages there.

llama-server's own page (**Open chat**) needs nothing. Nor does a client that
calls the server at `127.0.0.1` or `localhost` and sends no `Origin`, the
header in which a browser names the page: `curl`, a script, or a web interface
whose server, not its page, calls the engine there. These need to be allowed:

- **A chat client that runs in the browser** from another address, also from
  another port on this computer. Name its address in Settings, as below.
- **An app or an extension that sends an `Origin` of its own**, as desktop
  apps and extensions built from web pages may. When it is not an `http` or
  `https` address, such as `app://…` or `tauri://localhost`, Settings does not
  take it. Give the engine's own option in Extra arguments instead, for example
  `--cors-origins tauri://localhost` or `--allowed-origins tauri://localhost`.
- **A client that uses another name for this computer**, with llama-server
  b12311 and later. They refuse every request that arrives on `127.0.0.1` or
  another loopback address under a name other than `localhost` or such an address,
  also one without an `Origin`. That can be the computer's own name, which
  Debian and Ubuntu resolve to `127.0.1.1`, the name of a reverse proxy that
  passes it on, or the name a container has for this computer. In Settings, name
  the address the client opens: `http://<that name>:8080`, for example, or
  `https://<that name>`, with no port, for a proxy with HTTPS on port 443. A
  proxy on another port must pass that port on in the `Host` header too.

To allow an address, name it in **Settings → Server defaults → Allowed web
pages**, for example `http://localhost:3000`, and start the server again. It
applies to every server ion starts, on both engines. The address is the page's
scheme (`http` or `https`), host and port, with no path and no `/` at the end,
as the browser sends it: `http://localhost:3000` and `http://127.0.0.1:3000`
are two addresses. Spaces or commas separate up to 16 of them; `*` is not
taken. Addresses that an edit of `settings.json` left unusable are not passed
on: the server starts with no other page allowed, and the log says so.

A llama-server before b12963, so also the recommended b12110, cannot take
several addresses: with more than one, no page can read the answers. Settings
says so beside the field, and the launch arguments and the log say so at the
start. Name one there, or use a newer llama-server.

The engine's own option, `--cors-origins` for llama-server or
`--allowed-origins` for MLX, in Extra arguments, in Settings or for one setup,
takes the place of the addresses in Settings; `*` there allows any page. So do
`LLAMA_ARG_CORS_ORIGINS` and a llama.cpp `config.ini` that sets the pages. A
launch policy extension cannot set the pages, in the launch or in Settings.
When an extension has stopped the auto-start server, changing the pages does not
end that stop, as changing another argument would: use **Acknowledge stop** in
**Settings → Auto-start on login**.

llama-server limits itself to pages of this computer when its server tools, MCP
servers or MCP proxy are on (`--tools`, `--agent`, `--mcp-servers-config`,
`--mcp-servers-json`, `--ui-mcp-proxy`) and nothing names the pages. ion does
not widen that: it then names only the server's own address, not the ones in
Settings, and the log says so. To allow a page all the same, one you trust with
those tools, give `--cors-origins` in Extra arguments. This looks at your own
arguments, variables and `config.ini`: when a launch policy extension turns the
tools on, the pages in Settings stay allowed.

llama-server b12311 and later also refuse a request from a page that is not
allowed, instead of only withholding the answer.

llama-server has the option from b10010 and mlx-lm from 0.31.2. ion reads
llama-server's `--help`, or mlx-lm's own code, to find out. An engine without
the option, or one ion cannot read, starts without a limit, and ion's log and
the server log say so.

## Claude Code and Codex CLI with a local model

llama-server also answers the requests of two coding clients: Claude Code
(`/v1/messages`) and Codex CLI (`/v1/responses`). ion adds nothing for this and
writes no file of theirs; you set the client up yourself. It works with
llama.cpp only: the MLX server ion uses on a Mac (mlx-lm 0.31.2) does not have
these addresses.

Tried on Windows on 2026-12-28 and 2026-12-29 with llama-server b12110, Claude
Code 2.1.358 and Codex CLI 0.179.0, each with one-off commands (`claude -p`,
`codex exec`): a plain answer, a streamed answer, and a tool call that wrote a
file. Longer sessions and the interactive screens were not tried. llama.cpp makes
no strong claim that these addresses match the originals, so another version of
the client or the engine may behave differently. Anthropic
[does not support](https://code.claude.com/docs/en/llm-gateway) using Claude Code
with models other than Claude.

You need:

- **A model that can use tools.** The clients act only through tool calls. With a
  very small model, plain answers worked, but many tool calls were wrong.
- **A large context.** Before your first word, Claude Code sends about 13,000
  tokens of its own instructions and Codex about 8,000. The examples below were
  tried with **Context size** at 40,960; set it there or higher if the model and
  your memory allow it. At ion's Windows default, 16,384, Claude Code still wrote
  one small file, without the two limits shown below; Codex was not tried there.
  When the context is too small, the client shows
  `exceeds the available context size`.
- **The engine API key.** ion creates it when it first starts a server and keeps
  it in the file `engine.key`. The examples below read it from there into a
  variable that lasts until you close the terminal. Do not type or paste the key
  itself into a command: PowerShell and Linux shells keep most of what you enter
  in a history file, and the key stays the same from one start to the next. If
  your Extra arguments give the server another key, ion's does not work. If the
  file you name with `--api-key-file` holds only that key, read it in the same
  way; put a key that you give with `--api-key` in such a file first.

**Copy API key** in Home's server panel, while a server runs, puts the same key
on the clipboard, for a client that asks for it in a window of its own. A
clipboard history tool may keep it. In PowerShell the examples can take the key
from the clipboard too: choose **Copy API key**, then type `Get-Clipboard` in
place of `(Get-Content ... -Raw).Trim()`. Type it, because copying anything
else first, such as an example from this page, replaces the key.

Use the port your server runs on in place of `8080`. The model name can be
anything, `local` here: llama-server answers with the model it has loaded. Both
clients warn that they do not know the name; they worked all the same.

Neither client needed a login or the internet: in the trial they could reach
only the server on this computer. To stop their own update checks and usage
statistics, set `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` to `1` for Claude
Code, and `check_for_update_on_startup = false` and, under `[analytics]`,
`enabled = false` in Codex's `config.toml`.

### Claude Code

In PowerShell:

```powershell
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8080"
$env:ANTHROPIC_AUTH_TOKEN = (Get-Content "$env:LOCALAPPDATA\com.ion-llm.app\engine.key" -Raw).Trim()
$env:ANTHROPIC_MODEL = "local"
$env:CLAUDE_CODE_MAX_CONTEXT_TOKENS = "40960"
$env:CLAUDE_CODE_MAX_OUTPUT_TOKENS = "4096"
claude -p "What is the capital of France?"
```

In a Linux shell, write each as `export ANTHROPIC_BASE_URL=http://127.0.0.1:8080`,
and the key as

```bash
export ANTHROPIC_AUTH_TOKEN="$(cat "${XDG_DATA_HOME:-$HOME/.local/share}/com.ion-llm.app/engine.key")"
```

- The address has no `/v1` at the end.
- Set `CLAUDE_CODE_MAX_CONTEXT_TOKENS` to the server's Context size. Without it
  Claude Code takes an unknown model to have room for a million tokens.
- Claude Code keeps room for an answer of up to 32,000 tokens. With a context of
  40,960 it therefore began to shorten the conversation after two steps;
  `CLAUDE_CODE_MAX_OUTPUT_TOKENS` at 4,096 stopped that.
- A one-off command may write files only if you allow it. The trial added
  `--allowedTools Write` at the end.
- `ANTHROPIC_API_KEY`, filled the same way, works in place of
  `ANTHROPIC_AUTH_TOKEN`.
- With a wrong key it tries again for about three minutes, then says
  `API Error: 401 Invalid API Key`.

### Codex CLI

Codex reads a server's address from a file. A profile keeps your other settings
as they are: create `ion.config.toml` in Codex's folder (`~/.codex`, on Windows
`%USERPROFILE%\.codex`) with

```toml
model = "local"
model_provider = "ion"
model_context_window = 40960

[model_providers.ion]
name = "ion"
base_url = "http://127.0.0.1:8080/v1"
env_key = "ION_API_KEY"
```

and start Codex with that profile:

```powershell
$env:ION_API_KEY = (Get-Content "$env:LOCALAPPDATA\com.ion-llm.app\engine.key" -Raw).Trim()
codex exec --profile ion "What is the capital of France?"
```

In a Linux shell, the key line is

```bash
export ION_API_KEY="$(cat "${XDG_DATA_HOME:-$HOME/.local/share}/com.ion-llm.app/engine.key")"
```

- The address ends in `/v1`.
- Set `model_context_window` to the server's Context size.
- `env_key` is the name of the variable that holds the key, not the key.
- As above, `codex exec` may only read files. The trial that wrote a file in the
  current folder on Windows had these lines in `ion.config.toml` too, the first
  two above `[model_providers.ion]` and the last two at the end:

  ```toml
  sandbox_mode = "workspace-write"
  approval_policy = "never"

  [windows]
  sandbox = "unelevated"
  ```

  With them Codex runs the model's commands without asking you.
- Outside a Git repository, `codex exec` also needs `--skip-git-repo-check`.
- llama-server leaves out Codex's web search and its grouped tools, among them
  the ones for subagents, so the model cannot use them.
- With a wrong key it tries five more times, then says
  `401 Unauthorized: Invalid API Key`.

## Usage figures for monitoring tools

llama-server can report how much it is used and how fast it answers: counts of
prompt and answer tokens, the time they took, and how many requests it is
working on or has waiting. They hold no text of a request or an answer. A
monitoring tool such as Prometheus reads them at
`http://127.0.0.1:<port>/metrics`.

Turn on **Settings → Server defaults → Usage figures**, save, and start the
server again. It applies to every llama-server ion starts, at sign-in too. ion
then passes `--metrics`, unless your Extra arguments already give it or the
engine's `--help` does not list it; in the second case the server starts
without the figures, and after a start from Home the server log says so. The
switch is off by default, and MLX has no such figures.

Reading them needs the engine API key, as `Authorization: Bearer <key>`, like
a request to the model; without it the server answers 401. **Copy API key** in
Home's server panel, while a server runs, puts the key on the clipboard.

A launch policy extension can propose `--metrics` for a launch under the same
rules as any other option, and the launch arguments then name the extension. It
cannot change the setting.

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

# Settings, paths and Hugging Face access

Settings has separate actions for **Save defaults**, **Save paths**, and **Save token**. Saving server defaults does not apply edits in the Paths form. Path changes apply to subsequent discovery, downloads and server starts.

## Choose locations

| Field | What to enter | Default or blank behavior |
| --- | --- | --- |
| Models folder | An existing, readable folder. Downloads also need write access. Windows UNC folders are supported when accessible to the account running ion. | Your home directory's `models` folder. |
| Python venv folder — macOS | An existing Python environment containing `bin/python`; install MLX in that environment before using it. | Leave blank to use `~/.ion-llm/mlx-venv`, or `~/traveller-referee-env` while only that environment has `bin/python`. |
| llama-server binary — Linux and Windows | The full path to the platform's existing `llama-server` executable. | Leave blank to use ion's automatic discovery. The resolved binary appears below the field. |
| Presets file | The full filename for the preset JSON store. | `presets.json` in ion's original config folder. |
| Settings file | The full filename for server defaults. | `settings.json` in ion's original config folder. |

Enter complete absolute paths, including the filename for Settings and Presets. The path fields do not expand `~` or environment variables. Create custom parent folders before saving; ion does not create them for a path change. Settings and Presets must be distinct files, including when aliases or hard links refer to the same file.

The original config folder depends on the platform:

| Platform | Original config folder |
| --- | --- |
| Windows | `%APPDATA%\com.ion-llm.app` |
| macOS | `~/Library/Application Support/com.ion-llm.app` |
| Linux | `$XDG_CONFIG_HOME/com.ion-llm.app`, or `~/.config/com.ion-llm.app` when unset |

These are reference abbreviations; the Settings page shows the resolved paths. ion creates its original config folder on first use. A small `paths.json` locator remains there so ion can find relocated settings and presets. It is not one of the editable destinations.

Two empty lock files, `settings.lock` and `presets.lock`, also stay in that folder, beside `paths.json`, when the stores are relocated. ion holds one while it changes settings or presets, so two ion processes using the same data folder take turns instead of losing a change. A change that waits more than 10 seconds for another process stops with a message to try again. A third, `models.lock`, appears there once ion replaces a downloaded model with a newer version, and is held while the files switch or an interrupted switch is recovered. ion never deletes the lock files. Settings and presets need a local folder that supports file locks and that you can write to. The locks serialize writers of one data folder only.

## Save paths and copy settings or presets

1. Stop ion's managed server and wait for downloads to finish.
2. Edit the Paths fields and choose **Save paths**.
3. If the Settings or Presets filename changes, review the proposed destinations and choose **Confirm copy and save paths**. Use **Cancel confirmation** to keep editing.

ion validates the current JSON files, copies them to the changed destinations and then switches to those locations. It preserves the original files and their contents. A changed destination must not already exist; ion will not overwrite an unrelated file, a previous backup, or a retained original. An unchanged destination is not rewritten by Save paths. On first use, absent original settings or presets receive defaults.

Copies preserve the existing JSON content, including fields this version does not recognize. Later **Save defaults** operations update known settings fields while preserving unknown keys. Ordinary settings saves neither change nor rewrite the engine path; use **Save paths** for that field. See [Saving beside another window](#saving-beside-another-window) for what a save writes when something else changed the file since Settings were read. Preset saves keep fields this version does not recognize, on each preset and in the file but not inside `advanced` or `last_used`, together with launch policy extension values in `extensions`.

Once `paths.json` exists, its engine path is the one ion uses, also when it sets none. An engine path in `settings.json` that differs is not used, and ion changes neither file on its own. Settings then shows a notice under the llama-server binary field that names both paths, and Doctor shows a **Stored engine path** warning that points to the notice's two actions in Settings → Paths. Both are available under the same server, download and valid-path conditions as **Save paths**, and neither while a forget is in progress:

- **Use this path** fills the field with the stored path and saves the whole Paths form, so other unsaved Paths edits are saved with it.
- **Forget stored path** asks for confirmation in the notice, naming the path. Confirming removes only the `llama_server_path` entry from `settings.json` and keeps every other entry, in its place and as written. It does not change `paths.json` or the presets. ion first checks again, in the same read of `settings.json`, that the stored path is still the one the notice named and that `paths.json` still sets another path or none; otherwise it changes nothing, the notice shows why and updates to the engine path `settings.json` now holds, if any.

Save paths does not rewrite `settings.json`, so the notice returns if you later save another engine path. Neither Save paths nor a Settings save removes or changes the stored path; only Forget stored path removes it.

Changing the Models folder does not move model files, update model paths inside presets, or move a Python environment. If you move models yourself, update the affected presets and select the intended model before starting the server. Existing settings and preset originals remain as snapshots; subsequent changes go to the selected copies.

If autostart is installed, remove and reinstall it after changing paths. Its saved launch configuration is not rewritten by Save paths. Autostart availability still depends on the platform.

## Saving beside another window

ion has no single-instance lock, so two ion windows, a decision action in Home, the ion-default and auto-start actions, and hand edits can all change `settings.json` while the Settings page is open. A save writes only what the page changed, so it never undoes a change made elsewhere.

- **What a save writes.** Each Settings copy the desktop reads carries the revision of the file text it was read from; the revision is never stored. A save sends that revision back. When the file is unchanged since then, the save writes the page's values, as before. When the file changed, the save writes only the fields the page changed from its copy (host, port, context size, GPU layers, threads, extra arguments, recommended flags, allowed web pages, usage figures), plus each extension the page changed, and leaves every other field as the file now holds it. The engine path, the auto-start recovery choice and the ion-default record are never taken from the page; they keep what their own actions wrote.
- **After a save.** The page takes the values the file then holds for every field you did not edit, including fields another window changed, so a later save does not write back an older value. Edits made while the save was in progress are kept.
- **Same field, different values.** When a field you changed was also changed elsewhere to another value, nothing is written, not even your other changes. Server defaults shows a notice with one line per such field: its value now (theirs) and yours, with **Keep theirs** and **Use mine**. Save defaults, and the choices, wait until every field is valid and no other Settings action is under way. Once each line has a choice, ion saves again from the newest copy the page has read, with the values you chose and your other changes. A decision action in Home that meets the same case shows the same choice on its notice line; **Use mine** applies the action again, and **Keep theirs** applies it without that field's Settings change. Editing the panel's configuration, or choosing another row, before choosing drops the choice, and nothing of the action is applied. When the conflict comes after another row was chosen, nothing is asked and nothing is written: the panel names the action's row and says so there, and the action can be chosen again on it. When the change itself ends after another row was chosen, Settings hold it but neither row's configuration changes, and the panel says that too. Both also hold when the action's row is chosen again before the answer, but without the unsaved edit the action was made from. Changing a field to the value it already has elsewhere is no conflict.
- **Limits.** Each ion process remembers the last 8 Settings texts it read or wrote, for all of its windows. A save from a copy older than that, or one that does not say which copy it came from (an older desktop build, or another program calling ion's commands), cannot tell which fields were changed where: every value it sends that differs from the file conflicts and nothing is written, also when the same save is sent again. On the Settings page the notice then says that ion cannot tell which copy is newer and asks only about the fields you edited; the others take the file's value. A save that itself finds the file corrupt recovers it and then writes the page's values. When another window or reader recovered the file first, the recovered defaults count as a change made elsewhere: the save writes only your edits, the page takes the defaults for every field you did not edit, and a field you edited that the recovery reset asks which value to keep. Saves are put in order across ion processes by the settings lock; the comparison happens under it.

## Last started configuration

The presets file also holds `last_used`: the configuration the desktop app last started, with the saved setup it came from, if any, and, for each model, the options last started with it. Home's server panel opens on the last started configuration, and each model row checks its model with those options. Only the desktop app writes the record, after a start that succeeded; the sign-in launcher (`--serve-preset`) only reads presets. The record omits the engine API key in every spelling llama.cpp reads: `--api-key` or `--api_key` in Extra arguments, with its value as the next word, with `=X`, or with the value glued on (`--api-keyX`), is dropped from the configuration and from each model's options, and every other argument is kept. `--api-key-file` and `--api_key_file` are kept, since they name a file, not a key. ion's own key file is unaffected, and saved setups keep their arguments as saved. When the last started configuration names a saved setup whose Extra arguments hold a key, Home's Last used card puts that key back: its removal is not listed as an unsaved change, and Save to keeps the key unless Extra arguments are edited. Deleting a setup leaves the record in place; a setup id that names no saved setup any more is ignored.

## ion defaults

Some launch defaults in Settings may still hold the value ion ships rather than one you chose: the context size on every platform, and also the GPU layers on Linux and macOS. `settings.json` records them in `ion_defaults`, a field name mapped to the shipped value it holds. A field counts as an ion default while its key is absent from the file, since it then takes the shipped value, or while its stored value equals the recorded value. Changing the value by hand makes it your value without any record change. Entries for fields that this build or platform does not use are kept, so a settings file shared with another platform or build keeps them.

- **First load.** The first time the desktop app loads a settings file that has no record, it marks each of those fields that is absent or equals this platform's current shipped value. It adds only `ion_defaults` and `defaults_notice`, which tells the app that this happened and has not yet been shown. Other keys keep their order and their values keep their text; only the spacing between keys may change. No stored value changes, an absent key stays absent, and later loads write nothing. An unconfigured missing or blank file reads as all ion defaults without creating a record. An unavailable custom file produces an error.
- **Readers.** Only the desktop app writes the record: when it loads or saves Settings, and through the commands below. Every other reader, including the sign-in launcher, Doctor and engine resolution, only reads `settings.json`. The rule needs nothing but the file, so a file without a record gets the same answer as after the one-time record.
- **Saves.** **Save defaults** drops the record of each field it changes; a field changed elsewhere since Settings were read keeps the record that change left. When a decision action changes a Settings value, the record of each field it sets is dropped, even when the value stays the same.
- **Keep and restore.** The desktop backend provides two commands. Keeping a value removes its record and leaves the value unchanged; if the key was absent, its current value is written out. Using the ion default restores the shipped value and its record. When a registered launch policy extension may replace ion defaults (one built for surface version 3 or later), the Settings page marks each such field **ion default** with a **Keep** button, offers **Use ion default**, confirmed inline, on a field that holds your value, and shows the notice once, until it is dismissed. The fields in Home's server panel then say that an extension may choose a value in place of an ion default, and show each value it chose under its field with the reason; while a server Home can switch from runs, they are the values a switch would start with, and the preview beside ion's own running server compares argument words, so keeping a value shows no change there, since the command stays the same. With no such extension, the app shows none of these: launches are unchanged, so the record stays silent.
- **At launch.** A launch that takes such a value from Settings records it with the source **ion default** instead of **Settings**; the command is the same. ion treats it as a Settings value in every check, action and launch fingerprint, so recording, keeping or restoring an ion default leaves a recorded policy stop in force. Launch policy extensions built for a surface version before 3 are given it as Settings. Only a launch policy extension built for surface version 3 or later may replace an ion default, and only for that launch: the stored value does not change, and the launch record names the value it replaced.

## Preset override sources

Home shows whether a configured override matches the selected saved preset or belongs to this launch. Each check and Start reads the saved preset again, requires the same model, and compares the explicit fields. Editing a value hides its previous source until the new configuration is checked. An unavailable or deleted preset is shown as **unverified preset**. Unset fields continue to inherit their usual defaults.

These labels describe the form's configured overrides. Extra arguments can supersede them; the launch record retains the ordered argument groups and their original sources. Machine-dependent tuning fields are marked, and server settings require a restart. A saved preset keeps its explicit values and unknown extension data. This is current membership in a saved preset, not a history of where a copied value first originated.

The optional `ServerConfig.preset_id` selects the stored preset for this comparison. The optional `LaunchRecord.preset` contains its id, name and matching field names, never copied field values. This display annotation grants no authority: provider views, replacement records and advisor previews omit it and the selector; policy-stop fingerprints ignore it. Restoring a previous launch preserves its selected preset, while remembered options on a plain model row do not inherit a preset selector.

## Runtime placement

The runtime placement controls use the selected binary's advertised split modes. Tensor splitting requires Flash Attention **On** or **Auto**. Explicit incompatible overrides are rejected when checking or saving typed options. Start checks the final argument combination, including advisor proposals and later overrides. Selecting a mode does not establish that its resource needs can be measured or that the model fits.

Expand **Device placement** to discover the selected engine's own device names. Add, remove or reorder them to set an explicit list; these indices are not operating-system GPU numbers. **Use CPU only** selects `none`; Reset restores inheritance. Device, tensor-weight and Main GPU controls are currently qualified for build b12110. Other builds retain visible unavailable controls and saved values. A failed version diagnostic is retried after the existing cache timeout.

The explicit list permits up to 16 distinct devices. Tensor split takes fewer than 16 nonnegative weights in that order, with finite engine-representable values and sum; omitted trailing weights are zero and an all-zero vector retains automatic distribution. Main GPU selects an index in split mode **none**. A negative value selects CPU-only placement in that mode, even without an explicit list. Other Main GPU modes are not qualified. Ordinary positive indices and tensor weights require a verifiable explicit device order.

Check and Start verify device-dependent settings against a fresh inventory from the resolved executable and its captured environment. Known contradictory values also fail portable Save validation; saving does not verify hardware availability. If an inherited INI file leaves relevant placement settings unknown, live checks ask for explicit dependent settings rather than guessing. Discovery is a bounded diagnostic outside the engine lifetime job; its memory counters are neither displayed nor used as fit evidence.

**CPU MoE weights** can enable CPU expert placement or inherit existing settings. Reset does not force GPU placement, and there is no corresponding disable switch. Tensor buffer mappings use the first matching rule, so an explicit CPU MoE override refuses conflicting Extra arguments. At launch, inherited tensor mappings or an existing engine INI file whose earlier mappings cannot be verified produce an explicit refusal instead of claiming that CPU placement will take precedence. Saving a portable preset does not establish compatibility with a particular machine's inherited settings.

## Observed request values

On a running managed llama.cpp server, expand **Observed request values** to read its `/slots` snapshot. **Refresh** reads it again. Active slots describe the current request; idle slots describe the previous request, and unused slots have none. These reported parameters may inherit server defaults and do not establish which values a client explicitly supplied. Maximum output tokens of `-1` refers to the server default; seed `4294967295` is the random-seed marker, not the randomly chosen seed. For a server started with [Repeated text](configuration.md#repeated-text) on, the line with **Refresh** says whether the engine uses it, as the snapshot reports it.

The snapshot is separate from editable launch defaults and is cleared when refreshed or when the server changes. ion verifies the owned connection before reading its key and checks the server generation again after receiving the response. Only allowlisted numeric settings and slot state leave the backend; prompt and generated text are excluded. Disabled slots, custom authentication, unverifiable ownership or malformed responses show unavailable. Attached servers and MLX have no observation panel.

## Offline folders and recovery

An unavailable configured folder produces an error rather than falling back to another models folder or Python environment. An offline Models folder remains visible in Settings, so you can reconnect it or choose an accessible replacement.

When ion can read an entire settings or presets file but cannot decode it, opening **Settings** or **Home** can recover that store. ion renames the original beside the active file with a UTC timestamp, for example `settings.json.corrupt-20261203T123456Z`. It then writes a replacement at the original path with ion defaults or an empty preset list. Later saves leave the archived file in place.

Automatic recovery leaves a deliberately read-only store in place. Close ion and repair the file or restore a known-good copy manually. On Linux and macOS, Settings and Presets files are owner-only (mode 600): a new file, a path change's copies, the automatic replacement and every ordinary save get owner read and write permission only, so a save tightens a store that others could read. A save never adds permissions the file lacked and never copies execute bits. ion's log files (`ion-llm.*.jsonl` and the launcher's `autostart.log` and `autostart.1.log`) are owner-only too. Logs an older version left readable are tightened when ion next opens its logs: every day's `ion-llm.*.jsonl` when the app or launcher starts logging, and both autostart logs when the launcher opens its log.

Doctor lists matching retained copies beside the active Settings and Presets paths, including after a save or restart. Doctor and the sign-in launcher read these stores without performing recovery.

If recovery stops after renaming the original, keep the archived copy. Close ion and restore a known-good backup or a repaired copy at the original path. If a new file already exists there, back it up before replacing it. Reopen ion and rerun Doctor. Keep the archive in a different directory once you have finished reviewing it if you want to clear its Doctor row.

Path migration requires readable, valid stores and performs no recovery. If a configured store is missing or inaccessible, reconnect its drive, fix access, or restore the file before retrying. ion keeps using the configured location and requires the file there even when a retained archive exists. If the fixed `paths.json` locator is corrupt, close ion and restore it from a known-good backup before reopening the app.

### Busy model and path changes

Start, a model's delete (and the review that comes before it), **Save paths** and the switch to a downloaded model's new version take turns: each waits for the one before it to finish with the paths and the stored files. If that earlier work does not finish in time, the action stops with a message that ion is still finishing an earlier model or path change and that nothing was changed. The delete and **Save paths** wait 5 seconds in all for that earlier work, and Start waits 5 seconds for its turn; the switch waits 30 seconds, and its downloaded files stay so that starting the download again resumes it. An open delete or copy confirmation stays open, so the same click can be tried again. The usual earlier work is a Start that is still preparing or checking its launch, a path change that copies the stores, or a read of a settings or presets file on a network share that stopped answering. A Start whose own preparation stalls reports that engine preparation timed out after 20 seconds; it begins no further change once it has reported that, but it keeps the paths until its stalled step returns.

These bounds cover the wait only. ion cannot interrupt a read or write that has already begun, so while a share holds one, every such action keeps reporting busy until the share answers again or ion is restarted; restart ion if the message persists after the share is back. Once an action has its turn, its own file work (the copies of **Save paths**, the files a delete removes) has no time limit. Other reads and saves of Settings and presets, Doctor, the environment details and the start of a download still wait without a bound behind the same earlier work.

If the page says **Paths saved, but refreshing failed**, the path save has already succeeded. Fix the reported access problem and use **Retry refresh** to reload the environment, models and presets. A failed refresh is not an instruction to repeat the copy. If the save itself fails, review the error before retrying; the original files are retained.

## Hugging Face tokens

Public models can download without a token. For gated or private models, use **Settings → Hugging Face**, paste an access token and choose **Save token**. The account and token still need access to the requested repository, including any required model-access approval. **Token configured** means ion found a token in an accepted format; it is not an online validation of the token or its permissions. A download can still report expired credentials or denied access.

Settings, Doctor and downloads use the same credential lookup. The active source is shown in Settings, in this order:

1. `HF_TOKEN` from ion's process environment.
2. The legacy `HUGGING_FACE_HUB_TOKEN` environment variable.
3. The shared token file shown in Settings.

**Save token** writes the shared file. **Clear token**, followed by **Confirm clear**, removes that file; it can also affect other applications using the same file. Neither operation changes an inherited environment token. If an environment override is active, update or remove it in the environment used to launch ion, then restart ion to change the active credential. Changing a variable in another terminal does not change an already-running app.

The shared token file is selected in this order:

| Environment setting | Token file |
| --- | --- |
| `HF_TOKEN_PATH` | That file |
| `HF_HOME` | `token` inside that folder |
| `XDG_CACHE_HOME` | `huggingface/token` inside that folder |
| None of these | `~/.cache/huggingface/token` |

Use an absolute path when configuring a custom token location. The token is stored locally in a separate file, not in ion's `settings.json`; changing Settings or Presets paths does not move or clear it. The saved value is not returned to the Settings page. The file contains the token as text: on Unix, new files use owner read/write permissions; on Windows, access follows the destination folder's inherited permissions. Choose a private folder.

If token status cannot be loaded, you can still try **Save token** to replace the saved value or **Clear token** to remove it. If file permissions prevent either action, repair access to the reported location and use **Retry token status**. A malformed environment token must be corrected in the launch environment before restarting ion; replacing the saved file cannot override it. Removing a saved file does not revoke the token at Hugging Face or clear an environment override.

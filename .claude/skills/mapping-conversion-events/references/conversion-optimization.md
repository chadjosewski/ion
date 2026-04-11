# Conversion Optimization

## When to use
When identifying where users stall or drop off between funnel stages — first launch through active inference — and prioritizing changes that unblock the most users.

## Patterns

**Reduce setup friction with flag-file checks**
Setup scripts write `.mlx-installed` or `.llama-built` on success. If these files are missing after option 1, the user never converted. Add a doctor check that surfaces this immediately rather than waiting for run-model to fail.

**Soft failures hide conversion gaps**
`|| true` guards in `run-model.sh` and `run-model.zsh` swallow errors silently. Users may believe they converted (server appeared to start) when the process actually failed. Replace silent guards with `log_warn` at minimum so the log captures the drop-off.

**Inventory as conversion gate**
`model-inventory.csv` is the conversion signal for the download stage. If the file is empty or missing after option 2, the user did not convert. Log a prominent warning when `run-model.*` loads an empty inventory — don't silently fall through to a confusing prompt.

## Pitfalls
- Optimizing menu wording before fixing hard failures wastes effort — silent errors produce more drop-off than confusing labels.
- Flag files can exist without a working install (e.g., partial setup). Pair flag-file checks with a quick binary/import smoke test.
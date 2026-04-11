# Activation & Onboarding Metrics

## When to use
When defining what "activated" means for a new Llama Manager user and identifying where users drop off before reaching first inference.

## Patterns

**Track setup completion as the first activation gate**
Log a structured event at the end of `do_setup` in `common.sh` / `common.zsh`:
```bash
log_info "[EVENT] setup_complete platform=linux engine=llama_cpp"
```
Absence of this event in a session log means the user never crossed the first activation threshold.

**Track first model download as activation stage 2**
In `download-model.*`, after the file is confirmed written to `MODEL_DIR`:
```bash
log_info "[EVENT] model_downloaded name=$(basename "$model_path") size_gb=$size_gb"
```

**Track first server start as full activation**
After the inference process spawns and `/v1/models` responds successfully in `run-model.*`:
```bash
log_info "[EVENT] server_started model=$(basename "$MODEL_PATH") port=$SERVER_PORT"
```

## Pitfalls
Do not mark activation on process spawn alone — the server can fail silently after launch. Confirm activation only after the health-check HTTP call returns 200. Log `[EVENT] server_ready` separately from `[EVENT] server_started`.
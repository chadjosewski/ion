---
name: batch
description: Manages Windows batch scripts for platform automation in Llama Manager (Windows-Nvidia/)
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Batch Skill

Assists with reading, editing, and creating Windows batch scripts in `Windows-Nvidia/` for Llama Manager's NVIDIA CUDA platform. Applies project conventions for `.bat` files, respects the `call common.bat :label` constraint (the label never runs), and keeps logic consistent with the equivalent Linux/macOS scripts.

## Quick Start

To work on a batch script, read the target file first, then apply changes using Edit or Write. Always verify syntax by checking against existing scripts in `Windows-Nvidia/`.

```
Read Windows-Nvidia/llama-manager.bat
Read Windows-Nvidia/common.bat
```

## Key Concepts

**`call common.bat :label` limitation** — `call file.bat :label` does NOT jump to the label: it runs `file.bat` from line 1 with `:label` as `%1`, and `common.bat` opens with `goto :eof`, so the call returns without running anything. (Variables a called batch file does set persist in the caller, and `call :label` inside one file works — `common.bat`'s own label-to-label calls rely on it.) Windows scripts must inline logic rather than delegating to `common.bat`; the `call common.bat :...` lines the current scripts use are no-ops.

**Variable naming** — Use `%VAR_NAME%` with SCREAMING_SNAKE_CASE. Use `setlocal enabledelayedexpansion` and `!VAR!` syntax when variables change inside loops or blocks.

**Labels** — Named `:label_name_here` in lowercase with underscores. Menu dispatch uses `goto :label`.

**Comments** — Use `REM` or `::` at the start of a line. Never inline after a command.

**Preset format** — Stored in `Windows-Nvidia/presets/*.env`, one `KEY=VALUE` per line (no `set` prefix: `for /f` would make `set KEY` the name). Batch cannot source them; scripts read them with `for /f` loops.

**Script inventory:**
| File | Purpose |
|------|---------|
| `llama-manager.bat` | Main TUI menu (options 1–12) |
| `common.bat` | Shared labels, incl. `:doctor`, `:preset_manager`, `:inventory_manager` (no `doctor.bat`, `presets.bat` or `inventory.bat` exists) |
| `setup.bat` | VS Build Tools detection, llama.cpp compilation |
| `download-model.bat` | Model download via the huggingface_hub CLI (`python -m huggingface_hub.cli download`) |
| `run-model.bat` | Model selection and server launch |
| `start-referee.bat` | Non-interactive server launcher |

## Common Patterns

**Menu dispatch:**
```batch
set /p CHOICE="Select option: "
if "%CHOICE%"=="1" goto :do_setup
if "%CHOICE%"=="2" goto :do_download
goto :menu
```

**Reading a preset file:**
```batch
for /f "usebackq tokens=1,* delims==" %%A in ("presets\my-preset.env") do (
    set "%%A=%%B"
)
```

**Logging to file** (as `common.bat`'s `:timestamp`, `:start_log` and `:log` do it; the timestamp comes from PowerShell, not locale-dependent `%DATE%` slicing):
```batch
for /f "usebackq delims=" %%T in (`powershell -NoProfile -ExecutionPolicy Bypass -Command "(Get-Date).ToString('yyyyMMdd_HHmmss')"`) do set "NOW_TS=%%T"
set "LOG_FILE=%LOG_DIR%\setup_%NOW_TS%.log"
>> "%LOG_FILE%" echo [%DATE% %TIME%] Starting setup
```

**Checking for a dependency:**
```batch
where cmake >nul 2>&1
if errorlevel 1 (
    echo [ERROR] cmake not found
    goto :error
)
```

**Parsing CLI flags (start-referee.bat style):**
```batch
:parse_args
if "%~1"=="" goto args_done
if /I "%~1"=="-m" ( set "ARG_MODEL=%~2" & shift & shift & goto parse_args )
if /I "%~1"=="-c" ( set "ARG_CTX=%~2" & shift & shift & goto parse_args )
if /I "%~1"=="--no-browser" ( set "ARG_NO_BROWSER=1" & shift & goto parse_args )
echo Unknown option: %~1
goto show_help
```
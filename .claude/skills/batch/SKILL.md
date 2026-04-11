---
name: batch
description: Manages Windows batch scripts for platform automation in Llama Manager (Windows-Nvidia/)
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Batch Skill

Assists with reading, editing, and creating Windows batch scripts in `Windows-Nvidia/` for Llama Manager's NVIDIA CUDA platform. Applies project conventions for `.bat` files, respects the env-var propagation constraint of batch scripting, and keeps logic consistent with the equivalent Linux/macOS scripts.

## Quick Start

To work on a batch script, read the target file first, then apply changes using Edit or Write. Always verify syntax by checking against existing scripts in `Windows-Nvidia/`.

```
Read Windows-Nvidia/llama-manager.bat
Read Windows-Nvidia/common.bat
```

## Key Concepts

**Env var propagation limitation** — `call file.bat :label` does NOT propagate variable changes back to the caller. Windows scripts must inline logic rather than delegating to `common.bat` for anything that sets variables. `common.bat` is only used for internal label-to-label calls.

**Variable naming** — Use `%VAR_NAME%` with SCREAMING_SNAKE_CASE. Use `setlocal enabledelayedexpansion` and `!VAR!` syntax when variables change inside loops or blocks.

**Labels** — Named `:label_name_here` in lowercase with underscores. Menu dispatch uses `goto :label`.

**Comments** — Use `REM` or `::` at the start of a line. Never inline after a command.

**Preset format** — Stored in `Windows-Nvidia/presets/*.env`, one `set KEY=VALUE` per line. Cannot be sourced like shell env files; scripts read them with `for /f` loops.

**Script inventory:**
| File | Purpose |
|------|---------|
| `llama-manager.bat` | Main TUI menu (options 1–12) |
| `common.bat` | Shared utilities (limited scope) |
| `setup.bat` | VS Build Tools detection, llama.cpp compilation |
| `download-model.bat` | Model download via Python API |
| `run-model.bat` | Model selection and server launch |
| `start-referee.bat` | Non-interactive server launcher |
| `doctor.bat` | Dependency verification |
| `presets.bat` | Preset save/load management |
| `inventory.bat` | Model discovery |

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

**Logging to file:**
```batch
set LOG_FILE=logs\setup_%DATE:~-4%%DATE:~4,2%%DATE:~7,2%_%TIME:~0,2%%TIME:~3,2%%TIME:~6,2%.log
echo [INFO] Starting setup >> "%LOG_FILE%"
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
if "%~1"=="" goto :done_args
if "%~1"=="-m" (set "MODEL_PATH=%~2" & shift & shift & goto :parse_args)
if "%~1"=="-c" (set "CONTEXT_SIZE=%~2" & shift & shift & goto :parse_args)
if "%~1"=="--nano" (set "USE_NANO=1" & shift & goto :parse_args)
shift & goto :parse_args
```
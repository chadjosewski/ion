@echo off
setlocal EnableExtensions EnableDelayedExpansion
REM ============================================================================
REM start-referee.bat — Non-interactive launch script for llama-server
REM
REM Target:    Windows / NVIDIA CUDA
REM Purpose:   One-command server start with CLI args; no menus, no prompts.
REM            Designed for daily use, shortcuts, and scheduled tasks.
REM
REM Usage:     start-referee.bat [OPTIONS]
REM   -m PATH        Path to GGUF model file (default: auto-detect)
REM   -c SIZE        Context window size (default: from runtime profile)
REM   -ngl LAYERS    GPU layers to offload (default: from runtime profile)
REM   -t NUM         CPU threads (default: %NUMBER_OF_PROCESSORS%)
REM   --host HOST    Bind address (default: 127.0.0.1)
REM   --port PORT    Server port (default: 8080)
REM   --no-browser   Don't open browser on launch
REM   -h, --help     Show this help
REM ============================================================================

cd /d "%~dp0"

set "LLAMA_SRC=C:\llama.cpp"
set "BUILD_DIR=%LLAMA_SRC%\build"
set "MODEL_DIR=models"
set "LAST_SELECTION_FILE=last-selection.env"
set "DEFAULT_PRESET_FILE=default-preset.env"
set "PRESET_DIR=presets"

set "ARG_MODEL="
set "ARG_CTX="
set "ARG_NGL="
set "ARG_THREADS=%NUMBER_OF_PROCESSORS%"
set "ARG_HOST=127.0.0.1"
set "ARG_PORT=8080"
set "ARG_NO_BROWSER=0"

REM ────────────────────────────────────────────────────────────────────
REM Parse arguments
REM ────────────────────────────────────────────────────────────────────
:parse_args
if "%~1"=="" goto args_done
if /I "%~1"=="-m"           ( set "ARG_MODEL=%~2"   & shift & shift & goto parse_args )
if /I "%~1"=="-c"           ( set "ARG_CTX=%~2"     & shift & shift & goto parse_args )
if /I "%~1"=="-ngl"         ( set "ARG_NGL=%~2"     & shift & shift & goto parse_args )
if /I "%~1"=="-t"           ( set "ARG_THREADS=%~2"  & shift & shift & goto parse_args )
if /I "%~1"=="--host"       ( set "ARG_HOST=%~2"    & shift & shift & goto parse_args )
if /I "%~1"=="--port"       ( set "ARG_PORT=%~2"    & shift & shift & goto parse_args )
if /I "%~1"=="--no-browser" ( set "ARG_NO_BROWSER=1" & shift & goto parse_args )
if /I "%~1"=="-h"           goto show_help
if /I "%~1"=="--help"       goto show_help
echo Unknown option: %~1
goto show_help

:show_help
echo.
echo Usage: %~nx0 [OPTIONS]
echo.
echo Options:
echo   -m PATH        Path to GGUF model file (default: auto-detect)
echo   -c SIZE        Context window size (default: from runtime profile)
echo   -ngl LAYERS    GPU layers to offload (default: from runtime profile)
echo   -t NUM         CPU threads (default: %NUMBER_OF_PROCESSORS%)
echo   --host HOST    Bind address (default: 127.0.0.1)
echo   --port PORT    Server port (default: 8080)
echo   --no-browser   Don't open browser on launch
echo   -h, --help     Show this help
exit /b 0

:args_done

set "SERVER_HOST=%ARG_HOST%"
set "SERVER_PORT=%ARG_PORT%"

REM ────────────────────────────────────────────────────────────────────
REM Detect hardware
REM ────────────────────────────────────────────────────────────────────
call common.bat :detect_gpu
call common.bat :detect_system_ram

REM ────────────────────────────────────────────────────────────────────
REM Find server binary
REM ────────────────────────────────────────────────────────────────────
call common.bat :find_binaries
if not defined SERVER_EXE (
    echo ERROR: llama-server.exe not found. Run setup.bat first.
    exit /b 1
)

REM ────────────────────────────────────────────────────────────────────
REM Auto-detect model if not specified via -m
REM ────────────────────────────────────────────────────────────────────
set "MODEL_FILE=%ARG_MODEL%"

if defined MODEL_FILE if exist "%MODEL_FILE%" goto model_ready

REM Try last selection
set "MODEL_FILE="
if exist "%LAST_SELECTION_FILE%" (
    for /f "usebackq tokens=1,* delims==" %%A in ("%LAST_SELECTION_FILE%") do (
        if /I "%%A"=="LAST_MODEL_FILE" set "MODEL_FILE=%%B"
        if /I "%%A"=="LAST_TRY1_NGL" if not defined ARG_NGL set "ARG_NGL=%%B"
        if /I "%%A"=="LAST_TRY1_CTX" if not defined ARG_CTX set "ARG_CTX=%%B"
    )
)
if defined MODEL_FILE if exist "%MODEL_FILE%" goto model_ready

REM Try default preset
set "MODEL_FILE="
if exist "%DEFAULT_PRESET_FILE%" (
    set "DEFAULT_PRESET="
    for /f "usebackq tokens=1,* delims==" %%A in ("%DEFAULT_PRESET_FILE%") do if /I "%%A"=="DEFAULT_PRESET" set "DEFAULT_PRESET=%%B"
    if defined DEFAULT_PRESET if exist "%PRESET_DIR%\!DEFAULT_PRESET!.env" (
        for /f "usebackq tokens=1,* delims==" %%A in ("%PRESET_DIR%\!DEFAULT_PRESET!.env") do (
            if /I "%%A"=="MODEL_FILE" set "MODEL_FILE=%%B"
        )
    )
)
if defined MODEL_FILE if exist "%MODEL_FILE%" goto model_ready

REM Fallback: largest GGUF under MODEL_DIR
set "MODEL_FILE="
set "BEST_SIZE=0"
for /f "delims=" %%F in ('dir /b /s "%MODEL_DIR%\*.gguf" 2^>nul') do (
    for %%S in ("%%F") do (
        if %%~zS GTR !BEST_SIZE! (
            set "BEST_SIZE=%%~zS"
            set "MODEL_FILE=%%F"
        )
    )
)
if defined MODEL_FILE if exist "%MODEL_FILE%" goto model_ready

echo ERROR: No model found. Specify with -m or run download-model.bat first.
exit /b 1

:model_ready

REM ────────────────────────────────────────────────────────────────────
REM Detect model size and apply runtime profile
REM ────────────────────────────────────────────────────────────────────
call common.bat :detect_model_size || exit /b 1
call common.bat :apply_runtime_profile

REM Apply CLI overrides (after profile sets defaults)
if defined ARG_NGL set "TRY1_NGL=%ARG_NGL%"
if defined ARG_CTX set "TRY1_CTX=%ARG_CTX%"

REM ────────────────────────────────────────────────────────────────────
REM Memory check
REM ────────────────────────────────────────────────────────────────────
set /a "WARN_THRESHOLD_MB=65536"
if %SYS_RAM_MB% LSS %WARN_THRESHOLD_MB% (
    echo WARNING: System RAM is %SYS_RAM_MB% MB ^(below 64 GB^). Large models may fail.
)

REM ────────────────────────────────────────────────────────────────────
REM Extract display-friendly model name
REM ────────────────────────────────────────────────────────────────────
set "MODEL_DISPLAY=%MODEL_FILE%"
for %%F in ("%MODEL_FILE%") do set "MODEL_DISPLAY=%%~nxF"

REM ────────────────────────────────────────────────────────────────────
REM Print startup banner
REM ────────────────────────────────────────────────────────────────────
echo.
echo +--------------------------------------------------+
echo ^|  Llama Manager -- Local Server (Windows/NVIDIA)   ^|
echo ^|                                                   ^|
echo ^|  Model:    %MODEL_DISPLAY%
echo ^|  Size:     %MODEL_SIZE_GB% GB
echo ^|  GPU:      %GPU_NAME%
echo ^|  VRAM:     %GPU_VRAM_MB% MB
echo ^|  Context:  %TRY1_CTX% tokens
echo ^|  NGL:      %TRY1_NGL%
echo ^|  Threads:  %ARG_THREADS%
echo ^|  Endpoint: http://%SERVER_HOST%:%SERVER_PORT%
echo ^|                                                   ^|
echo ^|  Press Ctrl+C to stop.                            ^|
echo +--------------------------------------------------+
echo.

REM ────────────────────────────────────────────────────────────────────
REM No-mmap flag this build accepts: upstream removed --no-mmap on
REM 2026-09-09 (b10875), and --load-mode none replaces it from b10105 on.
REM Only option definitions count (they start the line), not descriptions.
REM ────────────────────────────────────────────────────────────────────
set "LOAD_ARGS="
set "HELP_FILE=%TEMP%\llama-server-help-%RANDOM%.txt"
"%SERVER_EXE%" --help > "%HELP_FILE%" 2>&1
findstr /R /C:"^-lm, *--load-mode " "%HELP_FILE%" >nul && set "LOAD_ARGS=--load-mode none"
if not defined LOAD_ARGS (
    findstr /R /C:"^--no-mmap " /C:"^--mmap, --no-mmap " "%HELP_FILE%" >nul && set "LOAD_ARGS=--no-mmap"
)
del "%HELP_FILE%" 2>nul

REM ────────────────────────────────────────────────────────────────────
REM Launch server
REM ────────────────────────────────────────────────────────────────────
if "%ARG_NO_BROWSER%"=="0" (
    start "" "http://%SERVER_HOST%:%SERVER_PORT%/"
)

"%SERVER_EXE%" -m "%MODEL_FILE%" ^
    --host %SERVER_HOST% ^
    --port %SERVER_PORT% ^
    -c %TRY1_CTX% ^
    -ngl %TRY1_NGL% ^
    -t %ARG_THREADS% ^
    %LOAD_ARGS% ^
    -fa on

echo.
echo Server stopped.
exit /b 0
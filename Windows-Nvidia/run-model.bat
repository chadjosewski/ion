@echo off
setlocal EnableExtensions EnableDelayedExpansion

cd /d "%~dp0"

set "LLAMA_SRC=C:\llama.cpp"
set "BUILD_DIR=%LLAMA_SRC%\build"
set "MODEL_DIR=models"
set "SERVER_HOST=127.0.0.1"
set "SERVER_PORT=8080"
set "OPEN_BROWSER=1"
set "ENABLE_LOGGING=1"
set "LOG_DIR=logs"
set "LAST_SELECTION_FILE=last-selection.env"

call common.bat :start_log run_model
call common.bat :banner "Run Model"

call common.bat :find_binaries || exit /b 1
call common.bat :detect_gpu
call common.bat :detect_system_ram
call common.bat :apply_runtime_profile
call common.bat :load_last_selection

echo.
echo Hardware detected:
echo   GPU        : %GPU_NAME%
echo   GPU VRAMMB : %GPU_VRAM_MB%
echo   System RAM : %SYS_RAM_MB%

echo.
echo Choose run mode:
echo   1^) Auto
echo   2^) Force server
echo   3^) Force CLI
if defined LAST_RUN_MODE echo   4^) Reuse last run mode ^(%LAST_RUN_MODE%^)
set /p MODE_CHOICE=Enter selection: 

if "%MODE_CHOICE%"=="1" set "REQUESTED_MODE=auto"
if "%MODE_CHOICE%"=="2" set "REQUESTED_MODE=server"
if "%MODE_CHOICE%"=="3" set "REQUESTED_MODE=cli"
if "%MODE_CHOICE%"=="4" if defined LAST_RUN_MODE set "REQUESTED_MODE=%LAST_RUN_MODE%"

if not defined REQUESTED_MODE (
    echo ERROR: Invalid mode selection.
    exit /b 1
)

if not exist "%MODEL_DIR%" (
    echo ERROR: Model directory not found: %MODEL_DIR%
    exit /b 1
)

set "USE_LAST_MODEL=0"
if defined LAST_MODEL_FILE if exist "%LAST_MODEL_FILE%" (
    echo.
    echo Last selected model:
    echo   %LAST_MODEL_FILE%
    echo   1^) Reuse last selected model
    echo   2^) Choose a different model
    set /p LAST_MODEL_CHOICE=Enter selection [1-2]: 
    if "%LAST_MODEL_CHOICE%"=="1" set "USE_LAST_MODEL=1"
)

if "%USE_LAST_MODEL%"=="1" (
    set "MODEL_FILE=%LAST_MODEL_FILE%"
    if defined LAST_TRY1_NGL set "TRY1_NGL=%LAST_TRY1_NGL%"
    if defined LAST_TRY1_CTX set "TRY1_CTX=%LAST_TRY1_CTX%"
    if defined LAST_SERVER_HOST set "SERVER_HOST=%LAST_SERVER_HOST%"
    if defined LAST_SERVER_PORT set "SERVER_PORT=%LAST_SERVER_PORT%"
) else (
    echo.
    echo Available GGUF files:
    set "COUNT=0"
    for /f "delims=" %%F in ('dir /b /s "%MODEL_DIR%\*.gguf" 2^>nul') do (
        set /a COUNT+=1
        set "MODEL[!COUNT!]=%%F"
        echo   !COUNT!^) %%F
    )

    if "%COUNT%"=="0" (
        echo ERROR: No GGUF files found.
        exit /b 1
    )

    set /p MODEL_CHOICE=Enter selection [1-%COUNT%]: 
    call set "MODEL_FILE=%%MODEL[%MODEL_CHOICE%]%%"
    if not defined MODEL_FILE (
        echo ERROR: Invalid model selection.
        exit /b 1
    )
)

call common.bat :detect_model_size || exit /b 1

set "RUN_MODE=server"
if /I "%REQUESTED_MODE%"=="server" set "RUN_MODE=server"
if /I "%REQUESTED_MODE%"=="cli" set "RUN_MODE=cli"

if /I "%REQUESTED_MODE%"=="auto" (
    set /a "MIN_RAM_FOR_SERVER_MB=2200"
    set /a "MIN_RAM_FOR_CLI_MB=1600"
    for /f "tokens=1 delims=." %%A in ("%MODEL_SIZE_GB%") do set "MODEL_SIZE_GB_INT=%%A"
    if not defined MODEL_SIZE_GB_INT set "MODEL_SIZE_GB_INT=1"
    set /a "MIN_RAM_FOR_SERVER_MB=MODEL_SIZE_GB_INT*2200"
    set /a "MIN_RAM_FOR_CLI_MB=MODEL_SIZE_GB_INT*1600"

    if %SYS_RAM_MB% LSS %MIN_RAM_FOR_CLI_MB% (
        set "RUN_MODE=cli"
    ) else if %SYS_RAM_MB% LSS %MIN_RAM_FOR_SERVER_MB% (
        set "RUN_MODE=cli"
    ) else if "%GPU_VRAM_MB%"=="0" (
        if %SYS_RAM_MB% LSS 65536 set "RUN_MODE=cli"
    )
)

echo.
echo Selected model : %MODEL_FILE%
echo Model size GB  : %MODEL_SIZE_GB%
echo Run mode       : %RUN_MODE%
echo NGL            : %TRY1_NGL%
echo Context        : %TRY1_CTX%

if /I "%RUN_MODE%"=="server" (
    call common.bat :launch_server_with_fallbacks || exit /b 1
) else (
    call common.bat :launch_cli || exit /b 1
)

call common.bat :write_runtime_env
call common.bat :write_runtime_json
call common.bat :write_run_config
call common.bat :save_last_selection

echo.
echo ==========================================
echo RUN COMPLETE
echo ==========================================
exit /b 0
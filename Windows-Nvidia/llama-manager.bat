@echo off
setlocal EnableExtensions EnableDelayedExpansion

cd /d "%~dp0"

set "ENABLE_LOGGING=1"
set "LOG_DIR=logs"
set "LAST_SELECTION_FILE=last-selection.env"
set "DEFAULT_PRESET_FILE=default-preset.env"
set "LLAMA_SRC=C:\llama.cpp"
set "BUILD_DIR=%LLAMA_SRC%\build"
set "MODEL_DIR=models"
set "PRESET_DIR=presets"

call common.bat :start_log llama_manager
call common.bat :banner "Windows Local Model Manager v1.0"

:main_menu
echo.
echo ==================================================
echo llama.cpp Manager
echo ==================================================
echo   1^) Build / Setup
echo   2^) Download Model
echo   3^) Run Model
echo   4^) Run Default Preset
echo   5^) Presets
echo   6^) Inventory
echo   7^) Doctor
echo   8^) Clean / Reset
echo   9^) Logs
echo  10^) Quick Launch
echo  11^) Launch Traveller AI
echo  12^) Exit
echo ==================================================
set /p MENU_CHOICE=Enter selection [1-12]:

if "%MENU_CHOICE%"=="1" goto do_setup
if "%MENU_CHOICE%"=="2" goto do_download
if "%MENU_CHOICE%"=="3" goto do_run
if "%MENU_CHOICE%"=="4" goto do_run_default
if "%MENU_CHOICE%"=="5" goto do_presets
if "%MENU_CHOICE%"=="6" goto do_inventory
if "%MENU_CHOICE%"=="7" goto do_doctor
if "%MENU_CHOICE%"=="8" goto do_reset_menu
if "%MENU_CHOICE%"=="9" goto do_logs
if "%MENU_CHOICE%"=="10" goto do_quick_launch
if "%MENU_CHOICE%"=="11" goto do_launch_traveller
if "%MENU_CHOICE%"=="12" goto done

echo Invalid selection.
goto main_menu

:do_setup
call setup.bat
echo.
pause
goto main_menu

:do_download
call download-model.bat
echo.
pause
goto main_menu

:do_run
call run-model.bat
echo.
pause
goto main_menu

:do_run_default
call common.bat :start_log run_default_preset
call common.bat :run_default_preset
echo.
pause
goto main_menu

:do_presets
call common.bat :start_log presets
call common.bat :preset_manager
echo.
pause
goto main_menu

:do_inventory
call common.bat :start_log inventory
call common.bat :inventory_manager
echo.
pause
goto main_menu

:do_doctor
call common.bat :start_log doctor
call common.bat :doctor
echo.
pause
goto main_menu

:do_logs
call common.bat :ensure_dir "%LOG_DIR%"
start "" "%CD%\%LOG_DIR%"
goto main_menu

:do_quick_launch
call start-referee.bat
echo.
pause
goto main_menu

:do_launch_traveller
set "TRAVELLER_DIR=%~dp0..\..\Traveller_AI"
if not exist "%TRAVELLER_DIR%\package.json" (
    echo ERROR: Traveller AI not found at %TRAVELLER_DIR%
    echo Make sure Llama-Manager and Traveller_AI are in the same parent directory.
    pause
    goto main_menu
)
where npm >nul 2>&1
if errorlevel 1 (
    echo ERROR: npm not found. Install Node.js from https://nodejs.org
    pause
    goto main_menu
)
echo Starting Traveller AI dev server in new window...
echo URL: http://localhost:5173
start "Traveller AI" cmd /c "cd /d "%TRAVELLER_DIR%" && npm run dev & pause"
start "" "http://localhost:5173"
goto main_menu

:do_reset_menu
echo.
echo ==================================================
echo Clean / Reset
echo ==================================================
echo   1^) Clean build artifacts only
echo   2^) Clean runtime state only
echo   3^) Full reset ^(build + runtime state^)
echo   4^) Delete logs only
echo   5^) Delete one GGUF model
echo   6^) Purge all GGUF models
echo   7^) Back
echo ==================================================
set /p RESET_CHOICE=Enter selection [1-7]: 

if "%RESET_CHOICE%"=="1" goto reset_build
if "%RESET_CHOICE%"=="2" goto reset_runtime
if "%RESET_CHOICE%"=="3" goto reset_full
if "%RESET_CHOICE%"=="4" goto reset_logs
if "%RESET_CHOICE%"=="5" goto reset_one_model
if "%RESET_CHOICE%"=="6" goto reset_all_models
if "%RESET_CHOICE%"=="7" goto main_menu

echo Invalid selection.
goto do_reset_menu

:reset_build
echo This will remove the build directory: %BUILD_DIR%
set /p CONFIRM_RESET=Type YES to continue: 
if /I not "%CONFIRM_RESET%"=="YES" goto main_menu
call common.bat :reset_build_only
echo.
pause
goto main_menu

:reset_runtime
echo This will remove runtime state files.
set /p CONFIRM_RESET=Type YES to continue: 
if /I not "%CONFIRM_RESET%"=="YES" goto main_menu
call common.bat :reset_runtime_only
echo.
pause
goto main_menu

:reset_full
echo This will remove build artifacts and runtime state.
set /p CONFIRM_RESET=Type YES to continue: 
if /I not "%CONFIRM_RESET%"=="YES" goto main_menu
call common.bat :reset_full
echo.
pause
goto main_menu

:reset_logs
echo This will remove the logs folder.
set /p CONFIRM_RESET=Type YES to continue: 
if /I not "%CONFIRM_RESET%"=="YES" goto main_menu
call common.bat :reset_logs_only
echo.
pause
goto main_menu

:reset_one_model
call common.bat :delete_one_model
echo.
pause
goto main_menu

:reset_all_models
echo This will delete all GGUF files under %MODEL_DIR%
set /p CONFIRM_RESET=Type YES to continue: 
if /I not "%CONFIRM_RESET%"=="YES" goto main_menu
call common.bat :delete_all_models
echo.
pause
goto main_menu

:done
exit /b 0
@echo off
setlocal EnableExtensions EnableDelayedExpansion

cd /d "%~dp0"

set "MODEL_DIR=models"
set "MODEL_INCLUDE=*.gguf"
set "HF_TOKEN="
set "ENABLE_LOGGING=1"
set "LOG_DIR=logs"

call common.bat :start_log download_model
call common.bat :banner "Download Model"

call common.bat :check_python || exit /b 1
call common.bat :check_hf || exit /b 1
call common.bat :ensure_dir "%MODEL_DIR%" || exit /b 1

echo.
echo Choose model repo:
call common.bat :list_repo_catalog
set /p REPO_CHOICE=Enter selection [1-7]: 
call common.bat :resolve_repo_choice "%REPO_CHOICE%" || (
    echo ERROR: No valid repo selected.
    exit /b 1
)

echo.
echo Choose GGUF include filter:
call common.bat :list_quant_menu
set /p QUANT_CHOICE=Enter selection [1-8]: 
call common.bat :resolve_quant_choice "%QUANT_CHOICE%" || (
    echo ERROR: No valid include filter selected.
    exit /b 1
)

set "MODEL_INCLUDE=%MODEL_PATTERN%"
set "MODEL_SUBDIR=%MODEL_REPO:/=__%"
set "TARGET_DIR=%MODEL_DIR%\%MODEL_SUBDIR%"

call common.bat :ensure_dir "%TARGET_DIR%" || exit /b 1

echo.
echo Repo          : %MODEL_REPO%
echo Include       : %MODEL_INCLUDE%
echo Target folder : %TARGET_DIR%

python -m huggingface_hub.cli download %MODEL_REPO% --include "%MODEL_INCLUDE%" --local-dir "%TARGET_DIR%"
if errorlevel 1 (
    echo ERROR: Model download failed.
    exit /b 1
)

> "%TARGET_DIR%\download-info.env" echo MODEL_REPO=%MODEL_REPO%
>> "%TARGET_DIR%\download-info.env" echo MODEL_INCLUDE=%MODEL_INCLUDE%
>> "%TARGET_DIR%\download-info.env" echo DOWNLOADED_AT=%DATE% %TIME%

echo.
echo ==========================================
echo DOWNLOAD COMPLETE
echo ==========================================
exit /b 0
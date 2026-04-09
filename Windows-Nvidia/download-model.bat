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
echo   1^) bartowski/Nemotron-3-Nano-30B-A3B-GGUF
echo   2^) lmstudio-community/Meta-Llama-3.1-8B-Instruct-GGUF
echo   3^) bartowski/Qwen2.5-14B-Instruct-GGUF
echo   4^) TheBloke/Mistral-7B-Instruct-v0.2-GGUF
echo   5^) bartowski/Llama-3.3-70B-Instruct-GGUF
echo   6^) bartowski/Qwen2.5-Coder-14B-Instruct-GGUF
echo   7^) Enter custom repo
set /p REPO_CHOICE=Enter selection [1-7]:

if "%REPO_CHOICE%"=="1" set "MODEL_REPO=bartowski/Nemotron-3-Nano-30B-A3B-GGUF"
if "%REPO_CHOICE%"=="2" set "MODEL_REPO=lmstudio-community/Meta-Llama-3.1-8B-Instruct-GGUF"
if "%REPO_CHOICE%"=="3" set "MODEL_REPO=bartowski/Qwen2.5-14B-Instruct-GGUF"
if "%REPO_CHOICE%"=="4" set "MODEL_REPO=TheBloke/Mistral-7B-Instruct-v0.2-GGUF"
if "%REPO_CHOICE%"=="5" set "MODEL_REPO=bartowski/Llama-3.3-70B-Instruct-GGUF"
if "%REPO_CHOICE%"=="6" set "MODEL_REPO=bartowski/Qwen2.5-Coder-14B-Instruct-GGUF"
if "%REPO_CHOICE%"=="7" set /p MODEL_REPO=Enter Hugging Face repo (owner/name):
if not defined MODEL_REPO (
    echo ERROR: No valid repo selected.
    exit /b 1
)

echo.
echo Choose GGUF include filter:
echo   1^) all GGUF files
echo   2^) Q4_K_M
echo   3^) Q4_K_S
echo   4^) Q5_K_M
echo   5^) Q6_K
echo   6^) Q8_0
echo   7^) IQ4_XS
echo   8^) custom pattern
set /p QUANT_CHOICE=Enter selection [1-8]:

if "%QUANT_CHOICE%"=="1" set "MODEL_PATTERN=*.gguf"
if "%QUANT_CHOICE%"=="2" set "MODEL_PATTERN=*Q4_K_M*.gguf"
if "%QUANT_CHOICE%"=="3" set "MODEL_PATTERN=*Q4_K_S*.gguf"
if "%QUANT_CHOICE%"=="4" set "MODEL_PATTERN=*Q5_K_M*.gguf"
if "%QUANT_CHOICE%"=="5" set "MODEL_PATTERN=*Q6_K*.gguf"
if "%QUANT_CHOICE%"=="6" set "MODEL_PATTERN=*Q8_0*.gguf"
if "%QUANT_CHOICE%"=="7" set "MODEL_PATTERN=*IQ4_XS*.gguf"
if "%QUANT_CHOICE%"=="8" set /p MODEL_PATTERN=Enter filename pattern ^(example *Q4_K_M*.gguf^):
if not defined MODEL_PATTERN (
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
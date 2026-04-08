@echo off
goto :eof

:init_defaults
if not defined LOG_DIR set "LOG_DIR=logs"
if not defined ENABLE_LOGGING set "ENABLE_LOGGING=1"
if not defined BUILD_DIR set "BUILD_DIR=build"
if not defined MODEL_DIR set "MODEL_DIR=models"
if not defined PRESET_DIR set "PRESET_DIR=presets"
if not defined LAST_SELECTION_FILE set "LAST_SELECTION_FILE=last-selection.env"
if not defined DEFAULT_PRESET_FILE set "DEFAULT_PRESET_FILE=default-preset.env"
if not defined INVENTORY_CSV set "INVENTORY_CSV=model-inventory.csv"
if not defined INVENTORY_DATA set "INVENTORY_DATA=%TEMP%\llama_inventory_data.csv"
if not defined SERVER_HOST set "SERVER_HOST=127.0.0.1"
if not defined SERVER_PORT set "SERVER_PORT=8080"
if not defined OPEN_BROWSER set "OPEN_BROWSER=1"
exit /b 0

:timestamp
for /f "usebackq delims=" %%T in (`powershell -NoProfile -ExecutionPolicy Bypass -Command "(Get-Date).ToString('yyyyMMdd_HHmmss')"`) do set "NOW_TS=%%T"
if not defined NOW_TS set "NOW_TS=unknown_time"
exit /b 0

:start_log
call :init_defaults
if "%ENABLE_LOGGING%"=="1" (
    call :ensure_dir "%LOG_DIR%" || exit /b 1
    call :timestamp
    set "LOG_FILE=%LOG_DIR%\%~1_%NOW_TS%.log"
    > "%LOG_FILE%" echo [%DATE% %TIME%] Starting %~1
    echo Logging to: %LOG_FILE%
) else (
    set "LOG_FILE="
)
exit /b 0

:log
if "%ENABLE_LOGGING%"=="1" if defined LOG_FILE >> "%LOG_FILE%" echo [%DATE% %TIME%] %~1
exit /b 0

:banner
echo.
echo --------------------------------------------------
echo %~1
echo --------------------------------------------------
call :log "%~1"
exit /b 0

:ensure_dir
if not exist "%~1" mkdir "%~1"
if errorlevel 1 (
    echo ERROR: Failed to create directory: %~1
    call :log "ERROR: Failed to create directory: %~1"
    exit /b 1
)
exit /b 0

:clean_dir
if exist "%~1" (
    rmdir /s /q "%~1"
    if exist "%~1" (
        echo ERROR: Failed to remove directory: %~1
        call :log "ERROR: Failed to remove directory: %~1"
        exit /b 1
    )
)
exit /b 0

:init_repo_catalog
set "REPO1=bartowski/Nemotron-3-Nano-30B-A3B-GGUF"
set "REPO2=lmstudio-community/Meta-Llama-3.1-8B-Instruct-GGUF"
set "REPO3=bartowski/Qwen2.5-14B-Instruct-GGUF"
set "REPO4=TheBloke/Mistral-7B-Instruct-v0.2-GGUF"
set "REPO5=bartowski/Llama-3.3-70B-Instruct-GGUF"
set "REPO6=bartowski/Qwen2.5-Coder-14B-Instruct-GGUF"
exit /b 0

:list_repo_catalog
call :init_repo_catalog
echo   1^) %REPO1%
echo   2^) %REPO2%
echo   3^) %REPO3%
echo   4^) %REPO4%
echo   5^) %REPO5%
echo   6^) %REPO6%
echo   7^) Enter custom repo
exit /b 0

:resolve_repo_choice
call :init_repo_catalog
if "%~1"=="1" set "MODEL_REPO=%REPO1%"
if "%~1"=="2" set "MODEL_REPO=%REPO2%"
if "%~1"=="3" set "MODEL_REPO=%REPO3%"
if "%~1"=="4" set "MODEL_REPO=%REPO4%"
if "%~1"=="5" set "MODEL_REPO=%REPO5%"
if "%~1"=="6" set "MODEL_REPO=%REPO6%"
if "%~1"=="7" set /p MODEL_REPO=Enter Hugging Face repo (owner/name): 
if not defined MODEL_REPO exit /b 1
exit /b 0

:list_quant_menu
echo   1^) all GGUF files
echo   2^) Q4_K_M
echo   3^) Q4_K_S
echo   4^) Q5_K_M
echo   5^) Q6_K
echo   6^) Q8_0
echo   7^) IQ4_XS
echo   8^) custom pattern
exit /b 0

:resolve_quant_choice
if "%~1"=="1" set "MODEL_PATTERN=*.gguf"
if "%~1"=="2" set "MODEL_PATTERN=*Q4_K_M*.gguf"
if "%~1"=="3" set "MODEL_PATTERN=*Q4_K_S*.gguf"
if "%~1"=="4" set "MODEL_PATTERN=*Q5_K_M*.gguf"
if "%~1"=="5" set "MODEL_PATTERN=*Q6_K*.gguf"
if "%~1"=="6" set "MODEL_PATTERN=*Q8_0*.gguf"
if "%~1"=="7" set "MODEL_PATTERN=*IQ4_XS*.gguf"
if "%~1"=="8" set /p MODEL_PATTERN=Enter filename pattern ^(example *Q4_K_M*.gguf^): 
if not defined MODEL_PATTERN exit /b 1
exit /b 0

:check_python
call :banner "Checking Python"
where python >nul 2>&1 || (
    echo ERROR: Python is not on PATH.
    exit /b 1
)
python --version || exit /b 1
exit /b 0

:check_hf
call :banner "Checking huggingface_hub"
python -c "import huggingface_hub" >nul 2>&1
if errorlevel 1 (
    echo Installing huggingface_hub...
    python -m pip install -U pip huggingface_hub || exit /b 1
)
if defined HF_TOKEN if not "%HF_TOKEN%"=="" (
    call :banner "Logging into Hugging Face"
    python -c "from huggingface_hub import login; login(token=r'%HF_TOKEN%', add_to_git_credential=False)" || exit /b 1
)
exit /b 0

:check_vs_x64
call :banner "Locating Visual Studio"
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%VSWHERE%" (
    echo ERROR: vswhere.exe not found.
    exit /b 1
)

set "VSINSTALL="
for /f "usebackq tokens=*" %%I in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSINSTALL=%%I"

if not defined VSINSTALL (
    echo ERROR: Visual Studio C++ tools not found.
    exit /b 1
)

echo Visual Studio:
echo   %VSINSTALL%

call "%VSINSTALL%\VC\Auxiliary\Build\vcvars64.bat" >nul 2>&1 || exit /b 1

set "CL_PATH="
for /f "delims=" %%A in ('where cl 2^>nul') do if not defined CL_PATH set "CL_PATH=%%A"
if not defined CL_PATH (
    echo ERROR: cl.exe not found after vcvars64.
    exit /b 1
)

echo %CL_PATH% | findstr /i "Hostx64\x64" >nul
if errorlevel 1 (
    echo ERROR: MSVC is not running in Hostx64\x64 mode.
    exit /b 1
)

exit /b 0

:check_cuda
call :banner "Checking CUDA"
where nvcc >nul 2>&1
if errorlevel 1 (
    echo WARNING: nvcc not found on PATH.
) else (
    nvcc --version
)
exit /b 0

:detect_gpu
set "GPU_NAME=Unknown"
set "GPU_VRAM_MB=0"
set "GPU_LINE="
where nvidia-smi >nul 2>&1 || exit /b 0
for /f "usebackq tokens=* delims=" %%L in (`nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits 2^>nul`) do if not defined GPU_LINE set "GPU_LINE=%%L"
if not defined GPU_LINE exit /b 0
for /f "tokens=1,* delims=," %%A in ("%GPU_LINE%") do (
    set "GPU_NAME=%%A"
    set "GPU_VRAM_MB=%%B"
)
for /f "tokens=* delims= " %%A in ("%GPU_NAME%") do set "GPU_NAME=%%A"
for /f "tokens=* delims= " %%A in ("%GPU_VRAM_MB%") do set "GPU_VRAM_MB=%%A"
exit /b 0

:detect_system_ram
set "SYS_RAM_MB=0"
for /f "usebackq delims=" %%R in (`powershell -NoProfile -ExecutionPolicy Bypass -Command "[int]([math]::Floor((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1MB))"`) do set "SYS_RAM_MB=%%R"
if not defined SYS_RAM_MB set "SYS_RAM_MB=0"
exit /b 0

:find_binaries
set "SERVER_EXE="
set "CLI_EXE="
if exist "%BUILD_DIR%\bin\Release\llama-server.exe" set "SERVER_EXE=%BUILD_DIR%\bin\Release\llama-server.exe"
if exist "%BUILD_DIR%\bin\llama-server.exe" set "SERVER_EXE=%BUILD_DIR%\bin\llama-server.exe"
if exist "%BUILD_DIR%\Release\llama-server.exe" set "SERVER_EXE=%BUILD_DIR%\Release\llama-server.exe"

if exist "%BUILD_DIR%\bin\Release\llama-cli.exe" set "CLI_EXE=%BUILD_DIR%\bin\Release\llama-cli.exe"
if exist "%BUILD_DIR%\bin\llama-cli.exe" set "CLI_EXE=%BUILD_DIR%\bin\llama-cli.exe"
if exist "%BUILD_DIR%\Release\llama-cli.exe" set "CLI_EXE=%BUILD_DIR%\Release\llama-cli.exe"

if not defined SERVER_EXE if not defined CLI_EXE (
    echo ERROR: Could not find llama-server.exe or llama-cli.exe
    exit /b 1
)
exit /b 0

:detect_model_size
for %%F in ("%MODEL_FILE%") do set "MODEL_SIZE_BYTES=%%~zF"
for /f "usebackq delims=" %%S in (`powershell -NoProfile -ExecutionPolicy Bypass -Command "[math]::Round([double]::Parse('%MODEL_SIZE_BYTES%') / 1GB, 2)"`) do set "MODEL_SIZE_GB=%%S"
if not defined MODEL_SIZE_GB set "MODEL_SIZE_GB=0"
exit /b 0

:apply_runtime_profile
set "TRY1_NGL=80"
set "TRY1_CTX=4096"
set "TRY2_NGL=50"
set "TRY2_CTX=3072"
set "TRY3_NGL=20"
set "TRY3_CTX=2048"
set "TRY4_NGL=0"
set "TRY4_CTX=2048"
set "TRY5_NGL=0"
set "TRY5_CTX=1536"

if "%GPU_VRAM_MB%"=="0" exit /b 0

if %GPU_VRAM_MB% LEQ 8192 (
    set "TRY1_NGL=20"
    set "TRY1_CTX=2048"
    set "TRY2_NGL=10"
    set "TRY2_CTX=2048"
    set "TRY3_NGL=0"
    set "TRY3_CTX=2048"
    set "TRY4_NGL=0"
    set "TRY4_CTX=1536"
    set "TRY5_NGL=0"
    set "TRY5_CTX=1024"
    exit /b 0
)

if %GPU_VRAM_MB% LEQ 12288 (
    set "TRY1_NGL=40"
    set "TRY1_CTX=3072"
    set "TRY2_NGL=20"
    set "TRY2_CTX=3072"
    set "TRY3_NGL=10"
    set "TRY3_CTX=2048"
    set "TRY4_NGL=0"
    set "TRY4_CTX=2048"
    set "TRY5_NGL=0"
    set "TRY5_CTX=1536"
    exit /b 0
)

if %GPU_VRAM_MB% LEQ 24576 (
    set "TRY1_NGL=999"
    set "TRY1_CTX=4096"
    set "TRY2_NGL=80"
    set "TRY2_CTX=4096"
    set "TRY3_NGL=50"
    set "TRY3_CTX=4096"
    set "TRY4_NGL=20"
    set "TRY4_CTX=3072"
    set "TRY5_NGL=0"
    set "TRY5_CTX=2048"
    exit /b 0
)

set "TRY1_NGL=999"
set "TRY1_CTX=8192"
set "TRY2_NGL=120"
set "TRY2_CTX=8192"
set "TRY3_NGL=80"
set "TRY3_CTX=6144"
set "TRY4_NGL=50"
set "TRY4_CTX=4096"
set "TRY5_NGL=0"
set "TRY5_CTX=4096"
exit /b 0

:write_runtime_env
> runtime.env echo MODEL_FILE=%MODEL_FILE%
>> runtime.env echo MODEL_SIZE_GB=%MODEL_SIZE_GB%
>> runtime.env echo RUN_MODE=%RUN_MODE%
>> runtime.env echo GPU_NAME=%GPU_NAME%
>> runtime.env echo GPU_VRAM_MB=%GPU_VRAM_MB%
>> runtime.env echo SYS_RAM_MB=%SYS_RAM_MB%
>> runtime.env echo SERVER_HOST=%SERVER_HOST%
>> runtime.env echo SERVER_PORT=%SERVER_PORT%
>> runtime.env echo TRY1_NGL=%TRY1_NGL%
>> runtime.env echo TRY1_CTX=%TRY1_CTX%
exit /b 0

:write_runtime_json
> runtime-config.json echo {
>> runtime-config.json echo   "model_file": "%MODEL_FILE:\=\\%",
>> runtime-config.json echo   "model_size_gb": %MODEL_SIZE_GB%,
>> runtime-config.json echo   "run_mode": "%RUN_MODE%",
>> runtime-config.json echo   "gpu_name": "%GPU_NAME%",
>> runtime-config.json echo   "gpu_vram_mb": %GPU_VRAM_MB%,
>> runtime-config.json echo   "sys_ram_mb": %SYS_RAM_MB%,
>> runtime-config.json echo   "server_host": "%SERVER_HOST%",
>> runtime-config.json echo   "server_port": %SERVER_PORT%,
>> runtime-config.json echo   "ngl": %TRY1_NGL%,
>> runtime-config.json echo   "ctx": %TRY1_CTX%
>> runtime-config.json echo }
exit /b 0

:write_run_config
> run-selected-model.bat echo @echo off
>> run-selected-model.bat echo setlocal
>> run-selected-model.bat echo set "MODEL_FILE=%MODEL_FILE%"
>> run-selected-model.bat echo set "RUN_MODE=%RUN_MODE%"
>> run-selected-model.bat echo set "SERVER_HOST=%SERVER_HOST%"
>> run-selected-model.bat echo set "SERVER_PORT=%SERVER_PORT%"
>> run-selected-model.bat echo set "NGL=%TRY1_NGL%"
>> run-selected-model.bat echo set "CTX=%TRY1_CTX%"
if defined SERVER_EXE >> run-selected-model.bat echo set "SERVER_EXE=%SERVER_EXE%"
if defined CLI_EXE >> run-selected-model.bat echo set "CLI_EXE=%CLI_EXE%"
>> run-selected-model.bat echo if /I "%%RUN_MODE%%"=="server" "%%SERVER_EXE%%" -m "%%MODEL_FILE%%" --host %%SERVER_HOST%% --port %%SERVER_PORT%% -c %%CTX%% -ngl %%NGL%%
>> run-selected-model.bat echo if /I not "%%RUN_MODE%%"=="server" "%%CLI_EXE%%" -m "%%MODEL_FILE%%" -c %%CTX%% -ngl %%NGL%% -p "Hello"
exit /b 0

:save_last_selection
> "%LAST_SELECTION_FILE%" echo LAST_MODEL_FILE=%MODEL_FILE%
>> "%LAST_SELECTION_FILE%" echo LAST_RUN_MODE=%RUN_MODE%
>> "%LAST_SELECTION_FILE%" echo LAST_SERVER_HOST=%SERVER_HOST%
>> "%LAST_SELECTION_FILE%" echo LAST_SERVER_PORT=%SERVER_PORT%
>> "%LAST_SELECTION_FILE%" echo LAST_TRY1_NGL=%TRY1_NGL%
>> "%LAST_SELECTION_FILE%" echo LAST_TRY1_CTX=%TRY1_CTX%
exit /b 0

:load_last_selection
if exist "%LAST_SELECTION_FILE%" (
    for /f "usebackq tokens=1,* delims==" %%A in ("%LAST_SELECTION_FILE%") do set "%%A=%%B"
)
exit /b 0

:doctor
call :banner "Doctor / Diagnostics"
set "DOCTOR_WARN=0"
set "DOCTOR_FAIL=0"

call :doctor_python
call :doctor_hf
call :doctor_vs
call :doctor_cuda
call :doctor_gpu
call :doctor_binaries
call :doctor_models
call :doctor_state

echo.
echo ==================================================
echo Doctor summary
echo ==================================================
echo Warnings : %DOCTOR_WARN%
echo Failures : %DOCTOR_FAIL%
if "%DOCTOR_FAIL%"=="0" (
    echo Status   : PASS
) else (
    echo Status   : CHECK ISSUES ABOVE
)
echo ==================================================
if "%DOCTOR_FAIL%"=="0" if "%DOCTOR_WARN%"=="0" echo Next step: Build or run your preferred preset.
if not "%DOCTOR_FAIL%"=="0" echo Next step: Resolve failures first, then rerun Doctor.
exit /b 0

:doctor_ok
echo [OK] %~1
exit /b 0

:doctor_warn
echo [WARN] %~1
set /a DOCTOR_WARN+=1
exit /b 0

:doctor_fail
echo [FAIL] %~1
set /a DOCTOR_FAIL+=1
exit /b 0

:doctor_python
where python >nul 2>&1 || (call :doctor_fail "Python not found on PATH" & exit /b 0)
for /f "delims=" %%A in ('python --version 2^>^&1') do set "PY_VER=%%A"
call :doctor_ok "Python detected: %PY_VER%"
exit /b 0

:doctor_hf
python -c "import huggingface_hub" >nul 2>&1
if errorlevel 1 (call :doctor_warn "huggingface_hub not installed") else call :doctor_ok "huggingface_hub installed"
exit /b 0

:doctor_vs
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%VSWHERE%" (call :doctor_fail "vswhere.exe not found" & exit /b 0)
set "VSINSTALL="
for /f "usebackq tokens=*" %%I in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSINSTALL=%%I"
if not defined VSINSTALL (call :doctor_fail "Visual Studio C++ tools not found" & exit /b 0)
call "%VSINSTALL%\VC\Auxiliary\Build\vcvars64.bat" >nul 2>&1
if errorlevel 1 (call :doctor_fail "vcvars64.bat failed" & exit /b 0)
set "CL_PATH="
for /f "delims=" %%A in ('where cl 2^>nul') do if not defined CL_PATH set "CL_PATH=%%A"
if not defined CL_PATH (call :doctor_fail "cl.exe not found after vcvars64" & exit /b 0)
echo %CL_PATH% | findstr /i "Hostx64\x64" >nul
if errorlevel 1 (call :doctor_fail "MSVC is not in Hostx64\x64 mode") else call :doctor_ok "MSVC x64 toolchain active"
exit /b 0

:doctor_cuda
where nvcc >nul 2>&1 || (call :doctor_warn "nvcc not found on PATH" & exit /b 0)
call :doctor_ok "CUDA detected"
exit /b 0

:doctor_gpu
where nvidia-smi >nul 2>&1 || (call :doctor_warn "nvidia-smi not found" & exit /b 0)
set "GPU_LINE="
for /f "usebackq tokens=* delims=" %%L in (`nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits 2^>nul`) do if not defined GPU_LINE set "GPU_LINE=%%L"
if not defined GPU_LINE (call :doctor_warn "GPU query failed") else call :doctor_ok "GPU detected: %GPU_LINE%"
exit /b 0

:doctor_binaries
call :find_binaries >nul 2>&1
if errorlevel 1 (
    call :doctor_warn "llama binaries not found under %BUILD_DIR%"
) else (
    if defined SERVER_EXE call :doctor_ok "llama-server.exe found"
    if defined CLI_EXE call :doctor_ok "llama-cli.exe found"
)
exit /b 0

:doctor_models
if not exist "%MODEL_DIR%" (call :doctor_warn "Model directory not found: %MODEL_DIR%" & exit /b 0)
set "MODEL_COUNT=0"
for /f "delims=" %%F in ('dir /b /s "%MODEL_DIR%\*.gguf" 2^>nul') do set /a MODEL_COUNT+=1
if "%MODEL_COUNT%"=="0" (call :doctor_warn "No GGUF files found under %MODEL_DIR%") else call :doctor_ok "GGUF files found: %MODEL_COUNT%"
exit /b 0

:doctor_state
if exist "%LAST_SELECTION_FILE%" (call :doctor_ok "%LAST_SELECTION_FILE% found") else call :doctor_warn "%LAST_SELECTION_FILE% not found"
if exist "runtime.env" (call :doctor_ok "runtime.env found") else call :doctor_warn "runtime.env not found"
if exist "runtime-config.json" (call :doctor_ok "runtime-config.json found") else call :doctor_warn "runtime-config.json not found"
if exist "%DEFAULT_PRESET_FILE%" (
    for /f "usebackq tokens=1,* delims==" %%A in ("%DEFAULT_PRESET_FILE%") do if /i "%%A"=="DEFAULT_PRESET" set "DEFAULT_PRESET=%%B"
    if defined DEFAULT_PRESET (
        if exist "%PRESET_DIR%\%DEFAULT_PRESET%.env" (call :doctor_ok "Default preset valid: %DEFAULT_PRESET%") else call :doctor_warn "Default preset missing: %DEFAULT_PRESET%"
    ) else (
        call :doctor_warn "default-preset.env exists but is empty"
    )
) else (
    call :doctor_warn "default-preset.env not found"
)
exit /b 0

:inventory_manager
call :banner "Model inventory manager"
call :load_last_selection
:inventory_menu_loop
echo.
echo ==================================================
echo Model inventory
echo ==================================================
echo   1^) View newest first
echo   2^) View largest first
echo   3^) View path/name order
echo   4^) Export current inventory to CSV
echo   5^) Delete model by index
echo   6^) Back
echo ==================================================
set /p INVENTORY_ACTION=Enter selection [1-6]: 
if "%INVENTORY_ACTION%"=="1" (set "INV_MODE=newest" & call :inventory_core newest & goto inventory_menu_loop)
if "%INVENTORY_ACTION%"=="2" (set "INV_MODE=largest" & call :inventory_core largest & goto inventory_menu_loop)
if "%INVENTORY_ACTION%"=="3" (set "INV_MODE=name" & call :inventory_core name & goto inventory_menu_loop)
if "%INVENTORY_ACTION%"=="4" (if not defined INV_MODE set "INV_MODE=newest" & call :export_inventory_csv "%INV_MODE%" & goto inventory_menu_loop)
if "%INVENTORY_ACTION%"=="5" (if not defined INV_MODE set "INV_MODE=newest" & call :delete_model_by_inventory_index "%INV_MODE%" & goto inventory_menu_loop)
if "%INVENTORY_ACTION%"=="6" exit /b 0
echo Invalid inventory selection.
goto inventory_menu_loop

:inventory_core
set "INV_MODE=%~1"
if not exist "%MODEL_DIR%" (
    echo Model directory not found: %MODEL_DIR%
    exit /b 1
)
if exist "%INVENTORY_DATA%" del /f /q "%INVENTORY_DATA%" >nul 2>&1
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$modelDir = Resolve-Path '%MODEL_DIR%' -ErrorAction SilentlyContinue; " ^
  "$lastModel = $null; if (Test-Path '%LAST_SELECTION_FILE%') { $line = Get-Content '%LAST_SELECTION_FILE%' | ? { $_ -like 'LAST_MODEL_FILE=*' } | select -First 1; if ($line) { $lastModel = $line.Substring('LAST_MODEL_FILE='.Length) } }; " ^
  "$files = Get-ChildItem -Path $modelDir -Recurse -File -Filter *.gguf -ErrorAction SilentlyContinue; " ^
  "if (-not $files) { Write-Host 'No GGUF files found.'; exit 2 }; " ^
  "switch ('%INV_MODE%') { 'newest' { $files = $files | Sort-Object LastWriteTime -Descending }; 'largest' { $files = $files | Sort-Object Length -Descending }; default { $files = $files | Sort-Object FullName } }; " ^
  "$rows=@(); $i=0; foreach($f in $files){ $i++; $mark=''; if($lastModel -and ($f.FullName -ieq $lastModel)){ $mark='*' }; $rows += [pscustomobject]@{Index=$i;Mark=$mark;SizeGB=[math]::Round($f.Length/1GB,2);Modified=$f.LastWriteTime.ToString('yyyy-MM-dd HH:mm:ss');Path=$f.FullName;Bytes=$f.Length} }; " ^
  "$rows | Export-Csv -Path '%INVENTORY_DATA%' -NoTypeInformation -Encoding UTF8; " ^
  "Write-Host ''; Write-Host 'Idx  Cur  Size(GB)  Modified             Path'; Write-Host '---  ---  --------  -------------------  ----'; " ^
  "foreach($r in $rows){ Write-Host ('{0,3}  {1,3}  {2,8:N2}  {3}  {4}' -f $r.Index,$r.Mark,$r.SizeGB,$r.Modified,$r.Path) }; " ^
  "$totalBytes = ($rows | Measure-Object Bytes -Sum).Sum; Write-Host ''; Write-Host ('GGUF count : {0}' -f $rows.Count); Write-Host ('Total size : {0:N2} GB' -f [math]::Round($totalBytes/1GB,2)); Write-Host ''; Write-Host '* in Cur column = remembered model';"
exit /b %errorlevel%

:export_inventory_csv
set "INV_MODE=%~1"
call :inventory_core "%INV_MODE%" || exit /b 1
copy /y "%INVENTORY_DATA%" "%INVENTORY_CSV%" >nul || exit /b 1
echo Exported inventory to: %INVENTORY_CSV%
exit /b 0

:delete_model_by_inventory_index
set "INV_MODE=%~1"
call :inventory_core "%INV_MODE%" || exit /b 1
if not exist "%INVENTORY_DATA%" exit /b 1
set /p DELETE_INDEX=Enter inventory index to delete: 
if not defined DELETE_INDEX exit /b 1
set "MODEL_TO_DELETE="
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$rows = Import-Csv '%INVENTORY_DATA%'; $row = $rows | Where-Object { $_.Index -eq '%DELETE_INDEX%' } | Select-Object -First 1; if($row){ [Console]::WriteLine($row.Path) }" > "%TEMP%\llama_delete_target.txt"
set /p MODEL_TO_DELETE=<"%TEMP%\llama_delete_target.txt"
del /f /q "%TEMP%\llama_delete_target.txt" >nul 2>&1
if not defined MODEL_TO_DELETE (
    echo Invalid inventory index.
    exit /b 1
)
if defined LAST_MODEL_FILE if /i "%MODEL_TO_DELETE%"=="%LAST_MODEL_FILE%" echo This is the remembered current model.
echo Selected:
echo   %MODEL_TO_DELETE%
set /p CONFIRM_DELETE=Type DELETE to continue: 
if /I not "%CONFIRM_DELETE%"=="DELETE" exit /b 0
del /f /q "%MODEL_TO_DELETE%"
if exist "%MODEL_TO_DELETE%" (
    echo Failed to delete model.
    exit /b 1
)
call :remove_empty_model_dirs
echo Model deleted.
exit /b 0

:preset_manager
call :banner "Preset manager"
call :ensure_dir "%PRESET_DIR%" || exit /b 1
:preset_loop
echo.
echo ==================================================
echo Presets
echo ==================================================
echo   1^) List presets
echo   2^) Show preset details
echo   3^) Save current state as preset
echo   4^) Run preset
echo   5^) Clone preset
echo   6^) Edit preset
echo   7^) Set default preset
echo   8^) Delete preset
echo   9^) Open presets folder
echo  10^) Back
echo ==================================================
set /p PRESET_ACTION=Enter selection [1-10]: 
if "%PRESET_ACTION%"=="1" (call :list_presets & goto preset_loop)
if "%PRESET_ACTION%"=="2" (call :show_preset & goto preset_loop)
if "%PRESET_ACTION%"=="3" (call :save_preset_from_current & goto preset_loop)
if "%PRESET_ACTION%"=="4" (call :run_preset & goto preset_loop)
if "%PRESET_ACTION%"=="5" (call :clone_preset & goto preset_loop)
if "%PRESET_ACTION%"=="6" (call :edit_preset & goto preset_loop)
if "%PRESET_ACTION%"=="7" (call :set_default_preset & goto preset_loop)
if "%PRESET_ACTION%"=="8" (call :delete_preset & goto preset_loop)
if "%PRESET_ACTION%"=="9" (start "" "%CD%\%PRESET_DIR%" & goto preset_loop)
if "%PRESET_ACTION%"=="10" exit /b 0
echo Invalid preset selection.
goto preset_loop

:list_presets
call :banner "Preset list"
set "PRESET_COUNT=0"
for /f "delims=" %%F in ('dir /b "%PRESET_DIR%\*.env" 2^>nul') do (
    set /a PRESET_COUNT+=1
    echo   !PRESET_COUNT!^) %%~nF
)
if "%PRESET_COUNT%"=="0" echo No presets found.
exit /b 0

:show_preset
set /p PRESET_NAME=Enter preset name: 
if not defined PRESET_NAME exit /b 1
set "PRESET_FILE=%PRESET_DIR%\%PRESET_NAME%.env"
if not exist "%PRESET_FILE%" (
    echo Preset not found.
    exit /b 1
)
type "%PRESET_FILE%"
exit /b 0

:save_preset_from_current
if not exist "runtime.env" (
    echo runtime.env not found. Run a model first.
    exit /b 1
)
set /p PRESET_NAME=Enter preset name: 
if not defined PRESET_NAME exit /b 1
set "PRESET_FILE=%PRESET_DIR%\%PRESET_NAME%.env"
copy /y "runtime.env" "%PRESET_FILE%" >nul || exit /b 1
echo PRESET_NAME=%PRESET_NAME%>> "%PRESET_FILE%"
echo Saved preset: %PRESET_NAME%
exit /b 0

:load_preset_env
set "PRESET_NAME=%~1"
if not defined PRESET_NAME exit /b 1
set "PRESET_FILE=%PRESET_DIR%\%PRESET_NAME%.env"
if not exist "%PRESET_FILE%" exit /b 1
for /f "usebackq tokens=1,* delims==" %%A in ("%PRESET_FILE%") do set "%%A=%%B"
exit /b 0

:validate_loaded_preset
if not defined MODEL_FILE (
    echo Preset missing MODEL_FILE.
    exit /b 1
)
if not exist "%MODEL_FILE%" (
    echo Preset model file not found:
    echo   %MODEL_FILE%
    exit /b 1
)
if /I not "%RUN_MODE%"=="server" if /I not "%RUN_MODE%"=="cli" (
    echo Preset RUN_MODE must be server or cli.
    exit /b 1
)
if not defined TRY1_NGL set "TRY1_NGL=80"
if not defined TRY1_CTX set "TRY1_CTX=4096"
if not defined SERVER_HOST set "SERVER_HOST=127.0.0.1"
if not defined SERVER_PORT set "SERVER_PORT=8080"
call :find_binaries || exit /b 1
exit /b 0

:run_preset
set /p PRESET_NAME=Enter preset name: 
if not defined PRESET_NAME exit /b 1
call :load_preset_env "%PRESET_NAME%" || (echo Preset not found. & exit /b 1)
call :validate_loaded_preset || exit /b 1
echo Running preset : %PRESET_NAME%
echo Model          : %MODEL_FILE%
echo Mode           : %RUN_MODE%
if /I "%RUN_MODE%"=="server" (
    call :launch_server_with_fallbacks
) else (
    call :launch_cli
)
exit /b %errorlevel%

:clone_preset
set /p SOURCE_PRESET=Enter source preset name: 
if not defined SOURCE_PRESET exit /b 1
set "SOURCE_FILE=%PRESET_DIR%\%SOURCE_PRESET%.env"
if not exist "%SOURCE_FILE%" (
    echo Source preset not found.
    exit /b 1
)
set /p DEST_PRESET=Enter new preset name: 
if not defined DEST_PRESET exit /b 1
set "DEST_FILE=%PRESET_DIR%\%DEST_PRESET%.env"
copy /y "%SOURCE_FILE%" "%DEST_FILE%" >nul || exit /b 1
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "(Get-Content '%DEST_FILE%') -replace '^PRESET_NAME=.*$','PRESET_NAME=%DEST_PRESET%' | Set-Content '%DEST_FILE%'"
echo Cloned preset to: %DEST_PRESET%
exit /b 0

:edit_preset
set /p PRESET_NAME=Enter preset name to edit: 
if not defined PRESET_NAME exit /b 1
call :load_preset_env "%PRESET_NAME%" || (echo Preset not found. & exit /b 1)
echo Leave a field blank to keep the current value.
echo Current MODEL_FILE: %MODEL_FILE%
set /p NEW_MODEL_FILE=New MODEL_FILE: 
if not "%NEW_MODEL_FILE%"=="" set "MODEL_FILE=%NEW_MODEL_FILE%"
echo Current RUN_MODE: %RUN_MODE%
set /p NEW_RUN_MODE=New RUN_MODE [server/cli]: 
if not "%NEW_RUN_MODE%"=="" set "RUN_MODE=%NEW_RUN_MODE%"
echo Current SERVER_HOST: %SERVER_HOST%
set /p NEW_SERVER_HOST=New SERVER_HOST: 
if not "%NEW_SERVER_HOST%"=="" set "SERVER_HOST=%NEW_SERVER_HOST%"
echo Current SERVER_PORT: %SERVER_PORT%
set /p NEW_SERVER_PORT=New SERVER_PORT: 
if not "%NEW_SERVER_PORT%"=="" set "SERVER_PORT=%NEW_SERVER_PORT%"
echo Current TRY1_NGL: %TRY1_NGL%
set /p NEW_NGL=New TRY1_NGL: 
if not "%NEW_NGL%"=="" set "TRY1_NGL=%NEW_NGL%"
echo Current TRY1_CTX: %TRY1_CTX%
set /p NEW_CTX=New TRY1_CTX: 
if not "%NEW_CTX%"=="" set "TRY1_CTX=%NEW_CTX%"
set "PRESET_FILE=%PRESET_DIR%\%PRESET_NAME%.env"
> "%PRESET_FILE%" echo PRESET_NAME=%PRESET_NAME%
>> "%PRESET_FILE%" echo MODEL_FILE=%MODEL_FILE%
>> "%PRESET_FILE%" echo RUN_MODE=%RUN_MODE%
>> "%PRESET_FILE%" echo SERVER_HOST=%SERVER_HOST%
>> "%PRESET_FILE%" echo SERVER_PORT=%SERVER_PORT%
>> "%PRESET_FILE%" echo TRY1_NGL=%TRY1_NGL%
>> "%PRESET_FILE%" echo TRY1_CTX=%TRY1_CTX%
echo Preset updated.
exit /b 0

:set_default_preset
set /p PRESET_NAME=Enter preset name to set as default: 
if not defined PRESET_NAME exit /b 1
if not exist "%PRESET_DIR%\%PRESET_NAME%.env" (
    echo Preset not found.
    exit /b 1
)
> "%DEFAULT_PRESET_FILE%" echo DEFAULT_PRESET=%PRESET_NAME%
echo Default preset set to: %PRESET_NAME%
exit /b 0

:run_default_preset
if not exist "%DEFAULT_PRESET_FILE%" (
    echo No default preset set.
    exit /b 1
)
set "DEFAULT_PRESET="
for /f "usebackq tokens=1,* delims==" %%A in ("%DEFAULT_PRESET_FILE%") do if /I "%%A"=="DEFAULT_PRESET" set "DEFAULT_PRESET=%%B"
if not defined DEFAULT_PRESET (
    echo default-preset.env is empty.
    exit /b 1
)
set "PRESET_NAME=%DEFAULT_PRESET%"
call :load_preset_env "%PRESET_NAME%" || (echo Default preset not found. & exit /b 1)
call :validate_loaded_preset || exit /b 1
echo Running default preset: %PRESET_NAME%
if /I "%RUN_MODE%"=="server" (
    call :launch_server_with_fallbacks
) else (
    call :launch_cli
)
exit /b %errorlevel%

:delete_preset
set /p PRESET_NAME=Enter preset name: 
if not defined PRESET_NAME exit /b 1
set "PRESET_FILE=%PRESET_DIR%\%PRESET_NAME%.env"
if not exist "%PRESET_FILE%" (
    echo Preset not found.
    exit /b 1
)
set /p CONFIRM_DELETE=Type DELETE to continue: 
if /I not "%CONFIRM_DELETE%"=="DELETE" exit /b 0
del /f /q "%PRESET_FILE%"
if exist "%PRESET_FILE%" (
    echo Failed to delete preset.
    exit /b 1
)
echo Preset deleted: %PRESET_NAME%
exit /b 0

:reset_build_only
call :clean_dir "%BUILD_DIR%"
echo Build artifacts removed.
exit /b 0

:reset_runtime_only
if exist "runtime.env" del /f /q "runtime.env"
if exist "runtime-config.json" del /f /q "runtime-config.json"
if exist "run-selected-model.bat" del /f /q "run-selected-model.bat"
if exist "%LAST_SELECTION_FILE%" del /f /q "%LAST_SELECTION_FILE%"
echo Runtime state removed.
exit /b 0

:reset_logs_only
if exist "%LOG_DIR%" rmdir /s /q "%LOG_DIR%"
echo Logs removed.
exit /b 0

:reset_full
call :reset_build_only || exit /b 1
call :reset_runtime_only || exit /b 1
echo Full reset complete.
exit /b 0

:delete_one_model
if not exist "%MODEL_DIR%" (
    echo Model directory not found: %MODEL_DIR%
    exit /b 1
)
set "COUNT=0"
for /f "delims=" %%F in ('dir /b /s "%MODEL_DIR%\*.gguf" 2^>nul') do (
    set /a COUNT+=1
    set "MODEL[!COUNT!]=%%F"
    echo   !COUNT!^) %%F
)
if "%COUNT%"=="0" (
    echo No GGUF files found.
    exit /b 1
)
set /p MODEL_DELETE_CHOICE=Enter selection [1-%COUNT%]: 
call set "MODEL_TO_DELETE=%%MODEL[%MODEL_DELETE_CHOICE%]%%"
if not defined MODEL_TO_DELETE (
    echo Invalid selection.
    exit /b 1
)
echo Selected:
echo   %MODEL_TO_DELETE%
set /p CONFIRM_DELETE=Type DELETE to continue: 
if /I not "%CONFIRM_DELETE%"=="DELETE" exit /b 0
del /f /q "%MODEL_TO_DELETE%"
if exist "%MODEL_TO_DELETE%" (
    echo Failed to delete model.
    exit /b 1
)
call :remove_empty_model_dirs
echo Model deleted.
exit /b 0

:delete_all_models
if not exist "%MODEL_DIR%" (
    echo Model directory not found: %MODEL_DIR%
    exit /b 1
)
for /f "delims=" %%F in ('dir /b /s "%MODEL_DIR%\*.gguf" 2^>nul') do del /f /q "%%F"
call :remove_empty_model_dirs
echo All GGUF files removed.
exit /b 0

:remove_empty_model_dirs
for /f "delims=" %%D in ('dir /ad /b /s "%MODEL_DIR%" 2^>nul ^| sort /R') do (
    dir /b "%%D" >nul 2>&1
    if errorlevel 1 rmdir "%%D" >nul 2>&1
)
exit /b 0

:launch_server_with_fallbacks
call :find_binaries || exit /b 1
if not defined SERVER_EXE (
    echo ERROR: llama-server.exe not found.
    exit /b 1
)
call :try_launch_server "%TRY1_NGL%" "%TRY1_CTX%" && exit /b 0
call :try_launch_server "%TRY2_NGL%" "%TRY2_CTX%" && exit /b 0
call :try_launch_server "%TRY3_NGL%" "%TRY3_CTX%" && exit /b 0
call :try_launch_server "%TRY4_NGL%" "%TRY4_CTX%" && exit /b 0
call :try_launch_server "%TRY5_NGL%" "%TRY5_CTX%" && exit /b 0
echo ERROR: All server launch attempts failed.
exit /b 1

:try_launch_server
set "TRY_NGL=%~1"
set "TRY_CTX=%~2"
echo Trying server with -ngl %TRY_NGL% -c %TRY_CTX%
set "LOGFILE=%TEMP%\llama_server_startup.log"
if exist "%LOGFILE%" del /f /q "%LOGFILE%" >nul 2>&1
start "llama-server" /b cmd /c ""%SERVER_EXE%" -m "%MODEL_FILE%" --host %SERVER_HOST% --port %SERVER_PORT% -c %TRY_CTX% -ngl %TRY_NGL% > "%LOGFILE%" 2>&1"
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$ok=$false; $deadline=(Get-Date).AddSeconds(18); while((Get-Date)-lt $deadline){ try { $r=Invoke-WebRequest -UseBasicParsing ('http://%SERVER_HOST%:%SERVER_PORT%/') -TimeoutSec 2; if($r.StatusCode -ge 200){ $ok=$true; break } } catch {}; Start-Sleep -Milliseconds 900 }; if($ok){ exit 0 } else { exit 1 }"
if errorlevel 1 (
    echo Launch failed for -ngl %TRY_NGL% -c %TRY_CTX%
    if exist "%LOGFILE%" powershell -NoProfile -ExecutionPolicy Bypass -Command "Get-Content '%LOGFILE%' -Tail 40"
    exit /b 1
)
set "TRY1_NGL=%TRY_NGL%"
set "TRY1_CTX=%TRY_CTX%"
echo Server launch succeeded: http://%SERVER_HOST%:%SERVER_PORT%/
if "%OPEN_BROWSER%"=="1" start "" "http://%SERVER_HOST%:%SERVER_PORT%/"
exit /b 0

:launch_cli
call :find_binaries || exit /b 1
if not defined CLI_EXE (
    echo ERROR: llama-cli.exe not found.
    exit /b 1
)
echo Running:
echo   "%CLI_EXE%" -m "%MODEL_FILE%" -c %TRY1_CTX% -ngl %TRY1_NGL% -p "Hello"
"%CLI_EXE%" -m "%MODEL_FILE%" -c %TRY1_CTX% -ngl %TRY1_NGL% -p "Hello"
exit /b %errorlevel%
@echo off
setlocal EnableExtensions EnableDelayedExpansion

cd /d "%~dp0"

set "BUILD_DIR=build"
set "CMAKE_BUILD_TYPE=Release"
set "CMAKE_CUDA_ARCH=native"
set "FORCE_CUDA_ARCH="
set "CLEAN_BUILD=0"
set "HF_TOKEN="
set "ENABLE_LOGGING=1"
set "LOG_DIR=logs"

call common.bat :start_log setup
call common.bat :banner "Build / Setup"

call common.bat :check_python || exit /b 1
call common.bat :check_hf || exit /b 1
call common.bat :check_vs_x64 || exit /b 1
call common.bat :check_cuda

if defined FORCE_CUDA_ARCH if not "%FORCE_CUDA_ARCH%"=="" set "CMAKE_CUDA_ARCH=%FORCE_CUDA_ARCH%"

if "%CLEAN_BUILD%"=="1" (
    call common.bat :clean_dir "%BUILD_DIR%" || exit /b 1
)

call common.bat :banner "Configuring CMake"
cmake -S . -B "%BUILD_DIR%" -G Ninja ^
  -DGGML_CUDA=ON ^
  -DCMAKE_BUILD_TYPE=%CMAKE_BUILD_TYPE% ^
  -DCMAKE_CUDA_ARCHITECTURES=%CMAKE_CUDA_ARCH%
if errorlevel 1 (
    echo ERROR: CMake configure failed.
    exit /b 1
)

call common.bat :banner "Building llama.cpp"
cmake --build "%BUILD_DIR%" -j
if errorlevel 1 (
    echo ERROR: Build failed.
    exit /b 1
)

call common.bat :ensure_dir "%BUILD_DIR%" >nul 2>&1
> "%BUILD_DIR%\build-info.env" echo BUILT_AT=%DATE% %TIME%
>> "%BUILD_DIR%\build-info.env" echo CUDA_ARCH=%CMAKE_CUDA_ARCH%

call common.bat :find_binaries >nul 2>&1
if defined SERVER_EXE >> "%BUILD_DIR%\build-info.env" echo SERVER_EXE=%SERVER_EXE%
if defined CLI_EXE >> "%BUILD_DIR%\build-info.env" echo CLI_EXE=%CLI_EXE%

echo.
echo ==========================================
echo BUILD COMPLETE
echo ==========================================
exit /b 0
@echo off
setlocal EnableExtensions EnableDelayedExpansion

cd /d "%~dp0"

REM ── Configurable paths ──────────────────────────────────────────────
REM LLAMA_SRC: path to the llama.cpp source tree.
REM Set this to wherever you cloned llama.cpp.
set "LLAMA_SRC=C:\llama.cpp"

set "BUILD_DIR=%LLAMA_SRC%\build"
set "CMAKE_BUILD_TYPE=Release"
set "CMAKE_CUDA_ARCH=native"
set "FORCE_CUDA_ARCH="
set "CLEAN_BUILD=0"
set "HF_TOKEN="
set "ENABLE_LOGGING=1"
set "LOG_DIR=logs"

call common.bat :start_log setup
call common.bat :banner "Build / Setup"

REM ── Verify llama.cpp source ─────────────────────────────────────────
if not exist "%LLAMA_SRC%\CMakeLists.txt" (
    echo ERROR: llama.cpp source not found at %LLAMA_SRC%
    echo.
    echo Either clone it:
    echo   git clone https://github.com/ggml-org/llama.cpp %LLAMA_SRC%
    echo Or edit LLAMA_SRC at the top of setup.bat to point to your copy.
    exit /b 1
)

REM ── Fix git safe directory if needed ────────────────────────────────
git config --global --get-all safe.directory | findstr /i /c:"%LLAMA_SRC%" >nul 2>&1
if errorlevel 1 (
    echo Adding %LLAMA_SRC% to git safe.directory...
    git config --global --add safe.directory "%LLAMA_SRC%"
)

call common.bat :check_python || exit /b 1
call common.bat :check_hf || exit /b 1
call common.bat :check_cuda

REM ── Set up MSVC environment directly in this script ─────────────────
REM call common.bat :check_vs_x64 runs vcvars64 inside common.bat's
REM process context, so env vars (INCLUDE, LIB, PATH) don't propagate
REM back here. We must call vcvars64 directly in setup.bat.
call common.bat :banner "Locating Visual Studio"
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
echo Visual Studio: %VSINSTALL%

call "%VSINSTALL%\VC\Auxiliary\Build\vcvars64.bat" >nul 2>&1
if errorlevel 1 (
    echo ERROR: vcvars64.bat failed.
    exit /b 1
)

set "CL_PATH="
for /f "delims=" %%A in ('where cl 2^>nul') do if not defined CL_PATH set "CL_PATH=%%A"
if not defined CL_PATH (
    echo ERROR: cl.exe not found on PATH after vcvars64.
    exit /b 1
)
echo Using compiler: %CL_PATH%

if defined FORCE_CUDA_ARCH if not "%FORCE_CUDA_ARCH%"=="" set "CMAKE_CUDA_ARCH=%FORCE_CUDA_ARCH%"

if "%CLEAN_BUILD%"=="1" (
    call common.bat :clean_dir "%BUILD_DIR%" || exit /b 1
)

REM ── Clean stale build if INCLUDE paths weren't baked in ─────────────
if exist "%BUILD_DIR%\CMakeCache.txt" (
    findstr /i /c:"Windows Kits" "%BUILD_DIR%\build.ninja" >nul 2>&1
    if errorlevel 1 (
        echo Detected stale build config ^(missing Windows SDK paths^). Cleaning...
        rmdir /s /q "%BUILD_DIR%" >nul 2>&1
    )
)

call common.bat :banner "Configuring CMake"
cmake -S "%LLAMA_SRC%" -B "%BUILD_DIR%" -G Ninja ^
  -DCMAKE_C_COMPILER="%CL_PATH%" ^
  -DCMAKE_CXX_COMPILER="%CL_PATH%" ^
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
echo.
echo   Source:  %LLAMA_SRC%
echo   Build:   %BUILD_DIR%
if defined SERVER_EXE echo   Server:  %SERVER_EXE%
if defined CLI_EXE echo   CLI:     %CLI_EXE%
echo.
exit /b 0
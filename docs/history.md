# Llama Manager Development History

## 2026-04-08: Initial Build Session

### What was built
Ported the Windows-Nvidia batch file architecture (5 files: llama-manager.bat, common.bat, setup.bat, download-model.bat, run-model.bat) to two new platforms:

**Fedora/AMD Vulkan (Windows-AMD/)** — 6 bash scripts:
- common.sh (1530 lines), llama-manager.sh, setup.sh, download-model.sh, run-model.sh, start-referee.sh
- Targets: ASUS ROG Flow Z13 2025 (Ryzen AI MAX+ 395, Radeon 8060S gfx1151, 128GB unified LPDDR5X)
- Backend: llama.cpp with Vulkan (RADV)
- New features: kernel param setup (grubby), unified memory runtime profiles, systemd user service, colored output

**Mac/Apple Silicon (mac/)** — 6 zsh scripts:
- common.zsh (1531 lines), llama-manager.zsh, setup.zsh, download-model.zsh, run-model.zsh, start-referee.zsh
- Targets: MacBook Pro M4 Max/Ultra, 128GB unified
- Backend: MLX (mlx-lm) primary, Ollama fallback
- New features: chip bandwidth detection, LaunchAgent, venv management, benchmark mode, shell aliases

**Windows-Nvidia additions:**
- start-referee.bat — non-interactive CLI launcher with arg parsing (was missing)
- Added to main menu as option 10 "Quick Launch"

### Bugs discovered during live testing

**1. `call common.bat :label` doesn't propagate environment variables back to caller**
- Root cause: batch `call file.bat :label` runs in common.bat's context; variables set there (GPU_NAME, SYS_RAM_MB, SERVER_EXE, etc.) don't survive back to the calling script
- Impact: broke GPU detection, RAM detection, binary discovery, model size detection, runtime profiles, presets, inventory, doctor — basically everything
- Fix: rewrote all Windows-Nvidia scripts to inline logic instead of calling common.bat. Created standalone doctor.bat, presets.bat, inventory.bat

**2. VS Build Tools version conflict**
- User has VS 18 Build Tools (MSVC 14.50) AND VS 2022 Community (MSVC 14.44)
- VS 2022 Community has broken/incomplete install (missing rc.exe, mt.exe)
- cmake auto-detected VS 2022 Community instead of VS 18 Build Tools
- Fix: setup.bat now runs vcvars64 directly (not via common.bat) and passes `-DCMAKE_C_COMPILER="%CL_PATH%"` to cmake

**3. vcvars64 environment not surviving cross-file calls**
- check_vs_x64 in common.bat called vcvars64, but env vars (INCLUDE, LIB, PATH) didn't propagate back to setup.bat
- Fix: inlined the vswhere + vcvars64 logic directly in setup.bat

**4. Git safe directory error**
- C:\llama.cpp owned by BUILTIN\Administrators, user running as LANDSHARK\cjose
- Fix: setup.bat auto-adds safe.directory via `git config --global --add`

**5. Stale cmake build cache**
- C:\llama.cpp\build had a cmake cache from a previous configure without vcvars64 active
- cl.exe was cached but INCLUDE/LIB paths weren't, so builds always failed with missing stdbool.h
- Fix: setup.bat detects stale builds (missing Windows SDK paths in build.ninja) and auto-cleans

**6. `python -m huggingface_hub.cli` broken on Python 3.14**
- Python 3.14 changed module execution; `huggingface_hub.cli` package can't be directly executed
- Fix: switched all download scripts to use `snapshot_download()` Python API directly

**7. `-fa` flag changed in latest llama.cpp**
- Flash attention flag changed from bare `-fa` to `-fa on|off|auto`
- Fix: updated to `-fa on` across all platforms

**8. Speculative HuggingFace repo names were wrong**
- `nvidia/Nemotron-3-Super-120B-A12B-GGUF` doesn't exist → `unsloth/NVIDIA-Nemotron-3-Super-120B-A12B-GGUF`
- `bartowski/Nemotron-3-Nano-30B-A3B-GGUF` doesn't exist → `unsloth/Nemotron-3-Nano-30B-A3B-GGUF`
- MLX repos were also wrong → verified correct names via HuggingFace API
- Fix: verified all 9+ repos against HuggingFace API before committing

**9. Quick Launch kills terminal window**
- `call start-referee.bat` runs server in foreground; Ctrl+C or server exit kills the menu
- Fix: `start "Llama Server" cmd /c "start-referee.bat & pause"` opens server in its own window

**10. setup.bat used relative cmake source path**
- `cmake -S . -B build` tried to build from Windows-Nvidia/ dir, not from C:\llama.cpp
- Fix: added `LLAMA_SRC=C:\llama.cpp` variable, `cmake -S "%LLAMA_SRC%"`, and BUILD_DIR points to `%LLAMA_SRC%\build`

### Key architecture decision
The `call common.bat :label` pattern that the original Windows scripts were built on turned out to be fundamentally broken for variable propagation. The working architecture is:
- **Standalone .bat files** for each feature (setup.bat, download-model.bat, run-model.bat, doctor.bat, presets.bat, inventory.bat, start-referee.bat)
- **Inlined logic** in each script (GPU detection, RAM detection, binary discovery, runtime profiles)
- **common.bat still exists** but is only reliable for internal label-to-label calls within itself, NOT for cross-file variable sharing

**Why:** In bash/zsh, `source common.sh` shares the caller's environment naturally. In batch, `call file.bat :label` does NOT propagate env vars back to the caller.

### User's hardware
- Desktop: Windows 11 Pro, NVIDIA RTX 4070 Super (12GB) + RTX 5070 Ti (16GB) = 28GB total VRAM
- Python 3.14 installed at C:\Python314
- VS 18 Build Tools (MSVC 14.50) + VS 2022 Community (14.44, broken)
- llama.cpp cloned at C:\llama.cpp

### Traveller AI app
- Located at d:\_Repos\Traveller_AI
- React/TypeScript/Vite app on localhost:5173
- Connects to llama-server at localhost:8080 via OpenAI-compatible /v1/chat/completions
- Dual backend: Claude API (cloud) or Local Server (offline)
- Health checks via GET /v1/models every 10 seconds

---
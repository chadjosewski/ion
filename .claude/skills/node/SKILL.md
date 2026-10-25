---
name: node
description: Integrates Node.js runtime for Traveller AI client across all Llama Manager platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Node Skill

Manages Node.js integration for the Traveller AI client within Llama Manager. Handles npm detection across platform-specific paths, dependency installation, and dev server launch for the client app that connects to the OpenAI-compatible inference API at `localhost:8080`.

## Quick Start

- **macOS:** `brew install node` — npm resolves via `/opt/homebrew/bin/npm` or `/usr/local/bin/npm`
- **Linux (Fedora):** `sudo dnf install nodejs npm`
- **Windows:** Install from nodejs.org and make sure its folder (default `C:\Program Files\nodejs\`) is on PATH — `llama-manager.bat` finds npm only through `where npm`
- Traveller AI dev server starts on `http://localhost:5173` via `npm run dev`

## Key Concepts

- **npm path detection:** `do_launch_traveller` in each platform's main menu script (`llama-manager.{zsh,sh,bat}`) handles this — macOS tries PATH first, then `/opt/homebrew/bin/npm` and `/usr/local/bin/npm`; Linux and Windows use PATH only
- **Auto-install:** If `node_modules` is absent in the Traveller AI directory, the macOS and Linux scripts run `npm install` automatically before starting the dev server (Windows does not)
- **Inference dependency:** Traveller AI requires the inference server to be running first (`localhost:8080`); launch order matters
- **Menu integration:** Option 12 (macOS/Linux) or option 11 (Windows) in the TUI triggers Traveller AI launch

## Common Patterns

**Check Node.js availability before launching:**
```bash
# Bash/Zsh — PATH first, then known paths (macOS)
NPM_BIN="$(command -v npm 2>/dev/null)"
if [[ -z "$NPM_BIN" ]]; then
    for candidate in /opt/homebrew/bin/npm /usr/local/bin/npm; do
        if [[ -x "$candidate" ]]; then
            NPM_BIN="$candidate"
            break
        fi
    done
fi
[[ -z "$NPM_BIN" ]] && { log_error "npm not found"; return 1; }
```

**Install dependencies if missing:**
```bash
if [[ ! -d "$TRAVELLER_DIR/node_modules" ]]; then
    log_info "Running npm install..."
    "$NPM_BIN" install --prefix "$TRAVELLER_DIR"
fi
```

**Start the dev server:**
```bash
log_info "Launching Traveller AI on http://localhost:5173"
"$NPM_BIN" run dev --prefix "$TRAVELLER_DIR"
```

**Windows (Batch) — PATH-only detection:**
```batch
where npm >nul 2>&1
if errorlevel 1 (
    echo npm not found. Install Node.js from nodejs.org
    goto :end
)
npm run dev
```
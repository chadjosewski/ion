---
name: tuning-landing-journeys
description: Improves landing page flow, hierarchy, and conversion paths for Llama Manager across macOS, Linux, and Windows platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Tuning-landing-journeys Skill

This skill audits and improves the first-run and onboarding flow in Llama Manager's TUI menus, README files, and setup sequences. It focuses on reducing friction in the path from installation to a running inference server — ensuring menu hierarchy, banner messaging, and option ordering guide users to the correct next action on each platform.

## Quick Start

1. Identify the entry point for the target platform: `mac/llama-manager.zsh`, `Linux-AMD/llama-manager.sh`, or `Windows-Nvidia/llama-manager.bat`
2. Read the banner and menu option list to assess current hierarchy and labeling
3. Check `setup.*`, `doctor.*`, and `run-model.*` for friction points (ambiguous prompts, missing confirmations, unclear error recovery)
4. Review platform `README.md` for alignment with actual menu options
5. Apply targeted edits to improve label clarity, option ordering, and conversion to the "Run Model" action (option 3)

## Key Concepts

- **Primary conversion path:** Setup (1) → Download (2) → Run (3) — all other options are secondary
- **Banner messaging:** The `banner` function in `common.{sh/zsh}` sets tone on every screen; wording here is high-leverage
- **Menu option labels:** Labels must match what the script actually does — mismatches erode trust and stall new users
- **Doctor as gate:** Option 7 (doctor) is the recommended pre-flight before setup; positioning and wording should reflect this
- **Platform parity:** macOS and Linux have 13 options; Windows has 12 — any flow changes must account for numbering differences

## Common Patterns

**Audit menu label clarity:**
```bash
grep -n "echo" mac/llama-manager.zsh | grep -E "^\s*(echo|\[)" 
```

**Check banner text across platforms:**
```bash
grep -A5 "banner" mac/common.zsh Linux-AMD/common.sh
```

**Find ambiguous prompts in setup flow:**
```bash
grep -n "read\|pause_prompt\|log_warn" Linux-AMD/setup.sh
```

**Verify README option numbering matches script:**
```bash
grep -n "option\|Option\|[0-9]\." mac/README.md
grep -n "echo.*[0-9]\." mac/llama-manager.zsh
```

**Locate first-run detection logic (flag files):**
```bash
grep -rn "\-installed\|\-applied" mac/ Linux-AMD/ Windows-Nvidia/
```
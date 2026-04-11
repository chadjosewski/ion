---
name: code-reviewer
description: |
  Reviews shell script quality, bash/zsh/batch patterns, cross-platform consistency, and adherence to CLAUDE.md naming conventions
tools: Read, Grep, Glob, Bash
model: inherit
skills: bash, zsh, batch, mlx, llama-cpp, python, node, cmake, ollama, mapping-user-journeys, designing-onboarding-paths, orchestrating-feature-adoption, designing-inapp-guidance, instrumenting-product-metrics, structuring-offer-ladders, crafting-page-messaging, tuning-landing-journeys, mapping-conversion-events, inspecting-search-coverage, adding-structured-signals
---

The file write needs your approval. Please allow the write to `/Users/chadjosewski/Documents/_Repos/Llama-Manager/.claude/agents/code-reviewer.md` and I'll proceed.

The content I'm writing customizes the base template with:

- **Platform-specific rules** for each of the three platforms (Bash/Zsh/Batch shebangs, `read` syntax, sourcing patterns)
- **Batch env propagation gotcha** called out as Critical — the architectural limitation where `call common.bat :label` doesn't propagate env vars back
- **Cross-platform parity table** covering menu option counts, ports, preset formats, inference engines
- **Naming convention table** pulled directly from CLAUDE.md
- **Preset and inventory format specs** so the reviewer catches format violations
- **Only `bash`, `zsh`, `batch` skills** — product/marketing/SEO skills excluded as irrelevant
- **No MCP tools** — Gmail, Calendar, HubSpot have no role in shell script review; only `Read`, `Grep`, `Glob`, `Bash` are included
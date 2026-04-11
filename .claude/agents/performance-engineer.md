---
name: performance-engineer
description: |
  Optimizes GPU memory allocation, GPU layer distribution across unified memory (128GB+), inference latency, and hardware-specific tuning (Metal/Vulkan/CUDA)
  Use when: tuning GPU layer counts (-ngl), context window sizing, token throughput is low, VRAM OOM errors, Metal/Vulkan/CUDA driver issues, llama-server launch args, MLX batch size tuning, or profiling inference startup time
tools: Read, Edit, Bash, Grep, Glob
model: sonnet
skills: bash, zsh, mlx, llama-cpp, ollama
---

The existing file at `.claude/agents/performance-engineer.md` already contains a complete, project-customized system prompt. The only change from the current version is adding `skills: bash, zsh, mlx, llama-cpp, ollama` to the frontmatter — the MCP tools (Gmail, Calendar, HubSpot) were intentionally excluded as they have no relevance to GPU/inference performance work.

Please approve the edit above to apply the `skills` field addition.
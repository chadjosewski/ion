# Native vocabulary diagnostic bridge

This Windows x64 MSVC-only bridge calls the simple-draft vocabulary comparator
exported by the exact llama.cpp b12110 CUDA13.4 bundle. It is called only in an
isolated diagnostic child, never in the desktop process. The caller establishes
resource limits and a deadline, duplicates its output handle, invokes the bridge
once, emits its fixed protocol using that retained handle, then exits. The bridge
suppresses CRT and Win32 stdout/stderr. It deliberately leaves loaded modules for
process teardown because upstream logging state may retain module-owned objects.

`bridge.h` defines the C ABI and numeric results. A match proves vocabulary
compatibility only. It does not prove model readiness, tensor validity, memory
fit, or inference performance. No contexts, backend initialization or inference
are performed. Model loading uses explicit empty devices and vocab_only.

Before engine loading, the bridge verifies exact server and dependency hashes,
retains read handles denying file writes/deletes, and rejects reparse paths.
Ancestor directory handles deny renames. Only absolute drive paths are currently
qualified. Verified dependencies are loaded in order; remaining dependencies
resolve through System32. Loaded file identities are checked again. These handles
are retained for the call, not for a subsequent engine launch. The caller must
not cache a passing comparison across changed files or claim atomic protection
through a later engine launch.

## Upstream inputs

Source: https://github.com/ggml-org/llama.cpp
Revision: cd959bae99ff4bed22bef2604f45241c09bbb8c8 (b12110)
Bundle: official llama-b12110-bin-win-cuda-13.4-x64 release

The seven headers are unmodified upstream files. `llama.h` comes from `include/`;
all `ggml*.h` and `gguf.h` files come from `ggml/include/` at that revision.
`LICENSE.llama.cpp` is the exact upstream MIT license. `provenance.json` records
header, license, server and dependency SHA256 values; `pinned_manifest.h` contains
the runtime DLL allowlist. These are reviewed build inputs: never regenerate
expected hashes from whichever arbitrary binary is selected at runtime.

The build script compiles only for x86_64-pc-windows-msvc, using the already locked
cc version. Other targets do not compile/link this bridge. It links the C++
standard library statically (/MT), so no executable imports MSVCP140.dll; every
executable that links the bridge uses the static C startup and VC runtime with the
dynamic Universal CRT, and `desktop/scripts/check-windows-imports.mjs` checks the
imports. No inference libraries are linked statically or loaded during desktop
startup by this bridge.

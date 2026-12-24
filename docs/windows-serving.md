# Windows serving foundations

The Windows serving work adds engine qualification, file-based authentication
and discrete-GPU diagnostics. The launcher and installer it was waiting on ship
in each Windows release (see the [README status table](../README.md#status));
native checks still open are in [outstanding native checks](platform-parity.md#outstanding-native-checks).

## Engine selection

The qualified target is llama.cpp **b12110**, using the official Windows CUDA
13.4 engine and runtime archives together. Install them under
`%LOCALAPPDATA%\com.ion-llm.app\engines\llama.cpp\b12110-win-cuda-13.4-x64`.
Check both archive digests against the
[upstream release](https://github.com/ggml-org/llama.cpp/releases/tag/b12110).

Windows resolves an explicit Settings executable first, then the pinned
installation folder, then the highest installed numeric build, absolute PATH
entries, and finally `~/llama.cpp/build/bin`. It does not search ancestor folders
or legacy Linux installations. Doctor reads the actual executable's version and
CUDA devices; a different build produces a warning.

New Windows settings use a 16,384-token context and let a capable engine fit GPU
layers. The 16,384 value is an ion default: a launch policy extension built for surface
version 3 or later may choose another context for one launch while Settings still holds it
(see [ion defaults](settings-and-paths.md#ion-defaults)). Without advertised `--fit` support, unset GPU layers fall back to 999.
Existing settings and presets retain their selected values. Configurable paths
and the Roaming bootstrap are preserved; see [settings and paths](settings-and-paths.md).

## Engine authentication

Default Windows launches use the absolute path of
`%LOCALAPPDATA%\com.ion-llm.app\engine.key`. ion creates a cryptographically random
256-bit key with a protected current-user-only ACL before writing its contents.
It validates an existing file and refuses malformed or insecure credentials
without silently replacing them. The key is separate from the Hugging Face
download token and is never returned by an IPC command.

Explicit key arguments remain an advanced override. Doctor warns about literal
keys and custom key-file overrides it has not validated. Prefer a protected
absolute key-file path; literal values are visible in process command lines.
Ambiguous argument syntax keeps ion's default authentication injection.

Clients must supply the engine key as a bearer credential. `/health` is public.
Across platforms, a 401 or 403 from `/v1/models` means the server is running with
an unknown model; it must not appear stopped merely because authentication is
required. Status probes do not follow redirects.

Before sending the key, Windows status probes verify the connected peer's
process identity and recheck the managed server generation. The request uses
that same socket; it cannot reconnect with the credential to a replacement
listener. Public probes never carry the key.

**Open chat** opens llama.cpp's browser interface. A browser origin with no saved
engine API key shows an authentication prompt; click **Copy API key** in Home's
server panel and paste the key into that prompt.
This is separate from the Hugging Face token. The upstream browser interface
stores the submitted key in that browser origin's local storage. ion does not
place the key in a URL or automatically populate browser authentication.

## GPU and storage reporting

Home shows no pre-load memory estimate of its own, so no estimate can
contradict a launch check. Without a launch policy provider, the server panel shows
the model's own context length; with one, the context a launch would use comes
from the check's launch record, and whether the model fits is the check's
answer. The earlier context summary, with its warning that CPU offload is
likely when model files are at least as large as the known discrete-GPU
capacity, is no longer shown.

Home's server panel retains, while ion's server runs, the current managed engine's reported GPU-layer count,
last measured output-token rate and cancellation count separately from the
500-line console. Prompt-processing speed is not generation speed. Clearing the
console preserves those measurements; replacing/stopping the engine or reloading
the view clears them. Unsupported log formats remain unknown. Log events carry
the owning server generation, and late output cannot update a replacement engine.
This summary is presently available for llama.cpp; MLX output is not parsed as
llama.cpp data.

A client can cancel a healthy, slowly generating model when its own timeout
expires. The cancellation notice identifies that possibility without claiming a
specific client action or engine failure. Changing llama-server's timeout does
not override a shorter timeout in an external client. Diagnose actual offload and
latency before changing settings; additional waiting does not improve throughput.

Windows uses a hidden, bounded `nvidia-smi` probe, caching results for 60 seconds
and refreshing them for each Doctor run. The status bar's hardware line lists each CUDA
GPU's free and total memory, separately from system RAM. Unknown capacity stays unknown. If the NVIDIA
probe fails, a bounded CIM query supplies adapter names without treating its
32-bit `AdapterRAM` property as usable VRAM.

Doctor checks the NVIDIA driver, each GPU's compute capability and memory,
engine CUDA devices and authentication configuration. Windows download admission
uses the destination volume's caller-available space, including quotas, UNC and
verbatim paths. An unverified space query refuses the download before creating
its target file.

## Verification checkpoints — November 2026

The November 6, 2026 Windows suite passed 210 tests; Linux's offline library
suite passed 193. The Windows native and frontend builds passed. That
build's live desktop view listed both discrete CUDA GPUs and the authenticated model alias;
Doctor reports all 11 checks passing with the pinned build and protected key,
and warns when the older engine is selected.

Llama 3.1 8B Q4_K_M served on CUDA0 with all 33 layers offloaded and a 16,384-token
context. Both automatic key-file injection and an explicit canonical key-file
argument were checked: unauthenticated model requests returned 401, authenticated
requests returned 200, and the configured alias was advertised. Measured normal
Stop released the engine, listener and model GPU memory.

Qwen3-30B-A3B Q4_K_M served across both GPUs using default fit and a split weighted
by measured free memory. Both runs offloaded all 49 layers, retained the explicit
16,384-token context, answered a completion and exceeded the required 512 MiB
display-GPU reserve. Short completion timings were recorded for acceptance;
they are not sustained performance benchmarks. Host buffers still exist despite
complete layer offload. This verifies the observed desktop workload, not automatic
protection against future VRAM pressure.

The 8B and default-Qwen Stop measurements met the 60-second sampling requirement.
The weighted comparison exceeded that window by about one second and is not used
for that timing requirement. WSL2 endpoint access remains pending the environment
networking work. At that point, launcher, release-console, installer and final
cross-platform merge acceptance remained outstanding. ion was left open with
the server stopped; Doctor then passed 10 checks with only the expected stopped-endpoint warning.

The subsequent Core wrap-up passed 227 Windows tests and 209 Linux tests
against 130 on the frozen Linux baseline. The installed NSIS launcher served
both models with authentication and released its engine and GPU allocation
after forced launcher exit; full sample windows were 9.650 and 26.770 seconds.
Silent unelevated install/uninstall/reinstall preserved configuration and engine
data. This does not replace native UI Stop/close, task sign-in or macOS checks;
see [Windows autostart and installation](windows-autostart.md) for what
followed and [outstanding native checks](platform-parity.md#outstanding-native-checks) for the checks still open.

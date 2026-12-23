# P5-04 smoke test: Windows clean PC

Template; fill a copy outside the repository (see [README](README.md)).
Install on a Windows 11 PC that has never had developer tools: a fresh
virtual machine, a fresh PC, or Windows Sandbox. No Visual Studio, no Build
Tools and no Visual C++ redistributable may be installed. The workstation
does not qualify: it has the MSVC tools and the VC++ runtime. This run shows
that ion starts, and its uninstaller's sign-in task check runs, with only what
the installer brings. It fills the qualification row "Windows, clean PC".

| Field | Value |
| --- | --- |
| ion version and tag | |
| Release run URL | |
| Tester, date (UTC) | |
| Machine (VM, PC or Windows Sandbox), Windows edition and build | |
| Account type | |

Result: **pass / fail / invalid** (circle one). If the first row finds a VC++ runtime or
developer tools, the run is invalid, not a fail: write here what was found,
stop, and repeat the run on a clean machine. The qualification row stays empty
until a clean run is done.

| Window | Do | Expect | Seen |
| --- | --- | --- | --- |
| PowerShell | `Test-Path "$env:windir\System32\msvcp140.dll"`; `Test-Path 'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64'`; `Test-Path "${env:ProgramFiles(x86)}\Microsoft Visual Studio"` | `False` three times | |
| PowerShell | Download the installer and `SHA256SUMS.txt` from the draft; run the check in [docs/install.md](../../install.md#before-you-start) | `<file>: OK`; first 12 characters of the digest on that file's `SHA256SUMS.txt` line: ______ | |
| File Explorer | Run the installer; at SmartScreen choose **More info**, **Run anyway** | No elevation prompt; the installer finishes | |
| Start menu | Start ion | ion's window opens on Home; no message that `MSVCP140.dll` or another DLL was not found | |
| ion | Open **Doctor** | The page opens; rows for a missing NVIDIA GPU or engine may fail: list them | |
| ion | Quit ion | ion's process ends | |
| Settings → Apps → Installed apps | Uninstall ion | It finishes with no error about the sign-in task and no missing-DLL message | |
| PowerShell | `Test-Path "$env:LOCALAPPDATA\ion\ion-llm.exe"` | `False` | |

## Notes

______

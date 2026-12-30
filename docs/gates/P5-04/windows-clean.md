# P5-04 smoke test: Windows clean PC

Template; fill a copy outside the repository (see [README](README.md)).
Use a Windows 11 PC, real or virtual, that has never had ion or developer tools:
no Visual Studio, no Build Tools and no Visual C++ redistributable. Microsoft
Defender must be on with its normal settings. The workstation does not qualify:
it has the MSVC tools and the VC++ runtime. Windows Sandbox does not count
either: this run needs Defender at work and a sign-out and sign-in.

The run answers two questions, and fills the qualification row "Windows, clean
PC" only when both parts pass:

- Part 2: does ion start, and does its uninstaller's sign-in task check run, with
  only what the installer brings?
- Part 3: does Microsoft Defender leave ion alone when it is installed new, and
  when it is updated with auto-start on?

| Field | Value |
| --- | --- |
| ion version and tag | |
| Release run URL | |
| Previous release used in part 3 (the newest published one with a Windows installer) | |
| Tester, date (UTC) | |
| Machine (PC or VM), Windows edition and build | |
| GPU, or none | |
| Account type | |

Result: **pass / fail / invalid** (circle one). If part 1 finds a VC++ runtime,
developer tools, an earlier ion or Defender not at its normal settings, the run is
invalid, not a fail: write here what was found, stop, and repeat the run on a
clean machine. The qualification row stays empty until a clean run is done.

**Defender.** Change no Defender setting, add no exception and restore nothing
from quarantine. An alert about ion, its installer, its sign-in task or its engine
at any point in parts 2 and 3 **fails the row**, also when ion still works
afterwards. Stop there, record the alert's name and time, and do not repeat the run
until it is quiet. No alert is what this row asks for; it does not prove that there
will never be one.

This command reads Defender's history (it changes nothing and needs no
administrator). `$since` is the time noted in part 1; an empty answer means no
alert:

```powershell
$since = [datetime]'<yyyy-MM-dd HH:mm>'
Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-Windows Defender/Operational'; Id = 1006, 1007, 1008, 1015, 1116, 1117, 1118, 1119, 1121; StartTime = $since } -ErrorAction SilentlyContinue | Format-List TimeCreated, Id, Message
```

## 1. The machine

| Window | Do | Expect | Seen |
| --- | --- | --- | --- |
| PowerShell | `Test-Path "$env:windir\System32\msvcp140.dll"`; `Test-Path 'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64'`; `Test-Path "${env:ProgramFiles(x86)}\Microsoft Visual Studio"`; `Test-Path "$env:LOCALAPPDATA\com.ion-llm.app"` | `False` four times | |
| Windows Security → Virus & threat protection → Protection updates | **Check for updates** | Defender's definitions are current; version: ______ | |
| PowerShell | `Get-MpComputerStatus \| Format-List AMRunningMode, RealTimeProtectionEnabled, BehaviorMonitorEnabled, IoavProtectionEnabled, SmartAppControlState` | `Normal`, `True` three times; Smart App Control `Off` or `Eval` (`On` blocks every unsigned installer, so it makes the run invalid) | |
| PowerShell | `Get-MpPreference \| Format-List MAPSReporting, SubmitSamplesConsent` | `2` and `1`, as Windows sets them: cloud protection on, safe samples sent | |
| Windows Security → Virus & threat protection → Manage settings → Exclusions | Look, change nothing | No exclusion | |
| PowerShell | `Get-Date -Format 'yyyy-MM-dd HH:mm'` | The time for `$since`: ______ | |
| VM only | Take a checkpoint | Name: ______ | |

## 2. The new version, installed new

| Window | Do | Expect | Seen |
| --- | --- | --- | --- |
| Browser, PowerShell | Download the installer and `SHA256SUMS.txt` from the draft with the browser, so that Windows marks them as downloaded; run the check in [docs/install.md](../../install.md#before-you-start) | `<file>: OK`; first 12 characters of the digest on that file's `SHA256SUMS.txt` line: ______ | |
| File Explorer | Run the installer; at SmartScreen choose **More info**, **Run anyway** | No elevation prompt; the installer finishes | |
| Start menu | Start ion | ion's window opens on Home; no message that `MSVCP140.dll` or another DLL was not found | |
| ion | Open **Doctor** | The page opens; rows for a missing NVIDIA GPU or engine may fail: list them | |
| ion | Leave ion open for 15 minutes, quit it, then start it once more from the Start menu | It opens again | |
| PowerShell | Read Defender's history with the command above | No alert | |
| ion | Quit ion | ion's process ends | |
| Settings → Apps → Installed apps | Uninstall ion | It finishes with no error about the sign-in task and no missing-DLL message | |
| PowerShell | `Test-Path "$env:LOCALAPPDATA\ion\ion-llm.exe"` | `False` | |

## 3. The update, with auto-start on

In a VM, first go back to the checkpoint and check for Defender updates again. On a
PC, go on after part 2. The engine needs the VC++ runtime, so it is installed now;
part 2 has already shown that ion does without it.

Without an NVIDIA GPU the server runs on the processor, which is slow but enough
here. If it does not start there for a reason other than Defender, part 3 is
invalid, not a fail: note the error and repeat part 3 on a PC with an NVIDIA GPU.

| Window | Do | Expect | Seen |
| --- | --- | --- | --- |
| Windows | Set up the engine as [docs/install.md](../../install.md#engine) says, with the Visual C++ runtime. Without an NVIDIA GPU, extract `llama-b12110-bin-win-cpu-x64.zip` from the same llama.cpp release into `%LOCALAPPDATA%\com.ion-llm.app\engines\llama.cpp\b12110-win-cpu-x64` instead | `llama-server.exe` is directly in that folder; archive used: ______ | |
| Browser, File Explorer | Download the **previous** release's installer with the browser, check it as above, run it, start ion | Settings shows the previous version: ______ | |
| ion | **+ Download** a small model, select it, **Save as preset…**, set the preset as the auto-start default, **Start server**, then **Stop** | The server reached the running state; model: ______ | |
| ion | **Settings → Auto-start on login → Install**, then quit ion | `Installed. It starts at your next sign-in.` | |
| Windows | Sign out and in; after a minute, in PowerShell, `curl.exe -s http://127.0.0.1:8080/health` | `{"status":"ok"}` | |
| PowerShell | Read Defender's history | No alert before the update | |
| Browser, PowerShell | Download the new installer and `SHA256SUMS.txt` from the draft with the browser; check them | `<file>: OK`, the same digest as in part 2 | |
| File Explorer | Run the new installer over the old version. Keep the choice it preselects (uninstall first); choose **OK** if it says that ion is running; leave the box about application data empty; let it start ion | No elevation prompt; it finishes; Settings shows the new version | |
| ion | Open **Settings → Auto-start on login** | Auto-start is still installed, for the same preset | |
| Windows | Leave the PC alone for 15 minutes with ion open, then quit ion | ion did not close by itself | |
| Windows | Sign out and in; after a minute the `/health` request again | `{"status":"ok"}` | |
| Start menu | Start ion, wait 5 minutes, quit it | ion opens | |
| PowerShell | `Test-Path "$env:LOCALAPPDATA\ion\ion-llm.exe"`; `schtasks /query /tn "ion Server ($env:USERNAME)"` | `True`; the task is listed | |
| PowerShell, Windows Security → Protection history | Read Defender's history with the command above, and look at the page | No alert about ion since part 1. **Any alert fails the row** | |

## Notes

______

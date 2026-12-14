#requires -Version 5.1
<#
.SYNOPSIS
SDD-01 MS-1: isolated, unelevated Task Scheduler registration/restart/tree-stop probe.
.DESCRIPTION
No task is created without -Execute. Run in a 64-bit, medium-integrity interactive
session. This does not install Herd, start an engine, use a GPU, or test sign-in.
With -Execute, -EvidenceDirectory must explicitly name a private evidence location:
records include the current account SID and group membership. Evidence is retained
in a unique subdirectory; only run-owned tasks/processes are removed.
Exit 0: observations completed and clean; 1: an observed limitation;
2: preflight/probe/cleanup failed. A limitation is evidence, not a product waiver.
.EXAMPLE
& .\tools\windows\task-scheduler-spike.ps1 -Execute -EvidenceDirectory D:\_Repos\_AIA\docs\gates\P1-02
.NOTES
XML settings: SDD-01 C-6. The probe additionally expires its logon trigger after
10 minutes; helper processes self-exit after 120 seconds. The production task
name and existing Herd state are never used. Raw native stdout/stderr are saved.
References:
https://learn.microsoft.com/windows/win32/taskschd/security-contexts-for-running-tasks
https://learn.microsoft.com/windows/win32/taskschd/taskschedulerschema-restarttype-complextype
https://learn.microsoft.com/windows-server/administration/windows-commands/schtasks-end
#>
[CmdletBinding()]
param(
    [switch]$Execute,
    [string]$EvidenceDirectory = '',
    [ValidateRange(75, 120)][int]$RestartWaitSeconds = 95,
    [ValidateSet(6, 7, 23)][int]$RestartExitCode = 23
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $Execute) {
    Write-Output 'Not executed. Pass -Execute in an unelevated interactive session to run the bounded probe.'
    return
}
if ([string]::IsNullOrWhiteSpace($EvidenceDirectory)) {
    throw 'Pass -EvidenceDirectory explicitly with a private evidence location. No files or tasks have been created.'
}

$RunId = [Guid]::NewGuid().ToString('N')
$RunStarted = [DateTime]::UtcNow
$EvidenceRoot = [IO.Path]::GetFullPath($EvidenceDirectory)
$OutputDirectory = Join-Path $EvidenceRoot ('task-scheduler-spike-' + $RunStarted.ToString('yyyyMMddTHHmmssZ') + '-' + $RunId)
[void][IO.Directory]::CreateDirectory($OutputDirectory)
$MarkerDirectory = Join-Path $OutputDirectory 'processes'
[void][IO.Directory]::CreateDirectory($MarkerDirectory)
$Utf8 = [Text.UTF8Encoding]::new($false)
$Utf16LeBom = [Text.UnicodeEncoding]::new($false, $true)
$OwnedTasks = [Collections.Generic.List[object]]::new()
$Commands = [Collections.Generic.List[object]]::new()
$CleanupErrors = [Collections.Generic.List[string]]::new()
$CleanupProcesses = [Collections.Generic.List[object]]::new()
$SchedulerFolder = $null
$CurrentSid = $null
$PowerShellPath = $null
$PayloadPath = Join-Path $OutputDirectory 'probe-payload.ps1'
$Result = [ordered]@{
    schema_version = 1; run_id = $RunId; started_at_utc = $RunStarted.ToString('o')
    evidence_directory = $OutputDirectory; status = 'running'; exit_code = 2
    preflight = $null; registration = @(); restart = $null; tree_end = $null
    commands = @(); cleanup = $null; error = $null
    limitations = @('Manual /run does not prove sign-in delivery or a windowless Herd launcher.',
        'The helper has no Windows Job Object; Herd job containment needs its separate MS-1 test.',
        'Only UTF-16LE with BOM and current-user SID are attempted; no claim about untested encodings/account forms.')
}

function Write-JsonFile([string]$Path, $Value) {
    [IO.File]::WriteAllText($Path, ($Value | ConvertTo-Json -Depth 12) + [Environment]::NewLine, $Utf8)
}

function Quote-Argument([string]$Value) {
    # Windows argv quoting, including embedded quotes and trailing backslashes.
    return '"' + (($Value -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"'
}

function Invoke-Native([string]$Stage, [string]$Executable, [string[]]$Arguments) {
    $prefix = Join-Path $OutputDirectory ('{0:D2}-{1}' -f $Commands.Count, $Stage)
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $Executable
    $info.Arguments = (($Arguments | ForEach-Object { Quote-Argument $_ }) -join ' ')
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $info
    $stdout = [IO.MemoryStream]::new()
    $stderr = [IO.MemoryStream]::new()
    try {
        if (-not $process.Start()) { throw "Could not start $Stage" }
        $outCopy = $process.StandardOutput.BaseStream.CopyToAsync($stdout)
        $errCopy = $process.StandardError.BaseStream.CopyToAsync($stderr)
        if (-not $process.WaitForExit(20000)) {
            $process.Kill() # Exact Process instance started above, never a name/PID search.
            [void]$process.WaitForExit(3000)
            throw "$Stage exceeded its 20-second command deadline."
        }
        if (-not $outCopy.Wait(3000) -or -not $errCopy.Wait(3000)) { throw "$Stage output capture timed out." }
        $entry = [pscustomobject]@{
            stage = $Stage; executable = $Executable; arguments = $Arguments
            at_utc = [DateTime]::UtcNow.ToString('o'); exit_code = $process.ExitCode
            stdout_file = $prefix + '.stdout.bin'; stderr_file = $prefix + '.stderr.bin'
        }
        $Commands.Add($entry)
        Write-Host ("{0}: exit {1}" -f $Stage, $process.ExitCode)
        return $entry
    }
    finally {
        [IO.File]::WriteAllBytes($prefix + '.stdout.bin', $stdout.ToArray())
        [IO.File]::WriteAllBytes($prefix + '.stderr.bin', $stderr.ToArray())
        $stdout.Dispose(); $stderr.Dispose(); $process.Dispose()
    }
}

function Find-Task([string]$Name) {
    try { return $SchedulerFolder.GetTask($Name) }
    catch {
        if ($_.Exception.GetBaseException().HResult -eq -2147024894) { return $null } # ERROR_FILE_NOT_FOUND
        throw
    }
}

function Read-TaskXml($Task) {
    $xml = [Xml.XmlDocument]::new()
    $xml.XmlResolver = $null
    $xml.LoadXml($Task.Xml)
    return ,$xml
}

function Xml-Value($Xml, [string]$LocalPath) {
    $manager = [Xml.XmlNamespaceManager]::new($Xml.NameTable)
    $manager.AddNamespace('t', 'http://schemas.microsoft.com/windows/2004/02/mit/task')
    $node = $Xml.SelectSingleNode($LocalPath, $manager)
    if ($null -eq $node) { throw "Missing task XML field: $LocalPath" }
    return $node.InnerText
}

function Resolve-UserSid([string]$UserId) {
    if ($UserId -match '^S-1-') { return $UserId }
    return ([Security.Principal.NTAccount]::new($UserId)).Translate([Security.Principal.SecurityIdentifier]).Value
}

function Assert-TaskOwnership($Definition, $Task) {
    $xml = Read-TaskXml $Task
    if ((Xml-Value $xml '/t:Task/t:RegistrationInfo/t:Description') -ne $Definition.marker -or
        (Xml-Value $xml '/t:Task/t:Actions/t:Exec/t:Command') -ne $PowerShellPath -or
        (Xml-Value $xml '/t:Task/t:Actions/t:Exec/t:Arguments') -ne $Definition.arguments -or
        (Resolve-UserSid (Xml-Value $xml '/t:Task/t:Principals/t:Principal/t:UserId')) -ne $CurrentSid -or
        (Resolve-UserSid (Xml-Value $xml '/t:Task/t:Triggers/t:LogonTrigger/t:UserId')) -ne $CurrentSid) {
        throw "Ownership verification failed for $($Definition.name); refusing to modify it."
    }
    return ,$xml
}

function New-ProbeTask([string]$Mode) {
    $name = 'Herd MS1 Spike (' + $RunId + ') ' + $Mode
    if ($null -ne (Find-Task $name)) { throw "Task already exists; refusing to replace $name" }
    $arguments = (@('-NoLogo', '-NoProfile', '-NonInteractive', '-WindowStyle', 'Hidden',
        '-ExecutionPolicy', 'Bypass', '-File', $PayloadPath, '-Mode', $Mode,
        '-OutputRoot', $MarkerDirectory, '-RunId', $RunId,
        '-PlannedExit', [string]$RestartExitCode) | ForEach-Object { Quote-Argument $_ }) -join ' '
    $marker = 'ion-llm-ms1-spike:' + $RunId + ':' + $Mode + ':' + $CurrentSid
    $definition = [pscustomobject]@{ name = $name; mode = $Mode; marker = $marker; arguments = $arguments }
    $OwnedTasks.Add($definition) # Also inspect cleanup after an ambiguous /create result.
    $expiry = $RunStarted.AddMinutes(10).ToString('yyyy-MM-ddTHH:mm:ssZ')
    $escape = { param($s) [Security.SecurityElement]::Escape([string]$s) }
    $xml = @"
<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>$(& $escape $marker)</Description></RegistrationInfo>
  <Triggers><LogonTrigger><EndBoundary>$expiry</EndBoundary><Enabled>true</Enabled><UserId>$CurrentSid</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>$CurrentSid</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowHardTerminate>true</AllowHardTerminate><Enabled>true</Enabled><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure></Settings>
  <Actions Context="Author"><Exec><Command>$(& $escape $PowerShellPath)</Command><Arguments>$(& $escape $arguments)</Arguments><WorkingDirectory>$(& $escape $OutputDirectory)</WorkingDirectory></Exec></Actions>
</Task>
"@
    $xmlPath = Join-Path $OutputDirectory ($Mode + '-input.xml')
    [IO.File]::WriteAllText($xmlPath, $xml, $Utf16LeBom)
    $created = Invoke-Native ($Mode + '-create') $SchtasksPath @('/create', '/xml', $xmlPath, '/tn', $name)
    if ($created.exit_code -ne 0) { throw "Task registration failed: $name (exit $($created.exit_code)); see raw evidence." }
    $query = Invoke-Native ($Mode + '-query') $SchtasksPath @('/query', '/tn', $name, '/xml')
    if ($query.exit_code -ne 0) { throw "Could not export registered task: $name" }
    $task = Find-Task $name
    $export = Assert-TaskOwnership $definition $task
    [IO.File]::WriteAllText((Join-Path $OutputDirectory ($Mode + '-com-export.xml')), $task.Xml, $Utf16LeBom)
    $raw = [IO.File]::ReadAllBytes($query.stdout_file)
    $Result.registration += [ordered]@{
        task = $name; input_encoding = 'UTF-16LE with BOM'; submitted_user_id = $CurrentSid
        trigger_user_id = (Xml-Value $export '/t:Task/t:Triggers/t:LogonTrigger/t:UserId')
        principal_user_id = (Xml-Value $export '/t:Task/t:Principals/t:Principal/t:UserId')
        query_raw_first_bytes_hex = ([BitConverter]::ToString($raw, 0, [Math]::Min(12, $raw.Length)))
        query_raw_file = $query.stdout_file; note = 'COM export is a separate Unicode string, not proof of native stdout encoding.'
    }
    return $definition
}

function Get-Markers([string]$Role) {
    foreach ($file in Get-ChildItem -LiteralPath $MarkerDirectory -Filter '*.json' -File) {
        $item = [IO.File]::ReadAllText($file.FullName) | ConvertFrom-Json
        if ($item.run_id -ne $RunId -or $item.user_sid -ne $CurrentSid) { throw 'Invalid process evidence identity.' }
        if (-not $Role -or $item.role -eq $Role) { $item }
    }
}

function Test-RecordedProcess($Marker) {
    $process = $null
    try {
        $process = [Diagnostics.Process]::GetProcessById([int]$Marker.process_id)
        $null = $process.Handle # Hold this process instance against PID reuse.
        return $process.StartTime.ToUniversalTime().Ticks.ToString() -eq $Marker.start_time_utc_ticks
    }
    catch [ArgumentException] { return $false }
    finally { if ($null -ne $process) { $process.Dispose() } }
}

try {
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT -or -not [Environment]::Is64BitProcess) {
        throw 'Use 64-bit Windows PowerShell in an interactive Windows session.'
    }
    $systemDirectory = [Environment]::GetFolderPath([Environment+SpecialFolder]::System)
    $SchtasksPath = Join-Path $systemDirectory 'schtasks.exe'
    $PowerShellPath = Join-Path $systemDirectory 'WindowsPowerShell\v1.0\powershell.exe'
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $CurrentSid = $identity.User.Value
    $admin = ([Security.Principal.WindowsPrincipal]::new($identity)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    $groups = Invoke-Native 'identity-groups' (Join-Path $systemDirectory 'whoami.exe') @('/groups', '/fo', 'csv', '/nh')
    if ($groups.exit_code -ne 0) { throw 'Could not establish process integrity.' }
    $groupText = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($groups.stdout_file))
    $integrityMatches = @([regex]::Matches($groupText, 'S-1-16-\d+'))
    $integritySid = if ($integrityMatches.Count -eq 1) { $integrityMatches[0].Value } else { 'unknown' }
    $Result.preflight = [ordered]@{
        user_sid = $CurrentSid; account_name = $identity.Name; integrity_sid = $integritySid
        administrator_enabled = $admin; process_64_bit = [Environment]::Is64BitProcess
        powershell_version = $PSVersionTable.PSVersion.ToString(); system_directory = $systemDirectory
    }
    Write-JsonFile (Join-Path $OutputDirectory 'preflight.json') $Result.preflight
    if ($admin -or $integritySid -ne 'S-1-16-8192') { throw 'Refusing execution: this probe requires a medium-integrity, unelevated token (S-1-16-8192).' }
    $scheduler = New-Object -ComObject 'Schedule.Service'
    $scheduler.Connect()
    $SchedulerFolder = $scheduler.GetFolder('\')

    # One self-contained helper; it starts only itself and never touches Herd.
    $payload = @'
param([ValidateSet('restart','parent','child','grandchild')][string]$Mode, [string]$OutputRoot, [string]$RunId, [ValidateSet(6, 7, 23)][int]$PlannedExit = 23)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
function Quote([string]$s) { '"' + (($s -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"' }
$me = [Diagnostics.Process]::GetCurrentProcess()
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$attempt = if ($Mode -eq 'restart') { @(Get-ChildItem -LiteralPath $OutputRoot -Filter 'restart-*.json' -File).Count + 1 } else { 1 }
$record = [ordered]@{
    run_id = $RunId; role = $Mode; process_id = $PID; user_sid = $identity.User.Value
    start_time_utc_ticks = $me.StartTime.ToUniversalTime().Ticks.ToString()
    started_at_utc = [DateTime]::UtcNow.ToString('o'); attempt = $attempt
    administrator_enabled = ([Security.Principal.WindowsPrincipal]::new($identity)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    planned_exit_code = $(if ($Mode -eq 'restart' -and $attempt -eq 1) { $PlannedExit } else { 0 })
}
$path = Join-Path $OutputRoot ($Mode + '-' + $PID + '.json')
[IO.File]::WriteAllText($path + '.tmp', ($record | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
[IO.File]::Move($path + '.tmp', $path)
if ($Mode -eq 'restart') { exit $record.planned_exit_code }
if ($Mode -in @('parent', 'child')) {
    $next = if ($Mode -eq 'parent') { 'child' } else { 'grandchild' }
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = Join-Path ([Environment]::GetFolderPath([Environment+SpecialFolder]::System)) 'WindowsPowerShell\v1.0\powershell.exe'
    $info.Arguments = (@('-NoLogo','-NoProfile','-NonInteractive','-WindowStyle','Hidden','-ExecutionPolicy','Bypass','-File',$PSCommandPath,'-Mode',$next,'-OutputRoot',$OutputRoot,'-RunId',$RunId) | ForEach-Object { Quote $_ }) -join ' '
    $info.UseShellExecute = $false; $info.CreateNoWindow = $true
    $childProcess = [Diagnostics.Process]::Start($info)
    $childProcess.Dispose()
}
$deadline = [Diagnostics.Stopwatch]::StartNew()
while ($deadline.Elapsed.TotalSeconds -lt 120) { Start-Sleep -Milliseconds 250 }
exit 0
'@
    [IO.File]::WriteAllText($PayloadPath, $payload, $Utf8)

    Write-Host 'Checking nonzero exit and one-minute restart (bounded observation).'
    $restart = New-ProbeTask 'restart'
    $run = Invoke-Native 'restart-run' $SchtasksPath @('/run', '/tn', $restart.name)
    if ($run.exit_code -ne 0) { throw 'Could not start the restart probe.' }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $sawPlannedExit = $false
    do {
        $registered = Find-Task $restart.name
        if ([int64]$registered.LastTaskResult -eq $RestartExitCode) { $sawPlannedExit = $true }
        $attempts = @(Get-Markers 'restart')
        if ($attempts.Count -ge 2 -and [int]$registered.State -ne 4) { break }
        Start-Sleep -Milliseconds 250
    } while ($watch.Elapsed.TotalSeconds -lt $RestartWaitSeconds)
    $Result.restart = [ordered]@{
        observation_deadline_seconds = $RestartWaitSeconds; elapsed_seconds = [Math]::Round($watch.Elapsed.TotalSeconds, 2)
        first_planned_exit_observed = $sawPlannedExit; attempts = $attempts.Count
        restart_observed = ($attempts.Count -ge 2); last_task_result = [int64]$registered.LastTaskResult
        final_state = [int]$registered.State; markers = $attempts
    }
    if ($attempts.Count -eq 0) { throw 'Task /run succeeded but no restart payload executed within the deadline.' }

    Write-Host 'Checking /end against an owned parent, child and grandchild.'
    $tree = New-ProbeTask 'parent'
    $run = Invoke-Native 'tree-run' $SchtasksPath @('/run', '/tn', $tree.name)
    if ($run.exit_code -ne 0) { throw 'Could not start the process-tree probe.' }
    $watch.Restart()
    do {
        $treeMarkers = @(Get-Markers '' | Where-Object { $_.role -in @('parent', 'child', 'grandchild') })
        if (@($treeMarkers | ForEach-Object { $_.role } | Select-Object -Unique).Count -eq 3) { break }
        Start-Sleep -Milliseconds 250
    } while ($watch.Elapsed.TotalSeconds -lt 15)
    if ($treeMarkers.Count -ne 3) { throw 'The complete three-process tree was not observed within 15 seconds.' }
    foreach ($item in $treeMarkers) {
        if (-not (Test-RecordedProcess $item)) { throw 'A tree process exited before the /end observation.' }
    }
    $null = Assert-TaskOwnership $tree (Find-Task $tree.name)
    $end = Invoke-Native 'tree-end' $SchtasksPath @('/end', '/tn', $tree.name)
    $watch.Restart()
    do {
        $survivors = @($treeMarkers | Where-Object { Test-RecordedProcess $_ })
        if ($survivors.Count -eq 0) { break }
        Start-Sleep -Milliseconds 250
    } while ($watch.Elapsed.TotalSeconds -lt 5)
    $Result.tree_end = [ordered]@{
        end_exit_code = $end.exit_code; observation_deadline_seconds = 5; markers = $treeMarkers
        survivors_before_cleanup = $survivors; whole_tree_ended = ($end.exit_code -eq 0 -and $survivors.Count -eq 0)
        note = 'Recorded before any fallback process cleanup; helper processes do not use a Job Object.'
    }
    $allMarkers = @(Get-Markers '')
    if (@($allMarkers | Where-Object { $_.administrator_enabled }).Count -gt 0) { throw 'A task payload unexpectedly ran with administrator membership enabled.' }
    $complete = $Result.restart.restart_observed -and $sawPlannedExit -and ($Result.restart.last_task_result -eq 0) -and $Result.tree_end.whole_tree_ended
    $Result.status = if ($complete) { 'completed' } else { 'completed_with_limitations' }
    $Result.exit_code = if ($complete) { 0 } else { 1 }
}
catch {
    $Result.status = 'error'
    $Result.error = $_.Exception.Message
    $Result['error_location'] = $_.InvocationInfo.PositionMessage
    $Result.exit_code = 2
    Write-Warning $Result.error
}
finally {
    foreach ($definition in $OwnedTasks) {
        try {
            $task = Find-Task $definition.name
            if ($null -ne $task) {
                $null = Assert-TaskOwnership $definition $task
                $disabled = Invoke-Native ($definition.mode + '-disable') $SchtasksPath @('/change', '/tn', $definition.name, '/disable')
                if ($disabled.exit_code -ne 0) { throw "Could not disable $($definition.name)." }
                $null = Invoke-Native ($definition.mode + '-cleanup-end') $SchtasksPath @('/end', '/tn', $definition.name)
                $deleted = Invoke-Native ($definition.mode + '-delete') $SchtasksPath @('/delete', '/tn', $definition.name, '/f')
                if ($deleted.exit_code -ne 0) { throw "Could not delete $($definition.name)." }
            }
            $absent = Invoke-Native ($definition.mode + '-verify-absent') $SchtasksPath @('/query', '/tn', $definition.name)
            if ($absent.exit_code -ne 1 -or $null -ne (Find-Task $definition.name)) { throw "Task removal not proven: $($definition.name)." }
        }
        catch { $CleanupErrors.Add($_.Exception.Message) }
    }
    # Only exact marker PID + creation time + unique payload command line may be killed.
    # Never use taskkill /IM, wildcards, broad Stop-Process, or a production task name.
    try {
        foreach ($item in @(Get-Markers '' | Sort-Object process_id -Unique)) {
            $process = $null
            try {
                try { $process = [Diagnostics.Process]::GetProcessById([int]$item.process_id) }
                catch [ArgumentException] { continue }
                $null = $process.Handle
                if ($process.StartTime.ToUniversalTime().Ticks.ToString() -ne $item.start_time_utc_ticks) { continue }
                $cim = Get-CimInstance -ClassName Win32_Process -Filter ('ProcessId = ' + [int]$item.process_id)
                if ($null -eq $cim -or -not $cim.CommandLine -or
                    $cim.CommandLine.IndexOf($PayloadPath, [StringComparison]::OrdinalIgnoreCase) -lt 0 -or
                    $cim.CommandLine.IndexOf($RunId, [StringComparison]::Ordinal) -lt 0) {
                    throw "Refusing cleanup of PID $($item.process_id): payload ownership not proven."
                }
                $process.Kill()
                if (-not $process.WaitForExit(3000)) { throw "Owned PID $($item.process_id) did not stop." }
                $CleanupProcesses.Add([pscustomobject]@{ process_id = $item.process_id; role = $item.role; action = 'killed_owned_survivor' })
            }
            finally { if ($null -ne $process) { $process.Dispose() } }
        }
    }
    catch { $CleanupErrors.Add($_.Exception.Message) }
    if ($CleanupErrors.Count -gt 0) {
        $Result.status = 'cleanup_failed'; $Result.exit_code = 2
        foreach ($message in $CleanupErrors) { Write-Warning $message }
    }
    $Result.commands = @($Commands.ToArray())
    $Result.cleanup = [ordered]@{ errors = @($CleanupErrors.ToArray()); processes = @($CleanupProcesses.ToArray()); owned_tasks = @($OwnedTasks.ToArray()); clean = ($CleanupErrors.Count -eq 0) }
    $Result['ended_at_utc'] = [DateTime]::UtcNow.ToString('o')
    Write-JsonFile (Join-Path $OutputDirectory 'result.json') $Result
    Write-Host ("Evidence: {0}" -f $OutputDirectory)
    Write-Host ("Result: {0} (exit {1})" -f $Result.status, $Result.exit_code)
}
exit $Result.exit_code

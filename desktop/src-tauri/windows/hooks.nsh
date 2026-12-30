; ion's NSIS installer hooks (SDD-02 FR-15), wired through
; bundle.windows.nsis.installerHooks in tauri.windows.conf.json.
;
; ion's per-user sign-in task is "ion Server (<USERNAME>)" (task.rs,
; task_name; v0.1.0 wrote a capital, which Task Scheduler ignores). When
; Settings installs the task, ion saves its ownership record autostart.json and
; its definition autostart-task.xml in %LOCALAPPDATA%\com.ion-llm.app. ion's own
; Remove deletes both files; these hooks never do.
;
; These hooks never touch the task themselves. They run ion-llm.exe in a hidden
; mode (task.rs, installer_dispatch), which reads the task that is registered now
; and changes it only when ion's ownership rule accepts it and ion's record names
; this folder's ion-llm.exe. A task that is not ion's, or that cannot be read,
; stays as it is, and the details say what the user can do. So does the task of
; another copy of ion, such as a development build.
;
; - Before uninstalling, keep a copy of ion-llm.exe for the hook after it, and
;   end the task, which ends its launcher. The launcher is ion-llm.exe too, so
;   the uninstaller's "ion is running" check, which runs next, would otherwise
;   count it: that check asks Windows' Restart Manager which processes run
;   $INSTDIR\ion-llm.exe. The copy is another file, in $PLUGINSDIR, so that
;   check never counts it.
; - After uninstalling, delete the task, so no task is left pointing at a
;   removed ion-llm.exe. This waits for the uninstall: that check can stop it
;   (the user cancels, or ion cannot be closed), and an uninstall stopped
;   there leaves ion installed with its task, whose server starts again at
;   the next sign-in. The data folder is still there: the uninstaller's
;   "delete application data" box removes the webview's folders only.
; - After installing, register the task again from the saved definition.
;   Tauri's installer runs the previous version's uninstaller (and with it that
;   version's hooks) before an upgrade, so without this the upgrade would
;   remove autostart. The uninstallers of v0.1.0 and v0.2.0 end and delete the
;   task by name, without looking at it.
; - After installing, also tell Windows that icons may have changed, whether or
;   not there is a task: the taskbar button keeps the icon of the version
;   before until it hears so, or until the next sign-in.
;
; The installer is per-user (installMode currentUser), so $LOCALAPPDATA is
; the user's own folder, the one ion itself resolves. Whatever the answer, the
; install or uninstall goes on.

!ifndef ION_DATA_DIR
  !define ION_DATA_DIR "$LOCALAPPDATA\com.ion-llm.app"
!endif

; Longer than the hidden mode can take: two tools of 15 s each (task.rs,
; TOOL_TIMEOUT), with room for a third.
!ifndef ION_TASK_TIMEOUT
  !define ION_TASK_TIMEOUT 60000
!endif

!define ION_TASK_COPY "$PLUGINSDIR\ion-task-helper.exe"

; Its exit codes (task.rs, InstallerOutcome). Any other answer, such as nsExec's
; "error" and "timeout", counts as a task that could not be read.
!define ION_TASK_CHANGED 0
!define ION_TASK_NOTHING 10
!define ION_TASK_NOT_IONS 11
!define ION_TASK_FAILED 13

; Asks EXE, this folder's ion-llm.exe or its copy, for OPERATION: end, remove or
; restore. The one place these hooks run a program. Leaves its answer in $R2.
!macro ION_TASK EXE OPERATION
  nsExec::Exec /TIMEOUT=${ION_TASK_TIMEOUT} '"${EXE}" --installer-task ${OPERATION} "$INSTDIR\${MAINBINARYNAME}.exe"'
  Pop $R2
!macroend

; Adds a line to the details. A test harness may define it to record the lines.
!ifmacrondef ION_DETAIL
  !macro ION_DETAIL TEXT
    DetailPrint `${TEXT}`
  !macroend
!endif

; A line the user has to act on: also opens the details, which start closed.
!macro ION_WARN TEXT
  SetDetailsView show
  !insertmacro ION_DETAIL `${TEXT}`
!macroend

; $R1 is the task's name, for the details only.
!macro ION_BEGIN
  Push $R1
  Push $R2
  ReadEnvStr $R1 USERNAME
  StrCpy $R1 "ion Server ($R1)"
!macroend

!macro ION_END
  ; ReadEnvStr and CopyFiles can leave it set.
  ClearErrors
  Pop $R2
  Pop $R1
!macroend

; SHChangeNotify with SHCNE_ASSOCCHANGED and SHCNF_FLUSH. The narrower
; SHCNE_UPDATEITEM for ion-llm.exe and its shortcut leaves the taskbar's icon.
!macro ION_REFRESH_ICONS
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro ION_BEGIN
  ; Without ion's record there is no task of ion's to ask about.
  ${If} ${FileExists} "${ION_DATA_DIR}\autostart.json"
    InitPluginsDir
    CopyFiles /SILENT "$INSTDIR\${MAINBINARYNAME}.exe" "${ION_TASK_COPY}"
    ; Ending the task ends its launcher; the engine, in the launcher's
    ; kill-on-close Job Object, ends with it.
    !insertmacro ION_TASK "${ION_TASK_COPY}" end
    ${If} $R2 == ${ION_TASK_CHANGED}
      !insertmacro ION_DETAIL `Stopped the sign-in task "$R1".`
    ${ElseIf} $R2 != ${ION_TASK_NOTHING}
      ; The hook after the uninstall says why, and what to do.
      !insertmacro ION_DETAIL `Did not stop the sign-in task "$R1".`
    ${EndIf}
  ${EndIf}
  !insertmacro ION_END
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro ION_BEGIN
  ${If} ${FileExists} "${ION_DATA_DIR}\autostart.json"
    !insertmacro ION_TASK "${ION_TASK_COPY}" remove
    ${If} $R2 == ${ION_TASK_CHANGED}
      !insertmacro ION_DETAIL `Removed the sign-in task "$R1".`
    ${ElseIf} $R2 == ${ION_TASK_NOT_IONS}
      !insertmacro ION_WARN `The task "$R1" is not the one ion installed, so it was left as it is. If you do not need it, delete it in Windows Task Scheduler.`
    ${ElseIf} $R2 == ${ION_TASK_FAILED}
      !insertmacro ION_WARN `Windows did not remove the sign-in task "$R1". Delete it in Windows Task Scheduler.`
    ${ElseIf} $R2 != ${ION_TASK_NOTHING}
      !insertmacro ION_WARN `The sign-in task "$R1" could not be checked, so it was left as it is. Open Windows Task Scheduler and delete it there if it starts $INSTDIR\${MAINBINARYNAME}.exe.`
    ${EndIf}
  ${EndIf}
  !insertmacro ION_END
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro ION_BEGIN
  ${If} ${FileExists} "${ION_DATA_DIR}\autostart.json"
    !insertmacro ION_TASK "$INSTDIR\${MAINBINARYNAME}.exe" restore
    ${If} $R2 == ${ION_TASK_CHANGED}
      !insertmacro ION_DETAIL `Restored the sign-in task "$R1".`
    ${ElseIf} $R2 == ${ION_TASK_NOT_IONS}
      !insertmacro ION_WARN `The task "$R1" is not the one ion installed, so it was left as it is. To use auto-start, delete it in Windows Task Scheduler (choose Export there first to keep a copy), then choose Install in ion's Settings, Auto-start on login.`
    ${ElseIf} $R2 == ${ION_TASK_FAILED}
      !insertmacro ION_WARN `The sign-in task "$R1" could not be restored. Choose Install in ion's Settings, Auto-start on login.`
    ${ElseIf} $R2 != ${ION_TASK_NOTHING}
      !insertmacro ION_WARN `The sign-in task "$R1" could not be checked, so it was left as it is. Open ion's Settings, Auto-start on login, to see its state; choose Install if it is not installed.`
    ${EndIf}
  ${EndIf}
  !insertmacro ION_END
  !insertmacro ION_REFRESH_ICONS
!macroend

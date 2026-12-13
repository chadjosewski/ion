; Herd's NSIS installer hooks (SDD-02 FR-15), wired through
; bundle.windows.nsis.installerHooks in tauri.windows.conf.json.
;
; Herd's per-user sign-in task is "Herd Server (<USERNAME>)" (task.rs,
; task_name). When Settings installs it, Herd saves the task definition as
; autostart-task.xml beside its ownership record autostart.json, in
; %LOCALAPPDATA%\com.herd.app (task.rs, install_binding). Herd's own Remove
; deletes both files; these hooks never do.
;
; - Before uninstalling, end the task, which ends its launcher. The launcher
;   is herd.exe too, so the uninstaller's "Herd is running" check, which runs
;   next, would otherwise count it.
; - After uninstalling, delete the task, so no task is left pointing at a
;   removed herd.exe. This waits for the uninstall: that check can stop it
;   (the user cancels, or Herd cannot be closed), and an uninstall stopped
;   there leaves Herd installed with its task, whose server starts again at
;   the next sign-in. The data folder is still there: the uninstaller's
;   "delete application data" box removes the webview's folders only.
; - After installing, re-create the task from the saved definition. Tauri's
;   installer runs the previous version's uninstaller (and with it the hooks
;   above) before an upgrade or a reinstall, so without this the upgrade would
;   remove autostart.
;
; They act only on the task this installation owns: autostart.json and
; autostart-task.xml exist, and the saved definition runs this folder's
; herd.exe. A task bound to another copy of Herd, such as a development
; build, is left alone, and a definition saved by an install in another
; folder is not restored; Settings can install the task again.
;
; The installer is per-user (installMode currentUser), so $LOCALAPPDATA is
; the user's own folder, the one Herd itself resolves. Tools run hidden
; through nsExec, and their exit codes are not treated as failures: a task
; that does not exist cannot be ended or deleted, and the install goes on.

; Runs schtasks.exe with ARGS, hidden; leaves its exit code in $R2, or
; "timeout" when it writes nothing for 30 s. A test harness may define
; HERD_SCHTASKS itself to record the calls instead.
!ifmacrondef HERD_SCHTASKS
  !macro HERD_SCHTASKS ARGS
    nsExec::Exec /TIMEOUT=30000 '"$SYSDIR\schtasks.exe" ${ARGS}'
    Pop $R2
  !macroend
!endif

!ifndef HERD_DATA_DIR
  !define HERD_DATA_DIR "$LOCALAPPDATA\com.herd.app"
!endif

; Sets $R0 to 1 when this installation owns a saved sign-in task, else 0,
; and $R1 to the task's name. Uses $R2 to $R4 and leaves the error flag
; clear.
!macro HERD_FIND_OWNED_TASK
  StrCpy $R0 0
  ReadEnvStr $R1 USERNAME
  ${If} $R1 != ""
  ${AndIf} ${FileExists} "${HERD_DATA_DIR}\autostart.json"
  ${AndIf} ${FileExists} "${HERD_DATA_DIR}\autostart-task.xml"
    StrCpy $R1 "Herd Server ($R1)"
    ; The Command element task.rs writes for this folder's herd.exe, escaped
    ; as its xml_escape escapes it. A Windows path can hold & and ' but not
    ; < > or ". WordFind compares without regard to case, as Windows paths do.
    ${WordReplace} "$INSTDIR\${MAINBINARYNAME}.exe" "&" "&amp;" "+" $R2
    ${WordReplace} "$R2" "'" "&apos;" "+" $R2
    StrCpy $R2 "<Command>$R2</Command>"
    ClearErrors
    FileOpen $R3 "${HERD_DATA_DIR}\autostart-task.xml" r
    ${IfNot} ${Errors}
      ${Do}
        ClearErrors
        FileReadUTF16LE $R3 $R4
        ${If} ${Errors}
          ${ExitDo}
        ${EndIf}
        ClearErrors
        ${WordFind} "$R4" "$R2" "E*" $R4
        ${IfNot} ${Errors}
          StrCpy $R0 1
          ${ExitDo}
        ${EndIf}
      ${Loop}
      FileClose $R3
    ${EndIf}
  ${Else}
    StrCpy $R1 ""
  ${EndIf}
  ; ReadEnvStr sets it when USERNAME is absent.
  ClearErrors
!macroend

!macro HERD_PUSH_REGISTERS
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  Push $R4
!macroend

!macro HERD_POP_REGISTERS
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Pop $R0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro HERD_PUSH_REGISTERS
  !insertmacro HERD_FIND_OWNED_TASK
  ${If} $R0 == 1
    DetailPrint "Stopping the sign-in task $R1"
    ; Ending the task ends its launcher; the engine, in the launcher's
    ; kill-on-close Job Object, ends with it.
    !insertmacro HERD_SCHTASKS '/end /tn "$R1"'
  ${EndIf}
  !insertmacro HERD_POP_REGISTERS
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro HERD_PUSH_REGISTERS
  !insertmacro HERD_FIND_OWNED_TASK
  ${If} $R0 == 1
    DetailPrint "Removing the sign-in task $R1"
    !insertmacro HERD_SCHTASKS '/delete /tn "$R1" /f'
  ${EndIf}
  !insertmacro HERD_POP_REGISTERS
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro HERD_PUSH_REGISTERS
  !insertmacro HERD_FIND_OWNED_TASK
  ${If} $R0 == 1
    DetailPrint "Restoring the sign-in task $R1"
    !insertmacro HERD_SCHTASKS '/create /xml "${HERD_DATA_DIR}\autostart-task.xml" /tn "$R1" /f'
    ${If} $R2 != 0
      DetailPrint "The sign-in task could not be restored (schtasks exit code $R2). Install it again in Herd's Settings."
    ${EndIf}
  ${EndIf}
  !insertmacro HERD_POP_REGISTERS
!macroend

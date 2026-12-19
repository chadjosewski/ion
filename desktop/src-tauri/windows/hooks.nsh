; ion's NSIS installer hooks (SDD-02 FR-15), wired through
; bundle.windows.nsis.installerHooks in tauri.windows.conf.json.
;
; ion's per-user sign-in task is "ion Server (<USERNAME>)" (task.rs,
; task_name). v0.1.0 named it "Ion Server (<USERNAME>)": schtasks finds a task
; by name without regard to case, so these hooks end, delete and restore that
; task too. Every comparison here ignores case as well (StrCmp, ==, WordFind),
; never StrCmpS, S== or WordFindS. When Settings installs the task, ion saves
; its definition as autostart-task.xml beside its ownership record
; autostart.json, in %LOCALAPPDATA%\com.ion-llm.app (task.rs,
; install_binding). ion's own Remove deletes both files; these hooks never do.
;
; - Before uninstalling, end the task, which ends its launcher. The launcher
;   is ion-llm.exe too, so the uninstaller's "ion is running" check, which runs
;   next, would otherwise count it.
; - After uninstalling, delete the task, so no task is left pointing at a
;   removed ion-llm.exe. This waits for the uninstall: that check can stop it
;   (the user cancels, or ion cannot be closed), and an uninstall stopped
;   there leaves ion installed with its task, whose server starts again at
;   the next sign-in. The data folder is still there: the uninstaller's
;   "delete application data" box removes the webview's folders only.
; - After installing, re-create the task from the saved definition. Tauri's
;   installer runs the previous version's uninstaller (and with it the hooks
;   above) before an upgrade or a reinstall, so without this the upgrade would
;   remove autostart.
; - After installing, also tell Windows that icons may have changed, whether or
;   not there is a task: the taskbar button keeps the icon of the version
;   before until it hears so, or until the next sign-in.
;
; The task hooks act only on the task this installation owns: autostart.json and
; autostart-task.xml exist, and the saved definition runs this folder's
; ion-llm.exe. A task bound to another copy of ion, such as a development
; build, is left alone, and a definition saved by an install in another
; folder is not restored; Settings can install the task again.
;
; The installer is per-user (installMode currentUser), so $LOCALAPPDATA is
; the user's own folder, the one ion itself resolves. Tools run hidden
; through nsExec, and their exit codes are not treated as failures: a task
; that does not exist cannot be ended or deleted, and the install goes on.

; Runs schtasks.exe with ARGS, hidden; leaves its exit code in $R2, or
; "timeout" when it writes nothing for 30 s. A test harness may define
; ION_SCHTASKS itself to record the calls instead.
!ifmacrondef ION_SCHTASKS
  !macro ION_SCHTASKS ARGS
    nsExec::Exec /TIMEOUT=30000 '"$SYSDIR\schtasks.exe" ${ARGS}'
    Pop $R2
  !macroend
!endif

!ifndef ION_DATA_DIR
  !define ION_DATA_DIR "$LOCALAPPDATA\com.ion-llm.app"
!endif

; Sets $R0 to 1 when this installation owns a saved sign-in task, else 0,
; and $R1 to the task's name. Uses $R2 to $R4 and leaves the error flag
; clear.
!macro ION_FIND_OWNED_TASK
  StrCpy $R0 0
  ReadEnvStr $R1 USERNAME
  ${If} $R1 != ""
  ${AndIf} ${FileExists} "${ION_DATA_DIR}\autostart.json"
  ${AndIf} ${FileExists} "${ION_DATA_DIR}\autostart-task.xml"
    StrCpy $R1 "ion Server ($R1)"
    ; The Command element task.rs writes for this folder's ion-llm.exe, escaped
    ; as its xml_escape escapes it. A Windows path can hold & and ' but not
    ; < > or ". WordFind compares without regard to case, as Windows paths do.
    ${WordReplace} "$INSTDIR\${MAINBINARYNAME}.exe" "&" "&amp;" "+" $R2
    ${WordReplace} "$R2" "'" "&apos;" "+" $R2
    StrCpy $R2 "<Command>$R2</Command>"
    ClearErrors
    FileOpen $R3 "${ION_DATA_DIR}\autostart-task.xml" r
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

!macro ION_PUSH_REGISTERS
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  Push $R4
!macroend

!macro ION_POP_REGISTERS
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Pop $R0
!macroend

; SHChangeNotify with SHCNE_ASSOCCHANGED and SHCNF_FLUSH. The narrower
; SHCNE_UPDATEITEM for ion-llm.exe and its shortcut leaves the taskbar's icon.
!macro ION_REFRESH_ICONS
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro ION_PUSH_REGISTERS
  !insertmacro ION_FIND_OWNED_TASK
  ${If} $R0 == 1
    DetailPrint "Stopping the sign-in task $R1"
    ; Ending the task ends its launcher; the engine, in the launcher's
    ; kill-on-close Job Object, ends with it.
    !insertmacro ION_SCHTASKS '/end /tn "$R1"'
  ${EndIf}
  !insertmacro ION_POP_REGISTERS
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro ION_PUSH_REGISTERS
  !insertmacro ION_FIND_OWNED_TASK
  ${If} $R0 == 1
    DetailPrint "Removing the sign-in task $R1"
    !insertmacro ION_SCHTASKS '/delete /tn "$R1" /f'
  ${EndIf}
  !insertmacro ION_POP_REGISTERS
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro ION_PUSH_REGISTERS
  !insertmacro ION_FIND_OWNED_TASK
  ${If} $R0 == 1
    DetailPrint "Restoring the sign-in task $R1"
    !insertmacro ION_SCHTASKS '/create /xml "${ION_DATA_DIR}\autostart-task.xml" /tn "$R1" /f'
    ${If} $R2 != 0
      DetailPrint "The sign-in task could not be restored (schtasks exit code $R2). Install it again in ion's Settings."
    ${EndIf}
  ${EndIf}
  !insertmacro ION_POP_REGISTERS
  !insertmacro ION_REFRESH_ICONS
!macroend

; Stops what runs from the install folder before the installer or uninstaller
; writes into it, through `yagura-daemon --installer-step`. The step does the
; work and the limits come from here; this file only orders the calls and
; reads the answers. Only the template's public variables ($INSTDIR,
; $PLUGINSDIR, $UpdateMode, $PassiveMode) and MUI2/NSIS commands are used.
;
; $UpdateMode and $PassiveMode are declared after this file is included, so
; functions never name them: YaguraSetInteractive decides from the same rule.

!include LogicLib.nsh

!define YAGURA_DAEMON_EXE "yagura-daemon.exe"
!define YAGURA_GUI_EXE "yagura-gui.exe"
; Same name as yagura_os::install_dir::HOLDER_EXE_NAME.
!define YAGURA_HOLDER_EXE "yagura-holder.exe"
; Only the x64 bundle exists (the bundled console host is x64).
!define YAGURA_DAEMON_SRC "${__FILEDIR__}\..\binaries\yagura-daemon-x86_64-pc-windows-msvc.exe"
!define YAGURA_STOP_LIMITS "--daemon-grace-ms 5000 --holder-grace-ms 3000 --image-grace-ms 3000"

Var YaguraDir
Var YaguraStepName
Var YaguraStepArgs
Var YaguraCode
Var YaguraResult
Var YaguraAnswerMode
Var YaguraMode
Var YaguraKind
Var YaguraGui
Var YaguraWindows
Var YaguraLeft
Var YaguraUnremoved
Var YaguraText
Var YaguraStopName
Var YaguraGate
Var YaguraInteractive
Var YaguraPrevDir

; The texts of the questions. Variables inside them are read when the box opens.
LangString YaguraUpdateMany 1033 "yagura is running with $YaguraWindows open windows. Updating closes them.$\nYou can reopen them the next time you open yagura.$\n$\nContinue?"
LangString YaguraUpdateOne 1033 "yagura is running with 1 open window. Updating closes it.$\nYou can reopen it the next time you open yagura.$\n$\nContinue?"
LangString YaguraUpdateNone 1033 "yagura is running. Updating closes it.$\n$\nContinue?"
LangString YaguraRemoveMany 1033 "yagura is running with $YaguraWindows open windows. They will close now.$\n$\nClose them and uninstall?"
LangString YaguraRemoveOne 1033 "yagura is running with 1 open window. It will close now.$\n$\nClose it and uninstall?"
LangString YaguraRemoveNone 1033 "yagura is running. It will close now.$\n$\nClose it and uninstall?"
LangString YaguraInUseReplace 1033 "Setup can't replace these files because another program is using them:$\n$YaguraLeft$\n$\nClose any AI CLI session that uses yagura, then select Retry."
LangString YaguraInUseRemove 1033 "Setup can't remove these files because another program is using them:$\n$YaguraLeft$\n$\nClose any AI CLI session that uses yagura, then select Retry."
LangString YaguraNotRemoved 1033 "Some files could not be removed from $INSTDIR:$\n$YaguraLeft$\n$\nThey are in use by another program. Delete them after closing it."
LangString YaguraNotUnregistered 1033 "yagura could not remove its registration from these CLIs:$\n$YaguraUnremoved$\n$\nRemove the yagura MCP server and hooks from their settings, or they will report errors when they start."

; Runs one step in $YaguraDir and reads its result file.
; In: $YaguraStepName, $YaguraStepArgs. Out: $YaguraCode and what the file said:
; $YaguraAnswerMode, $YaguraGui, $YaguraWindows, $YaguraLeft and $YaguraUnremoved
; (one "$\n    name" per name).
; The step writes the file as UTF-16LE (no BOM): FileRead would read it as ANSI and
; garble any name that is not ASCII.
!macro YAGURA_STEP_FUNC un
Function ${un}YaguraStep
  Push $0
  Push $1
  Push $2
  InitPluginsDir
  StrCpy $YaguraResult "$PLUGINSDIR\yagura-step-result.txt"
  Delete "$YaguraResult"
  StrCpy $YaguraAnswerMode ""
  StrCpy $YaguraGui 0
  StrCpy $YaguraWindows 0
  StrCpy $YaguraLeft ""
  StrCpy $YaguraUnremoved ""

  nsExec::Exec '"$PLUGINSDIR\${YAGURA_DAEMON_EXE}" --installer-step $YaguraStepName --install-dir "$YaguraDir" --result "$YaguraResult" $YaguraStepArgs'
  Pop $0
  ${If} $0 == "error"
  ${OrIf} $0 == "timeout"
    StrCpy $0 1
  ${EndIf}
  StrCpy $YaguraCode $0
  DetailPrint "yagura: --installer-step $YaguraStepName exited with $YaguraCode"

  ClearErrors
  FileOpen $0 "$YaguraResult" r
  ${IfNot} ${Errors}
    ${Do}
      ClearErrors
      FileReadUTF16LE $0 $1
      ${If} ${Errors}
        ${ExitDo}
      ${EndIf}
      ; The step writes LF; any line ending left on the line is cut here.
      ${Do}
        StrCpy $2 $1 1 -1
        ${If} $2 == "$\n"
        ${OrIf} $2 == "$\r"
          StrCpy $1 $1 -1
        ${Else}
          ${ExitDo}
        ${EndIf}
      ${Loop}
      StrCpy $2 $1 4
      ${If} $2 == "gui="
        StrCpy $YaguraGui $1 "" 4
      ${EndIf}
      StrCpy $2 $1 8
      ${If} $2 == "windows="
        StrCpy $YaguraWindows $1 "" 8
      ${EndIf}
      StrCpy $2 $1 5
      ${If} $2 == "mode="
        StrCpy $YaguraAnswerMode $1 "" 5
      ${ElseIf} $2 == "left="
        StrCpy $2 $1 "" 5
        StrCpy $YaguraLeft "$YaguraLeft$\n    $2"
      ${EndIf}
      ; Only logged: it never decides anything.
      StrCpy $2 $1 6
      ${If} $2 == "uncut="
        StrCpy $2 $1 "" 6
        DetailPrint "yagura: could not cut off $2"
      ${EndIf}
      ; unremoved= names a CLI whose registration is left (the box names it);
      ; unremoved-row= says why and is only logged.
      StrCpy $2 $1 10
      ${If} $2 == "unremoved="
        StrCpy $2 $1 "" 10
        StrCpy $YaguraUnremoved "$YaguraUnremoved$\n    $2"
        DetailPrint "yagura: could not remove the registration from $2"
      ${EndIf}
      StrCpy $2 $1 14
      ${If} $2 == "unremoved-row="
        StrCpy $2 $1 "" 14
        DetailPrint "yagura: a registration may still point into the folder: $2"
      ${EndIf}
    ${Loop}
    FileClose $0
  ${EndIf}
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

; Decides whether the setup may ask. Same rule as the template's $PassiveMode
; (silent, or /P on the command line), without naming it: the template declares
; it after this file is included.
; Out: $YaguraInteractive 1 or 0.
Function ${un}YaguraSetInteractive
  Push $0
  StrCpy $YaguraInteractive 1
  ${If} ${Silent}
    StrCpy $YaguraInteractive 0
  ${Else}
    ClearErrors
    ${GetOptions} $CMDLINE "/P" $0
    ${IfNot} ${Errors}
      StrCpy $YaguraInteractive 0
    ${EndIf}
  ${EndIf}
  Pop $0
FunctionEnd

; Runs the survey step in $YaguraDir. When the step does not answer, the counts
; are unknown: the question is asked, without a number it cannot give, only if
; the folder holds an image the step would count. A folder without one has
; nothing to close, so a fresh install is not asked.
; Out: $YaguraGui, $YaguraWindows.
Function ${un}YaguraSurvey
  StrCpy $YaguraStepName "survey"
  StrCpy $YaguraStepArgs ""
  Call ${un}YaguraStep
  ${If} $YaguraCode <> 0
    StrCpy $YaguraGui 0
    StrCpy $YaguraWindows 0
    ${If} ${FileExists} "$YaguraDir\${YAGURA_GUI_EXE}"
    ${OrIf} ${FileExists} "$YaguraDir\${YAGURA_HOLDER_EXE}"
      StrCpy $YaguraGui 1
    ${EndIf}
  ${EndIf}
FunctionEnd

; Tells which CLIs the step could not take out of. Only an interactive setup is
; told: the others have the detail log.
; In: $YaguraInteractive, $YaguraUnremoved.
Function ${un}YaguraTellUnremoved
  ${If} $YaguraInteractive = 1
  ${AndIf} $YaguraUnremoved != ""
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(YaguraNotUnregistered)"
  ${EndIf}
FunctionEnd

; Asks once when something of the app runs and the setup is interactive.
; In: $YaguraKind (update|uninstall), $YaguraInteractive, $YaguraGui, $YaguraWindows.
; Out: $YaguraGate 0 to go on, 1 when the answer is No.
Function ${un}YaguraConfirm
  StrCpy $YaguraGate 0
  ${If} $YaguraInteractive = 1
    ${If} $YaguraGui > 0
    ${OrIf} $YaguraWindows > 0
      ${If} $YaguraKind == "uninstall"
        ${If} $YaguraWindows > 1
          StrCpy $YaguraText "$(YaguraRemoveMany)"
        ${ElseIf} $YaguraWindows = 1
          StrCpy $YaguraText "$(YaguraRemoveOne)"
        ${Else}
          StrCpy $YaguraText "$(YaguraRemoveNone)"
        ${EndIf}
      ${Else}
        ${If} $YaguraWindows > 1
          StrCpy $YaguraText "$(YaguraUpdateMany)"
        ${ElseIf} $YaguraWindows = 1
          StrCpy $YaguraText "$(YaguraUpdateOne)"
        ${Else}
          StrCpy $YaguraText "$(YaguraUpdateNone)"
        ${EndIf}
      ${EndIf}
      MessageBox MB_YESNO|MB_ICONQUESTION "$YaguraText" IDYES +2
      StrCpy $YaguraGate 1
    ${EndIf}
  ${EndIf}
FunctionEnd

; Runs a stop step until nothing stands in the way.
; In: $YaguraStopName, $YaguraInteractive. Out: $YaguraGate 0 to go on,
; 1 when the user cancelled, 2 when the step failed or the setup is not interactive
; and something is left.
Function ${un}YaguraStop
  yagura_stop_again:
  StrCpy $YaguraStepName $YaguraStopName
  StrCpy $YaguraStepArgs "${YAGURA_STOP_LIMITS}"
  Call ${un}YaguraStep
  StrCpy $YaguraGate 0
  ${If} $YaguraCode = 0
    Return
  ${EndIf}
  ${If} $YaguraCode = 2
  ${AndIf} $YaguraInteractive = 1
    ${If} $YaguraStopName == "stop-uninstall"
      StrCpy $YaguraText "$(YaguraInUseRemove)"
    ${Else}
      StrCpy $YaguraText "$(YaguraInUseReplace)"
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$YaguraText" IDRETRY yagura_stop_again
    StrCpy $YaguraGate 1
    Return
  ${EndIf}
  StrCpy $YaguraGate 2
FunctionEnd
!macroend
!insertmacro YAGURA_STEP_FUNC ""
!insertmacro YAGURA_STEP_FUNC "un."

; --- installer side ----------------------------------------------------------

; The marks tell the uninstaller the installer started it (the step `mode`) and where
; to put the materials of an update: YAGURA_INSTALLER=<pid>.<creation ticks of
; the process, as FILETIME 100 ns ticks>. Only the old version's uninstaller that
; "uninstall first" starts reads them, so they live from the GUI init to the start
; of the install (YaguraGuardBeforeInstall) and are not set again after that.
Function YaguraSetMark
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  ; Nothing a user's shell left behind may stand in for this installer's own marks.
  Call YaguraClearMarks
  InitPluginsDir
  System::Call 'kernel32::GetCurrentProcessId() i .r0'
  System::Call 'kernel32::GetCurrentProcess() p .r1'
  System::Call 'kernel32::GetProcessTimes(p r1, *l .r2, *l .r3, *l .r4, *l .r5) i .r6'
  ${If} $6 <> 0
    System::Call 'kernel32::SetEnvironmentVariable(t "YAGURA_INSTALLER", t "$0.$2") i .r6'
    System::Call 'kernel32::SetEnvironmentVariable(t "YAGURA_INSTALLER_PLUGINSDIR", t "$PLUGINSDIR") i .r6'
  ${EndIf}
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

Function YaguraClearMarks
  Push $0
  System::Call 'kernel32::SetEnvironmentVariable(t "YAGURA_INSTALLER", n) i .r0'
  System::Call 'kernel32::SetEnvironmentVariable(t "YAGURA_INSTALLER_PLUGINSDIR", n) i .r0'
  Pop $0
FunctionEnd

Function YaguraPlaceStepExe
  InitPluginsDir
  ${IfNot} ${FileExists} "$PLUGINSDIR\${YAGURA_DAEMON_EXE}"
    File "/oname=$PLUGINSDIR\${YAGURA_DAEMON_EXE}" "${YAGURA_DAEMON_SRC}"
  ${EndIf}
FunctionEnd

; Remembers the folder of a previous install, so the end of the setup can
; take its registrations out when an update-uninstall left nothing behind.
Function YaguraGuiInit
  Call YaguraSetInteractive
  Call YaguraSetMark
  StrCpy $YaguraPrevDir ""
  ${If} ${FileExists} "$INSTDIR\${YAGURA_GUI_EXE}"
  ${OrIf} ${FileExists} "$INSTDIR\${YAGURA_DAEMON_EXE}"
    StrCpy $YaguraPrevDir $INSTDIR
  ${EndIf}
FunctionEnd

; In: $YaguraInteractive. Out: $YaguraGate 0 to go on, anything else to abort.
Function YaguraBeforeInstall
  StrCpy $YaguraGate 0
  StrCpy $YaguraDir $INSTDIR
  Call YaguraSurvey
  StrCpy $YaguraKind "update"
  Call YaguraConfirm
  ${If} $YaguraGate <> 0
    Return
  ${EndIf}
  StrCpy $YaguraStopName "stop-install"
  Call YaguraStop
FunctionEnd

; The setup ended after the update-uninstall took the previous install away:
; the registrations that pointed into it are taken out. The step refuses while
; the app is still in the folder. A CLI the step could not take out of is named
; in a box when the setup is interactive.
Function YaguraGuiEnd
  Call YaguraClearMarks
  ${If} $YaguraPrevDir != ""
  ${AndIfNot} ${FileExists} "$YaguraPrevDir\${YAGURA_GUI_EXE}"
  ${AndIfNot} ${FileExists} "$YaguraPrevDir\${YAGURA_DAEMON_EXE}"
    Call YaguraPlaceStepExe
    StrCpy $YaguraDir $YaguraPrevDir
    StrCpy $YaguraStepName "unregister"
    StrCpy $YaguraStepArgs ""
    ${If} ${FileExists} "$PLUGINSDIR\materials\*.*"
      StrCpy $YaguraStepArgs '--materials "$PLUGINSDIR\materials"'
    ${EndIf}
    Call YaguraStep
    Call YaguraTellUnremoved
  ${EndIf}
FunctionEnd

; --- uninstaller side --------------------------------------------------------

; Mode, then the survey, the question, the materials, the stop.
; In: $YaguraInteractive. Out: $YaguraGate 0 to go on, 1 No or Cancel, 2 failed.
; $YaguraMode stays "update" when nothing could answer it: a wrong "uninstall"
; would take registrations out in the middle of an update.
Function un.YaguraBeforeUninstall
  Push $0
  StrCpy $YaguraGate 0
  StrCpy $YaguraMode "update"
  StrCpy $YaguraDir $INSTDIR
  InitPluginsDir
  CopyFiles /SILENT "$INSTDIR\${YAGURA_DAEMON_EXE}" "$PLUGINSDIR\${YAGURA_DAEMON_EXE}"
  ${IfNot} ${FileExists} "$PLUGINSDIR\${YAGURA_DAEMON_EXE}"
    DetailPrint "yagura: the install folder has no ${YAGURA_DAEMON_EXE} to run the steps from"
    Goto done
  ${EndIf}

  StrCpy $YaguraStepName "mode"
  StrCpy $YaguraStepArgs ""
  Call un.YaguraStep
  ${If} $YaguraCode = 0
  ${AndIf} $YaguraAnswerMode == "uninstall"
    StrCpy $YaguraMode "uninstall"
  ${EndIf}

  Call un.YaguraSurvey
  StrCpy $YaguraKind $YaguraMode
  Call un.YaguraConfirm
  ${If} $YaguraGate <> 0
    Goto done
  ${EndIf}

  ; The materials are copied before the stop: the stop cuts the names that
  ; show the report copy is the installed file.
  StrCpy $YaguraStepArgs ""
  ${If} $YaguraMode == "update"
    ReadEnvStr $0 YAGURA_INSTALLER_PLUGINSDIR
    ${If} $0 != ""
      StrCpy $YaguraStepArgs '--materials "$0\materials"'
    ${EndIf}
  ${Else}
    StrCpy $YaguraStepArgs '--materials "$PLUGINSDIR\materials"'
  ${EndIf}
  ${If} $YaguraStepArgs != ""
    StrCpy $YaguraStepName "copy-materials"
    Call un.YaguraStep
  ${EndIf}

  StrCpy $YaguraStopName "stop-$YaguraMode"
  Call un.YaguraStop
  done:
  Pop $0
FunctionEnd

; Takes the registrations out of the CLIs once the folder is empty of the app,
; then reports what the uninstall could not delete.
; In: $YaguraInteractive. Not for an update-uninstall: the installer puts the app back.
Function un.YaguraAfterUninstall
  ${IfNot} ${FileExists} "$PLUGINSDIR\${YAGURA_DAEMON_EXE}"
    Return
  ${EndIf}
  ${If} $YaguraMode != "uninstall"
    Return
  ${EndIf}
  StrCpy $YaguraDir $INSTDIR
  StrCpy $YaguraStepName "unregister"
  StrCpy $YaguraStepArgs ""
  ${If} ${FileExists} "$PLUGINSDIR\materials\*.*"
    StrCpy $YaguraStepArgs '--materials "$PLUGINSDIR\materials"'
  ${EndIf}
  Call un.YaguraStep
  ; Told before the next step: it overwrites $YaguraUnremoved.
  Call un.YaguraTellUnremoved

  ; What the uninstall could not delete is what the step would still have to wait for.
  StrCpy $YaguraStepName "stop-uninstall"
  StrCpy $YaguraStepArgs "${YAGURA_STOP_LIMITS}"
  Call un.YaguraStep
  ${If} $YaguraCode = 2
    ${If} $YaguraInteractive = 1
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(YaguraNotRemoved)"
    ${Else}
      SetErrorLevel 2
    ${EndIf}
  ${EndIf}
FunctionEnd

; --- the hook macros installer-hooks.nsh runs ------------------------------

!macro YaguraGuardBeforeInstall
  !if "${MAINBINARYNAME}.exe" != "${YAGURA_GUI_EXE}"
    !error "install-guard.nsh names the GUI executable ${YAGURA_GUI_EXE}, the bundle names ${MAINBINARYNAME}.exe"
  !endif
  ; No uninstaller starts after this point: the marks must not reach what the
  ; setup starts later (the finish page's launch, /R).
  Call YaguraClearMarks
  Call YaguraSetInteractive
  Call YaguraPlaceStepExe
  Call YaguraBeforeInstall
  ${If} $YaguraGate <> 0
    Abort
  ${EndIf}
!macroend

!macro YaguraGuardBeforeUninstall
  Call un.YaguraSetInteractive
  Call un.YaguraBeforeUninstall
  ${If} $YaguraGate = 1
  ${AndIf} $YaguraInteractive = 1
    ; Quitting with 1 returns the installer to its page without a box of its own.
    SetErrorLevel 1
    Quit
  ${ElseIf} $YaguraGate <> 0
    Abort
  ${EndIf}
!macroend

!macro YaguraGuardAfterUninstall
  Call un.YaguraSetInteractive
  ${If} $UpdateMode <> 1
    Call un.YaguraAfterUninstall
  ${EndIf}
!macroend

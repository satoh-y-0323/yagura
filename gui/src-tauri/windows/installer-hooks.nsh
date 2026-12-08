; The installer hooks the bundle names. install-guard.nsh stops what runs from
; the install folder; notice-activator.nsh registers the notice activator.

!include "${__FILEDIR__}\install-guard.nsh"
!include "${__FILEDIR__}\notice-activator.nsh"

; A file in use fails the install instead of being skipped.
AllowSkipFiles off

!define MUI_CUSTOMFUNCTION_GUIINIT YaguraGuiInit

Function .onGUIEnd
  Call YaguraGuiEnd
FunctionEnd

!macro NSIS_HOOK_PREINSTALL
  !insertmacro YaguraGuardBeforeInstall
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro NoticeActivatorOnInstalled
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro YaguraGuardBeforeUninstall
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro NoticeActivatorOnUninstalled
  !insertmacro YaguraGuardAfterUninstall
!macroend

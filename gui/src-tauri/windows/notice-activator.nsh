; Registers the COM activator that receives clicks on desktop notices from the
; notification center. The OS needs both the Start menu shortcut's
; ToastActivatorCLSID and the LocalServer32 key to start it, so the key is only
; written when the shortcut took the CLSID.

!define NOTICE_ACTIVATOR_CLSID "{FF6BF341-3B86-42E7-B05E-2CF6C1538FAA}"
!define NOTICE_ACTIVATOR_KEY "Software\Classes\CLSID\${NOTICE_ACTIVATOR_CLSID}"

; Deletes the activator key only when its server is this install's exe, so the
; registration of a yagura installed elsewhere is kept.
!macro NoticeActivatorForgetOwnRegistration
  ReadRegStr $R0 HKCU "${NOTICE_ACTIVATOR_KEY}\LocalServer32" ""
  StrCpy $R1 "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
  StrLen $R2 $R1
  StrCpy $R3 $R0 $R2
  ${If} $R3 == $R1
    DeleteRegKey HKCU "${NOTICE_ACTIVATOR_KEY}"
  ${EndIf}
  ClearErrors
!macroend

; Sets PKEY_AppUserModel_ToastActivatorCLSID on a shortcut, following the
; bundler's SetLnkAppUserModelId. Leaves 1 in $R9 only when the value was set,
; committed and saved.
!macro NoticeActivatorSetLnkToastActivatorClsid shortcut
  StrCpy $R9 0
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${shortcut}", ${STGM_READWRITE}).r6'
      ${If} $6 >= 0
        ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r2)'
        ${If} $2 P<> 0
          ; VT_CLSID holds a pointer to the GUID, so the PROPVARIANT is laid out
          ; with a pointer-sized member rather than the bundler's 4-byte one.
          System::Call '*(&g16)("${NOTICE_ACTIVATOR_CLSID}")p.r3'
          System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ToastActivatorCLSID})p.r4'
          System::Call '*(&i2,&i6,p,p)(${VT_CLSID},,$3)p.r5'
          ${IPropertyStore::SetValue} $2 '($4,$5).r6'
          ${If} $6 >= 0
            ${IPropertyStore::Commit} $2 '().r6'
          ${EndIf}

          System::Free $3
          System::Free $4
          System::Free $5
          ${IUnknown::Release} $2 ""
          ${If} $6 >= 0
            ${IPersistFile::Save} $1 '("${shortcut}",1).r6'
            ${If} $6 >= 0
              StrCpy $R9 1
            ${EndIf}
          ${EndIf}
        ${EndIf}
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

; The desktop shortcut is left alone: the OS reads the CLSID from the Start menu
; shortcut. A missing shortcut or a failed write never stops the install; the
; app then keeps receiving clicks only while the notice is on screen.
!macro NoticeActivatorOnInstalled
  StrCpy $R9 0
  !insertmacro IsShortcutTarget "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  Pop $R8
  ${If} $R8 = 1
    !insertmacro NoticeActivatorSetLnkToastActivatorClsid "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  ${EndIf}
  ${If} $R9 = 1
    WriteRegStr HKCU "${NOTICE_ACTIVATOR_KEY}\LocalServer32" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --notice-activator'
  ${Else}
    !insertmacro NoticeActivatorForgetOwnRegistration
  ${EndIf}
!macroend

!macro NoticeActivatorOnUninstalled
  ${If} $UpdateMode <> 1
    !insertmacro NoticeActivatorForgetOwnRegistration
  ${EndIf}
!macroend

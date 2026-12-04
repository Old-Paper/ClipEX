; Purpose: upgrade a registered current-user ClipEX in place, without running its old uninstaller.
; Inputs: pinned Tauri NSIS hooks, the current user's product records and exact install paths.
; Outputs: safe opt-in to silent update; refuse collisions before payload or registry replacement.
!define CLIPEX_UPGRADE_DIR "${__FILEDIR__}"
Var ClipEXRegisteredUpgrade

; Tauri 2.12.6 has no .onInit hook. Its SetContext macro is called from
; .onInit before NSIS selects the GUI/silent branch. Preserve the template's
; currentUser/x64 shell and registry semantics, including for un.onInit.
!macroundef SetContext
!macro SetContext
  !if "${INSTALLMODE}" != "currentUser"
    !error "Review ClipEX upgrade hooks before changing NSIS install mode"
  !endif
  !if "${ARCH}" != "x64"
    !error "Review ClipEX upgrade hooks before changing NSIS architecture"
  !endif
  SetShellVarContext current
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
  !if "${__FUNCTION__}" == ".onInit"
    !insertmacro ClipEXAutoUpgrade
  !endif
!macroend

!macro ClipEXAutoUpgrade
  StrCpy $ClipEXRegisteredUpgrade 0
  ReadRegStr $0 HKCU "${MANUPRODUCTKEY}" ""
  ${If} $INSTDIR == "${PLACEHOLDER_INSTALL_DIR}"
    StrCpy $1 $0
  ${Else}
    StrCpy $1 $INSTDIR
  ${EndIf}
  ReadRegStr $2 HKCU "${UNINSTKEY}" "DisplayName"
  ReadRegStr $3 HKCU "${UNINSTKEY}" "Publisher"
  ReadRegStr $4 HKCU "${UNINSTKEY}" "UninstallString"
  ReadRegStr $5 HKCU "${UNINSTKEY}" "InstallLocation"
  ReadRegStr $6 HKCU "${UNINSTKEY}" "MainBinaryName"
  ReadRegStr $7 HKCU "${UNINSTKEY}" "DisplayVersion"
  ${If} $2 != ""
  ${OrIf} $3 != ""
  ${OrIf} $4 != ""
  ${OrIf} $5 != ""
  ${OrIf} $6 != ""
  ${OrIf} $7 != ""
    ${If} $0 == ""
    ${OrIf} $0 != $1
    ${OrIf} $2 != "${PRODUCTNAME}"
    ${OrIf} $3 != "${MANUFACTURER}"
    ${OrIf} $4 != '$\"$1\uninstall.exe$\"'
    ${OrIf} $5 != '$\"$1$\"'
    ${OrIf} $6 != "${MAINBINARYNAME}.exe"
    ${OrIf} $7 == ""
      MessageBox MB_ICONSTOP|MB_OK "ClipEX's existing installation registration does not match this installation directory. No program files were replaced." /SD IDOK
      SetErrorLevel 20
      Abort
    ${EndIf}
    ; Bypass the old uninstaller and leave existing shortcuts/autostart alone.
    StrCpy $INSTDIR $1
    SetSilent silent
    StrCpy $UpdateMode 1
    StrCpy $ClipEXRegisteredUpgrade 1
    ; Check before the template's SetOutPath can create the registered directory.
    !insertmacro ClipEXValidatePayload Probe
  ${Else}
    ; A path-only record remains after the stock uninstaller. Do not treat it
    ; as upgrade authorization or allow caller flags to suppress the fresh wizard.
    StrCpy $UpdateMode 0
  ${EndIf}
!macroend

; Disable Tauri's generic Restart Manager termination; ours matches the exact
; managed executable path and never terminates a same-name process elsewhere.
!macroundef CheckIfAppIsRunning
!macro CheckIfAppIsRunning executablePath productName
!macroend

!macro ClipEXValidatePayload action
  InitPluginsDir
  File "/oname=$PLUGINSDIR\clipex-upgrade.ps1" "${CLIPEX_UPGRADE_DIR}\upgrade.ps1"
  !ifdef CLIPEX_RELEASE_PAYLOAD
    File "/oname=$PLUGINSDIR\media-sidecar.lock.json" "${CLIPEX_UPGRADE_DIR}\..\media-sidecar.lock.json"
    !define /redef CLIPEX_RELEASE_ARG "-ReleasePayload"
  !else
    !define /redef CLIPEX_RELEASE_ARG ""
  !endif
  ; Pass the untrusted path as data, not as part of a command line.
  Push $9
  StrCpy $9 $INSTDIR
  System::Call 'kernel32::SetEnvironmentVariableW(w "CLIPEX_NSIS_INSTALL_DIR", w r9)i.r0'
  Pop $9
  ${If} $0 != 0
    nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\clipex-upgrade.ps1" -Action ${action} ${CLIPEX_RELEASE_ARG}'
    Pop $0
  ${Else}
    StrCpy $0 20
  ${EndIf}
  ${If} $0 != 0
    MessageBox MB_ICONSTOP|MB_OK "ClipEX could not safely ${action} its program files. Check the installation folder and close applications that are using these files. User data was not removed." /SD IDOK
    SetErrorLevel 20
    Abort
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; The stock template uses MainBinaryName as a deletion path. Never proceed
  ; with an unexpected value or with a second installation registered meanwhile.
  ReadRegStr $0 HKCU "${UNINSTKEY}" "MainBinaryName"
  ${If} $ClipEXRegisteredUpgrade == 1
  ${AndIf} $0 == "${MAINBINARYNAME}.exe"
    !insertmacro ClipEXValidatePayload Install
  ${ElseIf} $ClipEXRegisteredUpgrade == 0
  ${AndIf} $0 == ""
    !insertmacro ClipEXValidatePayload Fresh
  ${Else}
    MessageBox MB_ICONSTOP|MB_OK "ClipEX's installation registration changed. No program files were replaced." /SD IDOK
    SetErrorLevel 20
    Abort
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro ClipEXValidatePayload Verify
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro ClipEXValidatePayload Uninstall
!macroend

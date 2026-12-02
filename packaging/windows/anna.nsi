Unicode True

!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..\..\.build\win-stage"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\..\.build\AnnaSetup.exe"
!endif

Name "Anna ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Anna"
InstallDirRegKey HKCU "Software\Anna" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Anna"
!define NATIVE_HOST_NAME "com.r13v.anna.chrome"
!define CWS_EXTENSION_ID "ebljpjpjbodhhiecphcbddfcoaddlhjj"
!define MUI_ICON "..\..\crates\anna-win\anna.ico"
!define MUI_UNICON "..\..\crates\anna-win\anna.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\Anna.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Anna"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "Anna (required)" SecCore
  SectionIn RO

  ; Stop running Anna and Chrome host processes so updates replace binaries cleanly.
  nsExec::ExecToStack 'taskkill /F /IM Anna.exe /IM anna-chrome-host.exe'
  Pop $0
  Pop $1
  Sleep 400

  SetOutPath "$INSTDIR"
  File "${STAGE_DIR}\Anna.exe"
  File "${STAGE_DIR}\anna-chrome-host.exe"

  SetOutPath "$INSTDIR\bin"
  File "${STAGE_DIR}\bin\anna.exe"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\Anna" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "Anna"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\Anna.exe,0"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "Anna"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1

  SetOutPath "$INSTDIR"
  CreateShortcut "$SMPROGRAMS\Anna.lnk" "$INSTDIR\Anna.exe" "" "$INSTDIR\Anna.exe" 0

  ; Register Chrome/Edge Native Messaging host for the Chrome Web Store extension.
  CreateDirectory "$INSTDIR\ChromeNativeMessaging"
  nsExec::ExecToStack `powershell -NoProfile -NonInteractive -Command "$$m = @{ name = '${NATIVE_HOST_NAME}'; description = 'Anna Chrome companion'; path = '$INSTDIR\anna-chrome-host.exe'; type = 'stdio'; allowed_origins = @('chrome-extension://${CWS_EXTENSION_ID}/') } | ConvertTo-Json -Depth 4; [System.IO.File]::WriteAllText('$INSTDIR\ChromeNativeMessaging\${NATIVE_HOST_NAME}.json', ($$m + [char]10), [System.Text.UTF8Encoding]::new($$false))"`
  Pop $0
  Pop $1
  WriteRegStr HKCU "Software\Google\Chrome\NativeMessagingHosts\${NATIVE_HOST_NAME}" "" "$INSTDIR\ChromeNativeMessaging\${NATIVE_HOST_NAME}.json"
  WriteRegStr HKCU "Software\Microsoft\Edge\NativeMessagingHosts\${NATIVE_HOST_NAME}" "" "$INSTDIR\ChromeNativeMessaging\${NATIVE_HOST_NAME}.json"

  ; Append $INSTDIR\bin to User PATH safely (force array even for single-entry PATH).
  nsExec::ExecToStack `powershell -NoProfile -NonInteractive -Command "$$bin = '$INSTDIR\bin'; $$cur = [Environment]::GetEnvironmentVariable('Path', 'User'); $$parts = @(if ($$cur) { $$cur -split ';' | Where-Object { $$_ -ne '' } }); if ($$parts -notcontains $$bin) { [Environment]::SetEnvironmentVariable('Path', (($$parts + $$bin) -join ';'), 'User') }"`
  Pop $0
  Pop $1
SectionEnd

Section "Start Anna with Windows" SecAutostart
  ; Do not re-enable autostart during silent auto-updates (/S) if the user disabled it.
  IfSilent +2 0
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Anna" '"$INSTDIR\Anna.exe" --background'
SectionEnd

Section -Post
  IfSilent 0 +2
    Exec '"$INSTDIR\Anna.exe" --background'
SectionEnd

Section "Uninstall"
  nsExec::ExecToStack 'taskkill /F /IM Anna.exe /IM anna-chrome-host.exe'
  Pop $0
  Pop $1
  Sleep 400

  Delete "$SMPROGRAMS\Anna.lnk"
  Delete "$INSTDIR\Anna.exe"
  Delete "$INSTDIR\anna-chrome-host.exe"
  Delete "$INSTDIR\bin\anna.exe"
  Delete "$INSTDIR\ChromeNativeMessaging\${NATIVE_HOST_NAME}.json"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR\ChromeNativeMessaging"
  RMDir "$INSTDIR\bin"
  RMDir "$INSTDIR"

  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Anna"
  DeleteRegKey HKCU "Software\Google\Chrome\NativeMessagingHosts\${NATIVE_HOST_NAME}"
  DeleteRegKey HKCU "Software\Microsoft\Edge\NativeMessagingHosts\${NATIVE_HOST_NAME}"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\Anna"

  nsExec::ExecToStack `powershell -NoProfile -NonInteractive -Command "$$bin = '$INSTDIR\bin'; $$cur = [Environment]::GetEnvironmentVariable('Path', 'User'); if ($$cur) { $$next = @(($$cur -split ';') | Where-Object { $$_ -ne '' -and $$_ -ne $$bin }) -join ';'; [Environment]::SetEnvironmentVariable('Path', $$next, 'User') }"`
  Pop $0
  Pop $1
SectionEnd

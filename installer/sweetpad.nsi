; SweetPad per-user NSIS installer.
; Built with:
;   makensis -DVERSION=<ver> -DSRC_EXE=target\release\sweetpad.exe -DOUT_FILE=dist-release\sweetpad-<ver>-windows-amd64-setup.exe installer\sweetpad.nsi

Unicode true
ManifestDPIAware true

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef SRC_EXE
  !define SRC_EXE "..\target\release\sweetpad.exe"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist-release\sweetpad-${VERSION}-windows-amd64-setup.exe"
!endif

!define APP_NAME "SweetPad"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"

Name "${APP_NAME} ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "FileFunc.nsh"

!define MUI_ICON "..\assets\sweetpad.ico"
!define MUI_UNICON "..\assets\sweetpad.ico"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Install"
  SetShellVarContext current

  ; If launched by the in-app updater with /WAITPID=<pid>, wait up to 30 s for the running
  ; SweetPad process to exit before replacing sweetpad.exe.
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/WAITPID=" $R1
  IfErrors no_wait
    System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i $R1) p .r2'
    IntCmp $2 0 no_wait
    System::Call 'kernel32::WaitForSingleObject(p r2, i 30000) i .r3'
    System::Call 'kernel32::CloseHandle(p r2)'
  no_wait:

  SetOutPath "$INSTDIR"
  File "/oname=sweetpad.exe" "${SRC_EXE}"
  File "..\assets\sweetpad.ico"

  CreateShortCut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\sweetpad.exe" "" "$INSTDIR\sweetpad.ico"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "NathanGdS"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\sweetpad.exe"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1

  ClearErrors
  ${GetOptions} $R0 "/RELAUNCH" $R2
  IfErrors no_relaunch
    Exec '"$INSTDIR\sweetpad.exe"'
  no_relaunch:
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  ; Never touch %APPDATA%\SweetPad so user notes are preserved across uninstall.
  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  Delete "$INSTDIR\sweetpad.exe"
  Delete "$INSTDIR\sweetpad.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd

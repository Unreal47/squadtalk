!include "MUI2.nsh"

!ifndef APP_VERSION
  !define APP_VERSION "0.0.0-dev"
!endif

Name "SquadTalk"
OutFile "..\dist\SquadTalk-setup-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\SquadTalk"
RequestExecutionLevel user

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "SquadTalk (required)" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File /oname=SquadTalk.exe "..\dist\SquadTalk-windows-x64.exe"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\SquadTalk"
  CreateShortcut "$SMPROGRAMS\SquadTalk\SquadTalk.lnk" "$INSTDIR\SquadTalk.exe"
  CreateShortcut "$SMPROGRAMS\SquadTalk\Uninstall.lnk" "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "DisplayName" "SquadTalk"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "DisplayIcon" "$INSTDIR\SquadTalk.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "NoRepair" 1
SectionEnd

Section "Desktop shortcut" SecDesktop
  SetOutPath "$INSTDIR"
  CreateShortcut "$DESKTOP\SquadTalk.lnk" "$INSTDIR\SquadTalk.exe"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "Installs SquadTalk and creates Start Menu shortcuts."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Creates a SquadTalk shortcut on your Desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  Delete "$INSTDIR\SquadTalk.exe"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$INSTDIR\SquadTalk-windows-x64.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\SquadTalk\SquadTalk.lnk"
  Delete "$SMPROGRAMS\SquadTalk\Uninstall.lnk"
  RMDir "$SMPROGRAMS\SquadTalk"
  Delete "$DESKTOP\SquadTalk.lnk"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk"
SectionEnd
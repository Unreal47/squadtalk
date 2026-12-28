!include "MUI2.nsh"

Name "SquadTalk"
OutFile "..\dist\SquadTalk-setup-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\SquadTalk"
RequestExecutionLevel user

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "MainSection" SecMain
  SetOutPath "$INSTDIR"
  File "..\dist\SquadTalk-windows-x64.exe"
  Rename "$INSTDIR\SquadTalk-windows-x64.exe" "$INSTDIR\SquadTalk.exe"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\SquadTalk"
  CreateShortcut "$SMPROGRAMS\SquadTalk\SquadTalk.lnk" "$INSTDIR\SquadTalk.exe"
  CreateShortcut "$SMPROGRAMS\SquadTalk\Uninstall.lnk" "$INSTDIR\Uninstall.exe"
  CreateShortcut "$DESKTOP\SquadTalk.lnk" "$INSTDIR\SquadTalk.exe"

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "DisplayName" "SquadTalk"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\SquadTalk.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\SquadTalk\SquadTalk.lnk"
  Delete "$SMPROGRAMS\SquadTalk\Uninstall.lnk"
  RMDir "$SMPROGRAMS\SquadTalk"
  Delete "$DESKTOP\SquadTalk.lnk"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SquadTalk"
SectionEnd

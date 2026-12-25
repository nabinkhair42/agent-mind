; The Windows installer, made with NSIS (makensis) by on-mac.sh and build.ps1.
; Installs for one person, without an administrator, in %LOCALAPPDATA%\Programs\AgentMind. That path never changes.
; Needs: VERSION, APP (the folder with everything to install) and OUT (the installer to write).
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!include MUI2.nsh
!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\AgentMind"

Name "AgentMind"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\AgentMind"
BrandingText "AgentMind ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "AgentMind"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey FileDescription "AgentMind Setup"
VIAddVersionKey CompanyName "AgentMind contributors"
VIAddVersionKey LegalCopyright "MIT License"

!define MUI_ICON "..\icon\agentmind.ico"
!define MUI_UNICON "..\icon\agentmind.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "side.bmp"
!define MUI_FINISHPAGE_TITLE "AgentMind is installed"
!define MUI_FINISHPAGE_TEXT "It is in the Start menu. You can delete the file you downloaded."
!define MUI_FINISHPAGE_RUN "$INSTDIR\agentmind-desktop.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open AgentMind"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Did you add AgentMind to Claude Code? Then click Cancel, open AgentMind and remove the add-on first, in Settings > Providers. Your history and settings stay in the folder .agentmind of your user folder."
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Windows does not write over a program that runs, but it lets it be renamed. So an install never has to stop the AgentMind
; that runs, or the `agentmind` beside each open session. The next install deletes what was renamed.
!macro Aside NAME
    ${If} ${FileExists} "$INSTDIR\${NAME}"
        GetTempFileName $0 "$INSTDIR"
        Delete $0
        Rename "$INSTDIR\${NAME}" $0
        Delete $0
    ${EndIf}
!macroend

Function .onInit
    ${If} ${IsNativeIA32}
    ${OrIfNot} ${AtLeastWin10}
        MessageBox MB_OK|MB_ICONSTOP "AgentMind needs Windows 10 or later, 64-bit." /SD IDOK
        Abort
    ${EndIf}
FunctionEnd

Section "AgentMind" Main
    SetOutPath "$INSTDIR"
    Delete "$INSTDIR\ns*.tmp"
    !insertmacro Aside agentmind-desktop.exe
    !insertmacro Aside agentmind.exe
    File /r "${APP}/*"
    WriteUninstaller "$INSTDIR\uninstall.exe"
    CreateShortcut "$SMPROGRAMS\AgentMind.lnk" "$INSTDIR\agentmind-desktop.exe"

    WriteRegStr HKCU "${UNINSTALL}" DisplayName "AgentMind"
    WriteRegStr HKCU "${UNINSTALL}" DisplayVersion "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL}" DisplayIcon "$INSTDIR\agentmind-desktop.exe"
    WriteRegStr HKCU "${UNINSTALL}" Publisher "AgentMind contributors"
    WriteRegStr HKCU "${UNINSTALL}" InstallLocation "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL}" UninstallString '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL}" QuietUninstallString '"$INSTDIR\uninstall.exe" /S'
    SectionGetSize ${Main} $0
    WriteRegDWORD HKCU "${UNINSTALL}" EstimatedSize $0
    WriteRegDWORD HKCU "${UNINSTALL}" NoModify 1
    WriteRegDWORD HKCU "${UNINSTALL}" NoRepair 1
SectionEnd

Section Uninstall
    ; Windows does not delete a program that runs.
    again:
    ClearErrors
    Delete "$INSTDIR\agentmind-desktop.exe"
    ${If} ${Errors}
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "AgentMind is still running. Quit it with its icon beside the clock, then click Retry." /SD IDCANCEL IDRETRY again
        SetErrorLevel 1
        Abort
    ${EndIf}
    ; An open session can still run this one.
    ClearErrors
    Delete "$INSTDIR\agentmind.exe"
    ${If} ${Errors}
        GetTempFileName $0
        Delete $0
        Rename "$INSTDIR\agentmind.exe" $0
    ${EndIf}
    ; Only what the installer and the updates wrote. The person's own data is not here.
    Delete "$INSTDIR\ns*.tmp"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\*.html"
    Delete "$INSTDIR\*-OFL.txt"
    Delete "$INSTDIR\uninstall.exe"
    RMDir /r "$INSTDIR\claude-mod"
    RMDir "$INSTDIR"
    RMDir /r "$INSTDIR\..\.agentmind-update"
    Delete "$SMPROGRAMS\AgentMind.lnk"
    DeleteRegKey HKCU "${UNINSTALL}"
SectionEnd

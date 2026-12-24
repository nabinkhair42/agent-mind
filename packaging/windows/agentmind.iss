; Inno Setup script, run by build.ps1.
; Installs for one person, without an administrator, in %LOCALAPPDATA%\Programs\AgentMind. That path never changes.

[Setup]
; Never change this id: Windows uses it to recognize an update.
AppId={{44E4F412-C357-4734-9764-069823F40E29}
AppName=AgentMind
AppVersion={#Version}
AppPublisher=AgentMind contributors
DefaultDirName={autopf}\AgentMind
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SourceDir=..\..
OutputBaseFilename=AgentMind-{#Version}-x64
SetupIconFile=packaging\icon\agentmind.ico
UninstallDisplayIcon={app}\agentmind.ico

[Files]
Source: "{#Programs}\agentmind-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\agentmind.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "crates\messaging\claude-mod\.claude-plugin\*"; DestDir: "{app}\claude-mod\.claude-plugin"; Flags: ignoreversion
Source: "crates\messaging\claude-mod\hooks\*"; DestDir: "{app}\claude-mod\hooks"; Flags: ignoreversion recursesubdirs
Source: "packaging\icon\agentmind.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "packaging\THIRD-PARTY-LICENSES.html"; DestDir: "{app}"; Flags: ignoreversion
Source: "crates\desktop\fonts\*-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RustNotice}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\AgentMind"; Filename: "{app}\agentmind-desktop.exe"; IconFilename: "{app}\agentmind.ico"

[Run]
Filename: "{app}\agentmind-desktop.exe"; Description: "Open AgentMind"; Flags: nowait postinstall skipifsilent

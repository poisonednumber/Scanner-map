; Inno Setup 6. Built by the release workflow:  iscc /DVersion=3.0.0 packaging\windows\scanner-map.iss
; Installs for the current user, so neither installing nor one-click updates need administrator rights.
#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{6E0D9C1B-6B1C-4C53-9E0E-2F3B7E8D5A31}
AppName=Scanner Map
AppVersion={#Version}
AppPublisher=Scanner Map
AppPublisherURL=https://github.com/poisonednumber/Scanner-map
DefaultDirName={localappdata}\Programs\Scanner Map
DefaultGroupName=Scanner Map
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\target\installer
OutputBaseFilename=ScannerMap-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\scanner-map.exe

[Tasks]
Name: "autostart"; Description: "Start Scanner Map when I sign in (recommended)"
Name: "desktopicon"; Description: "Put an icon on the desktop"

[Files]
Source: "..\..\target\release\scanner-map.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"
Source: "..\..\THIRD-PARTY.md"; DestDir: "{app}"

[INI]
Filename: "{app}\Open Scanner Map.url"; Section: "InternetShortcut"; Key: "URL"; String: "http://localhost:3000"

[Icons]
Name: "{group}\Open Scanner Map"; Filename: "{app}\Open Scanner Map.url"
Name: "{group}\Start Scanner Map"; Filename: "{app}\scanner-map.exe"
Name: "{autodesktop}\Scanner Map"; Filename: "{app}\Open Scanner Map.url"; Tasks: desktopicon

[Run]
Filename: "{app}\scanner-map.exe"; Parameters: "service install"; StatusMsg: "Starting Scanner Map..."; Tasks: autostart; Flags: runhidden waituntilterminated
Filename: "http://localhost:3000"; Description: "Open Scanner Map"; Tasks: autostart; Flags: postinstall shellexec nowait skipifsilent
Filename: "{app}\scanner-map.exe"; Description: "Start Scanner Map"; Tasks: not autostart; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{app}\scanner-map.exe"; Parameters: "service remove"; RunOnceId: "service"; Flags: runhidden

[UninstallDelete]
Type: files; Name: "{app}\Open Scanner Map.url"
Type: files; Name: "{app}\scanner-map.old"
Type: files; Name: "{app}\scanner-map.old-*"
Type: files; Name: "{app}\scanner-map.failed"

[Code]
// A running copy holds the file open: stop it before replacing.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\scanner-map.exe')) then
  begin
    Exec('schtasks.exe', '/End /TN "Scanner Map"', '', SW_HIDE, ewWaitUntilTerminated, Code);
    Sleep(4000);
  end;
  Result := '';
end;

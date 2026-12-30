; The installer of Aurora Agent, for the person who runs it only (no administrator).
;   ISCC.exe /DSource=<packed program> /DVersion=<x.y.z> /DOut=<folder> /DIcon=<file.ico> AuroraAgent.iss
; `scripts/build-installer.ps1` does it.
; It puts the program in its folder and nothing else: it moves and merges no data of an
; older Aurora, and changes no PATH, no start-up entry and no right-click menu (those
; have their own buttons in Settings). Uninstalling leaves the person's folder,
; %USERPROFILE%\.aurora-agent, alone.
#ifndef Source
  #error Source is missing
#endif
#ifndef Version
  #error Version is missing
#endif

[Setup]
AppId={{B1D7A4E3-2F5C-4C86-9A1E-7C3E5A90D642}
AppName=Aurora Agent
AppVersion={#Version}
AppPublisher=Aurora Labs
DefaultDirName={localappdata}\Programs\Aurora Agent
DisableDirPage=auto
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
; Inno switches Windows' RedirectionGuard on for itself, and everything it starts
; inherits it for good: Aurora opened from the last page, then every shell the agent
; opens. Those could not follow a link made without administrator rights, which is
; every package in a pnpm `node_modules` ("untrusted mount point", 2026-12-28). It
; guards an installer that runs as administrator; this one never does.
RedirectionGuard=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#Out}
OutputBaseFilename=Aurora-Agent-Setup-{#Version}
SetupIconFile={#Icon}
UninstallDisplayIcon={app}\AuroraAgent.exe
WizardStyle=modern
Compression=lzma2/fast
SolidCompression=no
LZMAUseSeparateProcess=yes
LZMANumBlockThreads=8
; An open window of this program is closed first.
CloseApplications=yes
CloseApplicationsFilter=AuroraAgent.exe,AuroraAgent.dll
RestartApplications=no

[InstallDelete]
; Files of an older version that the new one no longer has.
Type: filesandordirs; Name: "{app}\locales"
Type: filesandordirs; Name: "{app}\devices"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Excludes: "*.lnk"; Flags: ignoreversion recursesubdirs createallsubdirs

[Tasks]
Name: desktop; Description: "Put an icon on the desktop"

[Icons]
Name: "{autoprograms}\Aurora Agent"; Filename: "{app}\AuroraAgent.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Aurora Agent"; Filename: "{app}\AuroraAgent.exe"; WorkingDir: "{app}"; Tasks: desktop

[Run]
Filename: "{app}\AuroraAgent.exe"; Description: "Open Aurora Agent"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\aurora.old-*.exe"

[Code]
// Other programs keep `aurora.exe mcp` and `aurora.exe events` open for as long as they
// run (Claude Code does), so an update found the file in use and stopped with "Access is
// denied". A running program can be renamed: it goes on, and the new one takes its name.
procedure CurStepChanged(CurStep: TSetupStep);
var
  Folder, Command: String;
  Found: TFindRec;
begin
  if CurStep <> ssInstall then
    exit;
  Folder := ExpandConstant('{app}\');
  // Those of earlier updates; one that still runs stays until the next.
  if FindFirst(Folder + 'aurora.old-*.exe', Found) then
  try
    repeat
      DeleteFile(Folder + Found.Name);
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
  Command := Folder + 'aurora.exe';
  if FileExists(Command) and not DeleteFile(Command) then
    if not RenameFile(Command, Folder + 'aurora.old-' + GetDateTimeString('yyyymmddhhnnss', #0, #0) + '.exe') then
      Log('aurora.exe is in use and could not be moved aside');
end;

; Installer for Windows. Built by packaging/windows.ps1, tested by tests/windows-installer.ps1.
; It installs for the current user only: no administrator needed, and the app can update itself.
#ifndef Version
  #error Build this with packaging/windows.ps1
#endif

[Setup]
; never change the AppId: Windows recognises an installed version by it (also in src/platform/windows.rs)
AppId={{6B0F6D3B-5C0E-4E52-9A2D-0C1F4E7B8A35}
AppName=OpenGameBar
AppVersion={#Version}
AppVerName=OpenGameBar
AppPublisher=OpenGameBar
AppPublisherURL=https://github.com/FDK45/opengamebar
AppSupportURL=https://github.com/FDK45/opengamebar/issues
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DefaultDirName={code:PortableFolder|{localappdata}\Programs\OpenGameBar}
DisableProgramGroupPage=yes
; the app is asked to quit in PrepareToInstall, so that it puts all volumes back first
CloseApplications=no
; the app has its own switch for autostart, so an old choice must not come back with an update
UsePreviousTasks=no
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\opengamebar.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
OutputDir={#Out}
OutputBaseFilename={#Name}

[Languages]
Name: en; MessagesFile: "compiler:Default.isl"
Name: de; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
en.Autostart=Start with Windows, quietly in the tray
de.Autostart=Mit Windows starten, unauffällig neben der Uhr
en.Filter=Noise filter for the microphone (optional):
de.Filter=Rauschfilter für das Mikrofon (freiwillig):
en.Cable=Also install VB-CABLE, a virtual audio cable by VB-Audio. It is donationware: www.vb-cable.com. Needs administrator rights and a restart. Check your default sound device afterwards.
de.Cable=Auch VB-CABLE installieren, ein virtuelles Audiokabel von VB-Audio. Es ist Donationware: www.vb-cable.com. Braucht Administratorrechte und einen Neustart. Prüfe danach dein Standard-Audiogerät.
en.StillRunning=OpenGameBar is still running. Quit it with a right click on its icon next to the clock, then try again.
de.StillRunning=OpenGameBar läuft noch. Beende es mit einem Rechtsklick auf das Symbol neben der Uhr und versuche es dann noch einmal.
en.DeleteSettings=Also delete your settings, shortcuts and rules?
de.DeleteSettings=Auch deine Einstellungen, Tastenkürzel und Regeln löschen?

[Tasks]
Name: autostart; Description: "{cm:Autostart}"; Flags: unchecked
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: cable; Description: "{cm:Cable}"; GroupDescription: "{cm:Filter}"; Flags: unchecked; Check: CableIsMissing

[Files]
Source: "{#Programs}\opengamebar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\ogb.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\AGENTS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
; the complete, unchanged package, as VB-Audio's licence asks: https://vb-audio.com/Services/licensing.htm
Source: "{#Cable}\*"; DestDir: "{tmp}\cable"; Flags: recursesubdirs deleteafterinstall; Tasks: cable

[Icons]
; the app keeps this one up to date itself, so it must have the same name
Name: "{userprograms}\OpenGameBar"; Filename: "{app}\opengamebar.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\OpenGameBar"; Filename: "{app}\opengamebar.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
; the same value as the switch in the app
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "OpenGameBar"; ValueData: """{app}\opengamebar.exe"" --tray"; Tasks: autostart

[Run]
; VB-Audio's own window, so that everyone sees whose driver it is
Filename: "{tmp}\cable\VBCABLE_Setup_x64.exe"; Verb: runas; Flags: shellexec waituntilterminated; Tasks: cable
Filename: "{app}\opengamebar.exe"; Description: "{cm:LaunchProgram,OpenGameBar}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\opengamebar.exe"; Parameters: "--tray"; Flags: nowait; Check: RestartQuietly

[UninstallRun]
Filename: "{app}\ogb.exe"; Parameters: "restore"; Flags: runhidden; RunOnceId: "restore"
Filename: "{app}\ogb.exe"; Parameters: "disconnect-cs2"; Flags: runhidden; RunOnceId: "cs2"

[UninstallDelete]
; left over from updates
Type: files; Name: "{app}\opengamebar.exe.old*"
Type: files; Name: "{app}\ogb.exe.old*"
Type: files; Name: "{app}\README.md.old*"
Type: files; Name: "{app}\AGENTS.md.old*"
Type: files; Name: "{app}\LICENSE.old*"
Type: filesandordirs; Name: "{app}\update-*-*.tmp"
Type: files; Name: "{app}\config.*.tmp"

[Code]
const
  WM_CLOSE = $0010;
  RUN_KEY = 'Software\Microsoft\Windows\CurrentVersion\Run';
var
  WasRunning: Boolean;

function IsUsed(Folder: String): Boolean;
begin
  Result := (Folder <> '') and FileExists(Folder + '\config.json') and FileExists(Folder + '\opengamebar.exe');
end;

{ The program that starts with Windows, or nothing. The value looks like "C:\folder\opengamebar.exe" --tray }
function AutostartProgram: String;
begin
  Result := '';
  if RegQueryStringValue(HKCU, RUN_KEY, 'OpenGameBar', Result) then
  begin
    StringChangeEx(Result, ' --tray', '', True);
    Result := RemoveQuotes(Trim(Result));
  end;
end;

{ The unpacked version is taken over where it is, so that its settings stay. }
function PortableFolder(Default: String): String;
var
  Shell, Link: Variant;
  Folder: String;
begin
  Result := Default;
  Folder := ExtractFileDir(AutostartProgram);
  if IsUsed(Folder) then
    Result := Folder;
  if not FileExists(ExpandConstant('{userprograms}\OpenGameBar.lnk')) then
    Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Link := Shell.CreateShortcut(ExpandConstant('{userprograms}\OpenGameBar.lnk'));
    Folder := ExtractFileDir(Link.TargetPath);
    if IsUsed(Folder) then
      Result := Folder;
  except
  end;
end;

function CableIsMissing: Boolean;
var
  Locator, Service, Found: Variant;
begin
  Result := True;
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\cimv2');
    Found := Service.ExecQuery('SELECT Name FROM Win32_SoundDevice WHERE Name LIKE ''%VB-Audio Virtual Cable%''');
    Result := Found.Count = 0;
  except
  end;
end;

{ Quits the app the way its own menu does. False if it is still there after ten seconds. }
function QuitApp: Boolean;
var
  Tray: HWND;
  Round: Integer;
begin
  WasRunning := CheckForMutexes('OpenGameBarApp');
  Result := not WasRunning;
  if Result then
    Exit;
  Tray := FindWindowByClassName('OpenGameBarTray');
  if Tray <> 0 then
    PostMessage(Tray, WM_CLOSE, 0, 0);
  for Round := 1 to 50 do
  begin
    Sleep(200);
    if not CheckForMutexes('OpenGameBarApp') then
    begin
      Sleep(500);
      Result := True;
      Exit;
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not QuitApp then
    Result := CustomMessage('StillRunning');
end;

function RestartQuietly: Boolean;
begin
  Result := WizardSilent and WasRunning;
end;

{ Whoever had it start with Windows from another folder gets the installed one. }
procedure CurStepChanged(Step: TSetupStep);
begin
  if (Step = ssPostInstall) and (AutostartProgram <> '') then
    RegWriteStringValue(HKCU, RUN_KEY, 'OpenGameBar', '"' + ExpandConstant('{app}\opengamebar.exe') + '" --tray');
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  { after the question whether to uninstall, before anything is deleted }
  if (Step = usAppMutexCheck) and not QuitApp then
  begin
    if not UninstallSilent then
      MsgBox(CustomMessage('StillRunning'), mbError, MB_OK);
    Abort;
  end;
  if Step <> usPostUninstall then
    Exit;
  { the switch in the app may have written it }
  if CompareText(AutostartProgram, ExpandConstant('{app}\opengamebar.exe')) = 0 then
    RegDeleteValue(HKCU, RUN_KEY, 'OpenGameBar');
  if FileExists(ExpandConstant('{app}\config.json')) and not UninstallSilent then
    if MsgBox(CustomMessage('DeleteSettings'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    begin
      DeleteFile(ExpandConstant('{app}\config.json'));
      DeleteFile(ExpandConstant('{app}\config.broken.json'));
      { otherwise kept: volumes of closed programs that a new installation can still put back }
      DeleteFile(ExpandConstant('{app}\undo.json'));
      RemoveDir(ExpandConstant('{app}'));
    end;
end;

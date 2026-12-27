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
; Inno Setup has no Chinese of its own, so that stays English
Name: es; MessagesFile: "compiler:Languages\Spanish.isl"
Name: pt; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: fr; MessagesFile: "compiler:Languages\French.isl"
Name: ru; MessagesFile: "compiler:Languages\Russian.isl"
Name: pl; MessagesFile: "compiler:Languages\Polish.isl"
Name: tr; MessagesFile: "compiler:Languages\Turkish.isl"

[CustomMessages]
en.Autostart=Start with Windows, quietly in the tray
de.Autostart=Mit Windows starten, unauffällig neben der Uhr
es.Autostart=Iniciar con Windows, discreto junto al reloj
pt.Autostart=Iniciar com o Windows, discreto ao lado do relógio
fr.Autostart=Démarrer avec Windows, discrètement près de l’horloge
ru.Autostart=Запускать вместе с Windows, незаметно рядом с часами
pl.Autostart=Uruchamiaj z Windows, dyskretnie obok zegara
tr.Autostart=Windows ile başlat, saatin yanında sessizce
en.XboxBar=Xbox Game Bar of Windows:
en.XboxRemove=Remove it, so that Win+G no longer opens it (without its recording, widgets and Xbox chat; it can come back in the settings or from the Microsoft Store)
en.XboxOff=Only turn off its recording and controller button
en.XboxKeep=Leave it as it is
de.XboxBar=Xbox Game Bar von Windows:
de.XboxRemove=Entfernen, damit Win+G sie nicht mehr öffnet (ihre Aufnahme, Widgets und der Xbox-Chat fallen weg; zurück geht es in den Einstellungen oder über den Microsoft Store)
de.XboxOff=Nur Aufnahme und Controller-Taste ausschalten
de.XboxKeep=So lassen, wie sie ist
es.XboxBar=Xbox Game Bar de Windows:
es.XboxRemove=Quitarla, para que Win+G ya no la abra (sin su grabación, widgets ni chat de Xbox; se recupera en los ajustes o desde Microsoft Store)
es.XboxOff=Desactivar solo la grabación y el botón del mando
es.XboxKeep=Dejarla como está
pt.XboxBar=Xbox Game Bar do Windows:
pt.XboxRemove=Remover, para que Win+G não a abra mais (sem gravação, widgets e chat do Xbox; volta pelas configurações ou pela Microsoft Store)
pt.XboxOff=Desligar só a gravação e o botão do controle
pt.XboxKeep=Deixar como está
fr.XboxBar=Xbox Game Bar de Windows :
fr.XboxRemove=La supprimer, pour que Win+G ne l’ouvre plus (sans son enregistrement, ses widgets et le chat Xbox ; retour possible dans les réglages ou depuis le Microsoft Store)
fr.XboxOff=Désactiver seulement l’enregistrement et le bouton de la manette
fr.XboxKeep=La laisser telle quelle
ru.XboxBar=Xbox Game Bar в Windows:
ru.XboxRemove=Удалить, чтобы Win+G её больше не открывала (без записи, виджетов и чата Xbox; вернуть можно в настройках или из Microsoft Store)
ru.XboxOff=Выключить только запись и кнопку геймпада
ru.XboxKeep=Оставить как есть
pl.XboxBar=Xbox Game Bar systemu Windows:
pl.XboxRemove=Usuń, aby Win+G już go nie otwierało (bez nagrywania, widżetów i czatu Xbox; powrót w ustawieniach lub z Microsoft Store)
pl.XboxOff=Wyłącz tylko nagrywanie i przycisk kontrolera
pl.XboxKeep=Zostaw bez zmian
tr.XboxBar=Windows'un Xbox Game Bar'ı:
tr.XboxRemove=Kaldır, böylece Win+G artık onu açmaz (kaydı, widget'ları ve Xbox sohbeti de gider; ayarlardan veya Microsoft Store'dan geri gelir)
tr.XboxOff=Yalnızca kaydı ve oyun kolu düğmesini kapat
tr.XboxKeep=Olduğu gibi bırak
en.Filter=Noise filter for the microphone (optional):
de.Filter=Rauschfilter für das Mikrofon (freiwillig):
es.Filter=Filtro de ruido para el micrófono (opcional):
pt.Filter=Filtro de ruído para o microfone (opcional):
fr.Filter=Filtre antibruit pour le micro (facultatif) :
ru.Filter=Шумоподавление для микрофона (по желанию):
pl.Filter=Filtr szumów dla mikrofonu (opcjonalnie):
tr.Filter=Mikrofon için gürültü filtresi (isteğe bağlı):
en.Cable=Set up the virtual microphone for it (driver VB-CABLE by VB-Audio, donationware: www.vb-cable.com). Windows asks for permission.
de.Cable=Virtuelles Mikrofon dafür einrichten (Treiber VB-CABLE von VB-Audio, Donationware: www.vb-cable.com). Windows fragt um Erlaubnis.
es.Cable=Configurar el micrófono virtual para ello (controlador VB-CABLE de VB-Audio, donationware: www.vb-cable.com). Windows pide permiso.
pt.Cable=Configurar o microfone virtual para isso (driver VB-CABLE da VB-Audio, donationware: www.vb-cable.com). O Windows pede permissão.
fr.Cable=Installer le micro virtuel nécessaire (pilote VB-CABLE de VB-Audio, donationware : www.vb-cable.com). Windows demande l’autorisation.
ru.Cable=Настроить для этого виртуальный микрофон (драйвер VB-CABLE от VB-Audio, donationware: www.vb-cable.com). Windows спросит разрешение.
pl.Cable=Skonfiguruj potrzebny wirtualny mikrofon (sterownik VB-CABLE firmy VB-Audio, donationware: www.vb-cable.com). Windows zapyta o zgodę.
tr.Cable=Bunun için sanal mikrofonu kur (VB-Audio VB-CABLE sürücüsü, donationware: www.vb-cable.com). Windows izin ister.
en.StillRunning=OpenGameBar is still running. Quit it with a right click on its icon next to the clock, then try again.
de.StillRunning=OpenGameBar läuft noch. Beende es mit einem Rechtsklick auf das Symbol neben der Uhr und versuche es dann noch einmal.
es.StillRunning=OpenGameBar sigue abierto. Ciérralo con un clic derecho en su icono junto al reloj y vuelve a intentarlo.
pt.StillRunning=O OpenGameBar ainda está aberto. Feche-o com um clique direito no ícone ao lado do relógio e tente de novo.
fr.StillRunning=OpenGameBar est encore ouvert. Quitte-le par un clic droit sur son icône près de l’horloge, puis réessaie.
ru.StillRunning=OpenGameBar ещё запущен. Закрой его правым кликом по значку рядом с часами и попробуй снова.
pl.StillRunning=OpenGameBar nadal działa. Zamknij go prawym przyciskiem na ikonie obok zegara i spróbuj ponownie.
tr.StillRunning=OpenGameBar hâlâ açık. Saatin yanındaki simgesine sağ tıklayıp kapat ve yeniden dene.
en.RemoveCable=Also remove the virtual microphone (VB-CABLE by VB-Audio) that OpenGameBar set up?
de.RemoveCable=Auch das virtuelle Mikrofon (VB-CABLE von VB-Audio) entfernen, das OpenGameBar eingerichtet hat?
es.RemoveCable=¿Quitar también el micrófono virtual (VB-CABLE de VB-Audio) que configuró OpenGameBar?
pt.RemoveCable=Remover também o microfone virtual (VB-CABLE da VB-Audio) que o OpenGameBar configurou?
fr.RemoveCable=Supprimer aussi le micro virtuel (VB-CABLE de VB-Audio) installé par OpenGameBar ?
ru.RemoveCable=Удалить также виртуальный микрофон (VB-CABLE от VB-Audio), который настроил OpenGameBar?
pl.RemoveCable=Usunąć też wirtualny mikrofon (VB-CABLE firmy VB-Audio) skonfigurowany przez OpenGameBar?
tr.RemoveCable=OpenGameBar’ın kurduğu sanal mikrofon (VB-Audio VB-CABLE) da kaldırılsın mı?
en.CableStays=The virtual microphone was not removed. Its own setup can do that: www.vb-cable.com
de.CableStays=Das virtuelle Mikrofon wurde nicht entfernt. Das geht auch mit dem Installationsprogramm von www.vb-cable.com
es.CableStays=El micrófono virtual no se quitó. Su propio instalador puede hacerlo: www.vb-cable.com
pt.CableStays=O microfone virtual não foi removido. O próprio instalador dele pode fazer isso: www.vb-cable.com
fr.CableStays=Le micro virtuel n’a pas été supprimé. Son propre programme d’installation peut le faire : www.vb-cable.com
ru.CableStays=Виртуальный микрофон не удалён. Это может сделать его установщик: www.vb-cable.com
pl.CableStays=Wirtualny mikrofon nie został usunięty. Może to zrobić jego własny instalator: www.vb-cable.com
tr.CableStays=Sanal mikrofon kaldırılmadı. Kendi kurulum programı bunu yapabilir: www.vb-cable.com
en.DeleteSettings=Also delete your settings, shortcuts and rules?
de.DeleteSettings=Auch deine Einstellungen, Tastenkürzel und Regeln löschen?
es.DeleteSettings=¿Borrar también tus ajustes, atajos y reglas?
pt.DeleteSettings=Apagar também suas configurações, atalhos e regras?
fr.DeleteSettings=Supprimer aussi tes réglages, raccourcis et règles ?
ru.DeleteSettings=Удалить также твои настройки, сочетания клавиш и правила?
pl.DeleteSettings=Usunąć też twoje ustawienia, skróty i reguły?
tr.DeleteSettings=Ayarların, kısayolların ve kuralların da silinsin mi?

[Tasks]
Name: autostart; Description: "{cm:Autostart}"; Flags: unchecked
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
; see CurPageChanged for when the last one is chosen
Name: xboxremove; Description: "{cm:XboxRemove}"; GroupDescription: "{cm:XboxBar}"; Check: MayAskXboxBar; Flags: exclusive
Name: xboxoff; Description: "{cm:XboxOff}"; GroupDescription: "{cm:XboxBar}"; Check: MayAskXboxBar; Flags: exclusive unchecked
Name: xboxkeep; Description: "{cm:XboxKeep}"; GroupDescription: "{cm:XboxBar}"; Check: MayAskXboxBar; Flags: exclusive unchecked
Name: cable; Description: "{cm:Cable}"; GroupDescription: "{cm:Filter}"; Flags: unchecked; Check: CableIsMissing

[Files]
Source: "{#Programs}\opengamebar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\ogb.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\AGENTS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
; the unchanged package of VB-Audio, for the noise filter: https://vb-audio.com/Services/licensing.htm
Source: "{#Programs}\VB-CABLE.zip"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; the app keeps this one up to date itself, so it must have the same name
Name: "{userprograms}\OpenGameBar"; Filename: "{app}\opengamebar.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\OpenGameBar"; Filename: "{app}\opengamebar.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
; the same value as the switch in the app
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "OpenGameBar"; ValueData: """{app}\opengamebar.exe"" --tray"; Tasks: autostart

[Run]
; the app remembers how it was
Filename: "{app}\ogb.exe"; Parameters: "xbox-bar remove"; Flags: runhidden waituntilterminated; Tasks: xboxremove
Filename: "{app}\ogb.exe"; Parameters: "xbox-bar off"; Flags: runhidden waituntilterminated; Tasks: xboxoff
; without a window; Windows asks for permission and names VB-Audio's setup
Filename: "{app}\ogb.exe"; Parameters: "cable install"; Flags: runhidden waituntilterminated; Tasks: cable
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
Type: files; Name: "{app}\VB-CABLE.zip"
Type: files; Name: "{app}\VB-CABLE.zip.old*"
Type: filesandordirs; Name: "{app}\update-*-*.tmp"
Type: files; Name: "{app}\config.*.tmp"

[Code]
const
  WM_CLOSE = $0010;
  RUN_KEY = 'Software\Microsoft\Windows\CurrentVersion\Run';
var
  WasRunning: Boolean;
  XboxBarAsked: Boolean;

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

function XboxBarIsThere: Boolean;
var
  Names: TArrayOfString;
  I: Integer;
begin
  Result := False;
  if RegGetSubkeyNames(HKCU, 'Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages', Names) then
    for I := 0 to GetArrayLength(Names) - 1 do
      if Pos('microsoft.xboxgamingoverlay_', Lowercase(Names[I])) = 1 then
        Result := True;
end;

{ One of them is chosen beforehand, so a quiet installation or update leaves them out unless named. }
function MayAskXboxBar: Boolean;
begin
  if WizardSilent then
    Result := Pos('xbox', Lowercase(ExpandConstant('{param:TASKS}'))) > 0
  else
    Result := XboxBarIsThere;
end;

{ An update does not ask to change what was decided before. The Ryzen 9 with 3D cache has two
  kinds of cores, and its driver learns from the bar what a game is. }
function BetterKeepXboxBar: Boolean;
var
  Processor: String;
begin
  Result := RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6B0F6D3B-5C0E-4E52-9A2D-0C1F4E7B8A35}_is1');
  if RegQueryStringValue(HKLM, 'HARDWARE\DESCRIPTION\System\CentralProcessor\0', 'ProcessorNameString', Processor) then
    if (Pos('Ryzen 9', Processor) > 0) and (Pos('X3D', Processor) > 0) then
      Result := True;
end;

procedure CurPageChanged(Page: Integer);
begin
  if (Page = wpSelectTasks) and not XboxBarAsked then
  begin
    XboxBarAsked := True;
    if BetterKeepXboxBar and MayAskXboxBar then
      WizardSelectTasks('xboxkeep');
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

{ Only what OpenGameBar set up itself; whoever had VB-CABLE before keeps it. }
function CableIsOurs: Boolean;
var
  Text: AnsiString;
begin
  Result := LoadStringFromFile(ExpandConstant('{app}\config.json'), Text) and (Pos('"cable_by_us": true', String(Text)) > 0);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Code: Integer;
begin
  { after the question whether to uninstall, before anything is deleted }
  if (Step = usAppMutexCheck) and not QuitApp then
  begin
    if not UninstallSilent then
      MsgBox(CustomMessage('StillRunning'), mbError, MB_OK);
    Abort;
  end;
  if (Step = usUninstall) and CableIsOurs then
    if UninstallSilent or (MsgBox(CustomMessage('RemoveCable'), mbConfirmation, MB_YESNO) = IDYES) then
      if (not Exec(ExpandConstant('{app}\ogb.exe'), 'cable remove', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0)) and not UninstallSilent then
        MsgBox(CustomMessage('CableStays'), mbError, MB_OK);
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

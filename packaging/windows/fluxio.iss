; The installer of Fluxio for Windows, compiled by scripts/make-setup.sh, which gives Version, Build and
; Licenses.
#define Address "https://github.com/suiXz/fluxio"

[Setup]
; Never change it: Windows would take the next version for another app.
AppId={{DAA4764A-7CD6-49A0-973D-1CBCE748FCDF}
AppName=Fluxio
AppVersion={#Version}
AppPublisher=suiXz
AppPublisherURL={#Address}
AppUpdatesURL={#Address}/releases
UninstallDisplayName=Fluxio
UninstallDisplayIcon={app}\fluxio.exe
VersionInfoVersion={#Version}
SourceDir=..\..
OutputBaseFilename=Fluxio-{#Version}-x64-setup
SetupArchitecture=x64
MinVersion=10.0
; For this account only: nobody has to know the password of an administrator.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Fluxio
; One page asks everything.
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ShowLanguageDialog=no
WizardStyle=modern dynamic
WizardImageFile=packaging\windows\side.png
WizardSmallImageFile=packaging\icon.png
SetupIconFile=crates\fluxio-app\assets\icon.ico
Compression=lzma2/ultra64
SolidCompression=yes
; The terminals learn that the PATH has changed.
ChangesEnvironment=yes
; A Fluxio opened by the last page would be guarded too, and could not open a folder through a junction.
RedirectionGuard=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Messages]
en.WizardSelectTasks=Install Fluxio
fr.WizardSelectTasks=Installer Fluxio
en.SelectTasksDesc=For this account only, without the password of an administrator.
fr.SelectTasksDesc=Pour ce compte seulement, sans mot de passe d’administrateur.
en.FinishedLabel=Fluxio is in the Start menu.
fr.FinishedLabel=Fluxio est dans le menu Démarrer.

[CustomMessages]
en.Place=Fluxio goes into this folder:%n%1%n%nTo remove it: Windows Settings, Apps.
fr.Place=Fluxio s’installe dans ce dossier :%n%1%n%nPour le retirer : Paramètres de Windows, Applications.
en.Desktop=Shortcut on the desktop
fr.Desktop=Raccourci sur le bureau
en.Command=fluxio command in the terminal
fr.Command=Commande fluxio dans le terminal
en.CommandReady=The fluxio command works from the next terminal you open.
fr.CommandReady=La commande fluxio marche dès le prochain terminal ouvert.
en.StillOpen=Fluxio is open. Close it, then try again.
fr.StillOpen=Fluxio est ouvert. Il faut le fermer, puis réessayer.

[Tasks]
Name: "desktop"; Description: "{cm:Desktop}"; Flags: unchecked
Name: "command"; Description: "{cm:Command}"

[InstallDelete]
Type: files; Name: "{autodesktop}\Fluxio.lnk"; Tasks: not desktop

[Files]
Source: "{#Build}\fluxio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Build}\fluxio-command.exe"; DestDir: "{app}\bin"; DestName: "fluxio.exe"; Flags: ignoreversion
Source: "{#Licenses}"; DestDir: "{app}"; DestName: "licenses.txt"; Flags: ignoreversion

[Icons]
; What Fluxio opens starts where Fluxio did: not in its own folder, which could not be removed then.
Name: "{autoprograms}\Fluxio"; Filename: "{app}\fluxio.exe"; WorkingDir: "{%USERPROFILE}"
Name: "{autodesktop}\Fluxio"; Filename: "{app}\fluxio.exe"; WorkingDir: "{%USERPROFILE}"; Tasks: desktop

[Run]
Filename: "{app}\fluxio.exe"; Description: "{cm:LaunchProgram,Fluxio}"; WorkingDir: "{%USERPROFILE}"; Flags: nowait postinstall skipifsilent
; After an update that Fluxio did by itself.
Filename: "{app}\fluxio.exe"; WorkingDir: "{%USERPROFILE}"; Flags: nowait skipifnotsilent; Check: HasOption('/REOPEN')

[Code]
{ Gives a text of any length to a page, and moves what follows. }
procedure Say(Text: String; Where: TNewStaticText; Below: TControl);
begin
  Where.Caption := Text;
  WizardForm.IncTopDecHeight(Below, WizardForm.AdjustLabelHeight(Where));
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectTasks then begin
    Say(FmtMessage(CustomMessage('Place'), [WizardDirValue]), WizardForm.SelectTasksLabel, WizardForm.TasksList);
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
  end;
  if (CurPageID = wpFinished) and WizardIsTaskSelected('command') then
    Say(SetupMessage(msgFinishedLabel) + #13#10#13#10 + CustomMessage('CommandReady'), WizardForm.FinishedLabel, WizardForm.RunList);
end;

{ Puts the folder of the command in the PATH of the user, or takes it out. The rest stays as it is. }
procedure SetCommand(Wanted: Boolean);
var
  Folder, Before, After: String;
  Place: Integer;
begin
  Folder := ExpandConstant('{app}\bin');
  Before := '';
  if RegValueExists(HKCU, 'Environment', 'Path')
    and not RegQueryStringValue(HKCU, 'Environment', 'Path', Before) then
    exit;
  After := ';' + Before + ';';
  Place := Pos(';' + Lowercase(Folder) + ';', Lowercase(After));
  if (Place > 0) = Wanted then
    exit;
  if Wanted then begin
    After := Before;
    if (After <> '') and (After[Length(After)] <> ';') then
      After := After + ';';
    After := After + Folder;
  end else begin
    Delete(After, Place, Length(Folder) + 1);
    After := Copy(After, 2, Length(After) - 2);
  end;
  if After = '' then
    RegDeleteValue(HKCU, 'Environment', 'Path')
  else
    RegWriteExpandStringValue(HKCU, 'Environment', 'Path', After);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SetCommand(WizardIsTaskSelected('command'));
end;

{ Windows lets nobody write to a program that runs. }
function IsOpen: Boolean;
var
  App: String;
begin
  App := ExpandConstant('{app}\fluxio.exe');
  Result := False;
  if FileExists(App) then
    try
      TFileStream.Create(App, fmOpenReadWrite).Free;
    except
      Result := True;
    end;
end;

function HasOption(Name: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), Name) = 0 then
      Result := True;
end;

{ Fluxio starts this installer, then quits: it gets the time to do so. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Tries: Integer;
begin
  Tries := 0;
  while HasOption('/UPDATE') and IsOpen and (Tries < 300) do begin
    Sleep(100);
    Tries := Tries + 1;
  end;
  Result := '';
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  while IsOpen and Result do
    Result := SuppressibleMsgBox(CustomMessage('StillOpen'), mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    SetCommand(False);
end;

#ifndef Version
  #define Version "0.0.0"
#endif
#define Project "https://github.com/aktscripts/roster"

[Setup]
AppId={{63AF0543-18DD-414D-8F84-1D3BCA6055E6}
AppName=Roster
AppVersion={#Version}
AppVerName=Roster {#Version}
AppPublisher=Roster
AppPublisherURL={#Project}
AppSupportURL={#Project}/issues
AppUpdatesURL={#Project}/releases
VersionInfoVersion={#Version}
DefaultDirName={autopf}\Roster
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\target\installer
OutputBaseFilename=RosterSetup
SetupIconFile=..\ui\icons\roster.ico
UninstallDisplayIcon={app}\roster.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dark
WizardImageFile=side.png
WizardSmallImageFile=corner.png
CloseApplications=no

[Messages]
SetupAppTitle=Roster
SetupWindowTitle=Install %1
WizardSelectTasks=Install Roster
SelectTasksDesc=Play on several Roblox accounts at once.
SelectTasksLabel2=Roster installs for your Windows account only. Your accounts and settings stay on this PC.
FinishedHeadingLabel=Roster is ready
FinishedLabel=Open it before Roblox, then add your first account.
ClickFinish=

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"

[Files]
Source: "..\target\release\roster.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\ui\icons\LICENSE.txt"; DestDir: "{app}"; DestName: "ICONS-LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Roster"; Filename: "{app}\roster.exe"
Name: "{autodesktop}\Roster"; Filename: "{app}\roster.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\aktscripts.Roster"; Flags: dontcreatekey uninsdeletekey

[Run]
Filename: "{app}\roster.exe"; Description: "Open Roster"; Flags: nowait postinstall skipifsilent
Filename: "{app}\roster.exe"; Flags: nowait; Check: WizardSilent

[Code]
function RosterClosed(Silent: Boolean): Boolean;
var
  Tries: Integer;
begin
  Tries := 0;
  while CheckForMutexes('RosterApp') do
  begin
    if Silent then
    begin
      Tries := Tries + 1;
      if Tries > 75 then
      begin
        Result := False;
        Exit;
      end;
      Sleep(200);
    end
    else if MsgBox('Roster is open. Right-click its icon next to the clock, choose Quit, then press Retry.', mbInformation, MB_RETRYCANCEL) = IDCANCEL then
    begin
      Result := False;
      Exit;
    end;
  end;
  Result := True;
end;

function InitializeSetup(): Boolean;
begin
  Result := RosterClosed(WizardSilent);
end;

function InitializeUninstall(): Boolean;
begin
  Result := RosterClosed(UninstallSilent);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Data: String;
begin
  Data := ExpandConstant('{localappdata}\Roster');
  if (Step = usPostUninstall) and not UninstallSilent and DirExists(Data) then
    if MsgBox('Also delete your accounts, sign-ins and history saved on this PC?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(Data, True, True, True);
end;

procedure CurPageChanged(Page: Integer);
begin
  if Page = wpSelectTasks then
    WizardForm.NextButton.Caption := 'Install';
end;

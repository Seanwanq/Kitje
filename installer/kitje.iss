; kitje's installer (Inno Setup 7). The release workflow builds it with
;   iscc /DAppVersion=1.2.3 /DSourceDir=<folder> installer\kitje.iss
; where <folder> holds kitje.exe, LICENSE.txt and THIRD-PARTY-NOTICES.txt. The result is
; dist\kitje-<version>-setup-x64.exe.
;
; It installs for the current user only, into %LOCALAPPDATA%\Programs\kitje, without
; administrator rights. Settings live in %APPDATA%\kitje and are not touched, except when the
; user asks the uninstaller to delete them.

#ifndef AppVersion
  #error Pass the version: iscc /DAppVersion=x.y.z
#endif
#ifndef SourceDir
  #error Pass the folder with the files to install: iscc /DSourceDir=...
#endif

[Setup]
; NEVER change AppId. Windows tells installations apart by it: with a new AppId, the next
; version would be installed next to the old one instead of upgrading it.
AppId={{DCDE0449-C5D1-4D2D-BA86-043BED0C9222}
AppName=kitje
AppVersion={#AppVersion}
AppPublisher=Seanwanq
AppPublisherURL=https://github.com/Seanwanq/Kitje
AppSupportURL=https://github.com/Seanwanq/Kitje/issues
AppUpdatesURL=https://github.com/Seanwanq/Kitje/releases
PrivilegesRequired=lowest
; {autopf} is %LOCALAPPDATA%\Programs when installing for the current user.
DefaultDirName={autopf}\kitje
DisableProgramGroupPage=yes
SetupArchitecture=x64
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=kitje-{#AppVersion}-setup-x64
SetupIconFile=..\assets\kitje.ico
UninstallDisplayIcon={app}\kitje.exe
UninstallDisplayName=kitje
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; The installer stops kitje itself (see PrepareToInstall); Restart Manager still closes any
; other window that holds kitje.exe open, such as the settings window.
CloseApplications=yes
RestartApplications=no
ShowLanguageDialog=auto
; Code signing (#40): sign a copy of the uninstaller, put it in this folder and pass
; /DSignedUninstallerDir=<folder>. Without it the installer is built unsigned as usual.
#ifdef SignedUninstallerDir
SignedUninstaller=yes
SignedUninstallerDir={#SignedUninstallerDir}
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
Name: "dutch"; MessagesFile: "compiler:Languages\Dutch.isl"

[CustomMessages]
english.Autostart=Start kitje with Windows
chinesesimplified.Autostart=开机启动 kitje
dutch.Autostart=kitje starten met Windows
english.RunNow=Run kitje now
chinesesimplified.RunNow=现在运行 kitje
dutch.RunNow=kitje nu starten
english.DeleteSettings=Also delete kitje's settings and usage history?%n%n%1
chinesesimplified.DeleteSettings=同时删除 kitje 的设置和使用记录吗？%n%n%1
dutch.DeleteSettings=Ook de instellingen en gebruiksgeschiedenis van kitje verwijderen?%n%n%1

[Files]
Source: "{#SourceDir}\kitje.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\kitje"; Filename: "{app}\kitje.exe"; AppUserModelID: "kitje"

[Run]
; The two choices on the last page, both on by default (on an upgrade, "start with Windows"
; shows what it was). In a silent install both apply, except that kitje is not started.
Filename: "{app}\kitje.exe"; Parameters: "--autostart on"; Description: "{cm:Autostart}"; \
  Flags: postinstall runhidden waituntilterminated; Check: OfferAutostart
Filename: "{app}\kitje.exe"; Description: "{cm:RunNow}"; Flags: postinstall nowait skipifsilent; \
  Check: not KitjeWasRunning

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{DCDE0449-C5D1-4D2D-BA86-043BED0C9222}_is1';

var
  IsUpgrade: Boolean;
  AutostartWasOn: Boolean;
  WasRunning: Boolean;

function KitjeWasRunning: Boolean;
begin
  Result := WasRunning;
end;

{ Whether the Run value starts kitje.exe from Dir. }
function AutostartPointsInto(Dir: String): Boolean;
var
  Value: String;
begin
  Result := RegQueryStringValue(HKCU, RunKey, 'kitje', Value) and
    (Pos(Lowercase(AddBackslash(Dir) + 'kitje.exe'), Lowercase(Value)) > 0);
end;

{ On a fresh install "start with Windows" is on; on an upgrade it stays as it was. }
function AutostartDefault: Boolean;
begin
  Result := (not IsUpgrade) or AutostartWasOn;
end;

{ Interactive: always show the choice. Silent: apply it only when it is the default. }
function OfferAutostart: Boolean;
begin
  Result := (not WizardSilent) or AutostartDefault;
end;

{ Stop every kitje.exe that runs from Dir (the launcher, the settings window, ...). }
procedure StopKitjeIn(Dir: String);
var
  Locator, Service, Processes, Process: Variant;
  I: Integer;
begin
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\CIMV2');
    Processes := Service.ExecQuery('SELECT ProcessId, ExecutablePath FROM Win32_Process WHERE Name = ''kitje.exe''');
    for I := 0 to Processes.Count - 1 do
    begin
      Process := Processes.ItemIndex(I);
      if (not VarIsNull(Process.ExecutablePath)) and
         (CompareText(ExtractFileDir(Process.ExecutablePath), RemoveBackslashUnlessRoot(Dir)) = 0) then
      begin
        Log(Format('Stopping kitje.exe (process %d)', [Integer(Process.ProcessId)]));
        Process.Terminate(0);
      end;
    end;
  except
    Log('Could not look for running kitje processes: ' + GetExceptionMessage);
  end;
end;

{ Ask the running launcher to quit, the same as Quit in its tray menu. Returns whether it was
  running. Exit codes of kitje --quit: 0 = it quit, 1 = it was not running, 2 = it is still
  running (StopKitjeIn stops it then). }
function QuitKitje(Exe: String): Boolean;
var
  Code: Integer;
begin
  Result := False;
  if Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Result := (Code = 0) or (Code = 2);
end;

function InitializeSetup: Boolean;
begin
  IsUpgrade := RegKeyExists(HKCU, UninstallKey);
  Result := True;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  { Remember before anything changes, so the last page can show it. }
  AutostartWasOn := AutostartPointsInto(ExpandConstant('{app}'));
  { The new kitje.exe knows --quit even if the installed one is missing or broken. }
  ExtractTemporaryFile('kitje.exe');
  WasRunning := QuitKitje(ExpandConstant('{tmp}\kitje.exe'));
  StopKitjeIn(ExpandConstant('{app}'));
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  { An upgrade restarts kitje if it was running. }
  if (CurStep = ssPostInstall) and WasRunning then
    ExecAsOriginalUser(ExpandConstant('{app}\kitje.exe'), '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpFinished then
    WizardForm.RunList.Checked[0] := AutostartDefault;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  { Unticking "start with Windows" on an upgrade turns it off. }
  if (CurPageID = wpFinished) and (not WizardForm.RunList.Checked[0]) and
     AutostartPointsInto(ExpandConstant('{app}')) then
    RegDeleteValue(HKCU, RunKey, 'kitje');
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Settings: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    QuitKitje(ExpandConstant('{app}\kitje.exe'));
    StopKitjeIn(ExpandConstant('{app}'));
    if AutostartPointsInto(ExpandConstant('{app}')) then
      RegDeleteValue(HKCU, RunKey, 'kitje');
    { The name kitje's notifications show, registered by kitje itself. }
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\AppUserModelId\kitje');
  end;
  if CurUninstallStep = usPostUninstall then
  begin
    Settings := ExpandConstant('{userappdata}\kitje');
    { Default: No. A silent uninstall keeps them. }
    if DirExists(Settings) and
       (SuppressibleMsgBox(FmtMessage(CustomMessage('DeleteSettings'), [Settings]),
          mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
      DelTree(Settings, True, True, True);
  end;
end;
; Inno Setup script for TaKaDL.
; Build after `cargo build --release`: copy the release exe to ..\dist\TaKaDL.exe,
; then run ISCC.exe on this file. Output: ..\dist\TaKaDL-Setup-<version>.exe

#define MyAppName "TaKaDL"
#define MyAppVersion "0.3.3"
#define MyAppPublisher "Qaem-T"
#define MyAppURL "https://github.com/Qaem-T/TaKaDL"
#define MyAppExeName "TaKaDL.exe"

[Setup]
AppId={{8F6F2A9C-3D4B-4C6B-A0F5-6E1B4E0C7A11}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
DisableDirPage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename=TaKaDL-Setup-{#MyAppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
UsePreviousAppDir=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "startmenu"; Description: "Create a Start Menu shortcut for TaKaDL"; GroupDescription: "Shortcuts:"; Flags: checkedonce
Name: "desktop"; Description: "Create a Desktop shortcut for TaKaDL"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "..\dist\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\extension\*"; DestDir: "{app}\extension"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: startmenu
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: desktop

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Launch {#MyAppName}"; Flags: nowait postinstall skipifsilent

[Code]
function NextButtonClick(CurPageID: Integer): Boolean;
var
  Dir, FolderName, NewDir: String;
begin
  Result := True;
  if CurPageID = wpSelectDir then
  begin
    Dir := RemoveBackslashUnlessRoot(WizardForm.DirEdit.Text);
    FolderName := ExtractFileName(Dir);
    if CompareText(FolderName, 'TaKaDL') <> 0 then
    begin
      NewDir := AddBackslash(Dir) + 'TaKaDL';
      WizardForm.DirEdit.Text := NewDir;
      MsgBox('Setup will add a "TaKaDL" folder so the whole app stays in one clean folder.', mbInformation, MB_OK);
    end;
  end;
end;

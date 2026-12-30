#ifndef AppVersion
  #define AppVersion "0.0.13"
#endif
#ifndef AppSource
  #define AppSource "..\..\target\dist"
#endif
#ifndef AppArch
  #define AppArch "x64"
#endif
#if AppArch == "arm64"
  #define InnoArch "arm64"
#elif AppArch == "x64"
  #define InnoArch "x64compatible"
#else
  #error Unsupported AppArch (expected x64 or arm64)
#endif
; What an install registers beyond its files ([Registry], [Icons], the PATH, the uninstaller), written to
; {app}\registration. Bump it when that changes: the in-app update swaps files in only between installs
; that agree on it (src/update.rs, Windows), and runs this installer otherwise.
#define Registration "4"

[Setup]
AppId={{8F3B4A7E-2D91-4C6A-B5E0-91A2F4C83D17}
AppName=Oh My Notes
AppVersion={#AppVersion}
AppPublisher=Oh My Notes
AppPublisherURL=https://github.com/retvyn/oh-my-notes
; Earlier installs used Oh My Note: UsePreviousAppDir preserves an existing install folder on upgrade.
DefaultDirName={localappdata}\Programs\Oh My Notes
DisableDirPage=no
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#InnoArch}
ArchitecturesInstallIn64BitMode={#InnoArch}
MinVersion=10.0.17763
OutputDir=..\..\dist\windows
OutputBaseFilename=oh-my-notes-{#AppVersion}-windows-{#AppArch}-setup
SetupIconFile=..\..\assets\branding\app-icon.ico
UninstallDisplayIcon={app}\oh_my_notes.exe
WizardStyle=modern light
WizardSmallImageFile=wizard-logo.bmp
WizardSmallImageBackColor=$FFFFFF
WizardImageStretch=no
WizardSizePercent=105,105
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
; /STAGE=1 (the in-app update, src/update.rs): only the files, unpacked into /DIR= ahead of the restart, which
; then moves them into place; nothing registered, no uninstaller, no shortcuts, the PATH left alone.
Uninstallable=not IsStage
CreateUninstallRegKey=not IsStage
ChangesAssociations=not IsStage
; The omn command on the user's PATH (task addtopath): running programs hear of it.
ChangesEnvironment=not IsStage
SetupLogging=yes
#ifdef Signed
SignTool=ohmynotes
SignedUninstaller=yes
SignedUninstallerDir={#AppSource}
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
SelectDirLabel3=Choose an install folder. Your notes are stored separately.
SelectTasksLabel2=Make Oh My Notes easier to reach.
FinishedLabel=Oh My Notes is ready. A calm, local-first place for your notes.

[Tasks]
Name: "startmenu"; Description: "Create a Start Menu shortcut"
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "contextmenu"; Description: "Add ""Open with Oh My Notes"" to the folder context menu"
Name: "addtopath"; Description: "Add the omn command to PATH (for the terminal and AI agents)"

[Files]
Source: "{#AppSource}\oh_my_notes.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#AppSource}\omn.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#AppSource}\vcruntime140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"

[InstallDelete]
Type: files; Name: "{app}\oh_my_note.exe"; Check: not IsStage
Type: files; Name: "{userprograms}\Oh My Notes.lnk"; Tasks: not startmenu; Check: not IsStage
Type: files; Name: "{userprograms}\Oh My Note.lnk"; Check: not IsStage
Type: files; Name: "{userdesktop}\Oh My Note.lnk"; Check: not IsStage

[UninstallDelete]
Type: files; Name: "{app}\registration"
; An in-app update's old files, when a copy still running kept them from going.
Type: filesandordirs; Name: "{app}\.update-old-*"

[Icons]
Name: "{userprograms}\Oh My Notes"; Filename: "{app}\oh_my_notes.exe"; WorkingDir: "{app}"; Tasks: startmenu; Check: not IsStage
Name: "{userdesktop}\Oh My Notes"; Filename: "{app}\oh_my_notes.exe"; WorkingDir: "{app}"; Tasks: desktopicon; Check: not IsStage

; "Open with" for Markdown files and folders (not the default app): they are edited in place.
[Registry]
; 设置 › 通用's 登录时启动 Oh My Notes (src/autostart.rs) writes this; uninstalling takes both current and legacy values away (none: never written here).
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Oh My Notes"; Flags: uninsdeletevalue dontcreatekey; Check: not IsStage
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Oh My Note"; Flags: uninsdeletevalue dontcreatekey; Check: not IsStage
; Clean up legacy OhMyNote / oh_my_note.exe registrations on upgrade.
Root: HKA; Subkey: "Software\Classes\OhMyNote.Markdown"; ValueType: none; Flags: deletekey dontcreatekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\.md\OpenWithProgids"; ValueType: none; ValueName: "OhMyNote.Markdown"; Flags: deletevalue dontcreatekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\.markdown\OpenWithProgids"; ValueType: none; ValueName: "OhMyNote.Markdown"; Flags: deletevalue dontcreatekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\Applications\oh_my_note.exe"; ValueType: none; Flags: deletekey dontcreatekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\Directory\shell\OhMyNote"; ValueType: none; Flags: deletekey dontcreatekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\OhMyNotes.Markdown"; ValueType: string; ValueName: ""; ValueData: "Markdown"; Flags: uninsdeletekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\OhMyNotes.Markdown\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\oh_my_notes.exe,0"; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\OhMyNotes.Markdown\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\oh_my_notes.exe"" ""%1"""; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\.md\OpenWithProgids"; ValueType: string; ValueName: "OhMyNotes.Markdown"; ValueData: ""; Flags: uninsdeletevalue; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\.markdown\OpenWithProgids"; ValueType: string; ValueName: "OhMyNotes.Markdown"; ValueData: ""; Flags: uninsdeletevalue; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\.mdz\OpenWithProgids"; ValueType: string; ValueName: "OhMyNotes.Markdown"; ValueData: ""; Flags: uninsdeletevalue; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\Applications\oh_my_notes.exe\SupportedTypes"; ValueType: string; ValueName: ".md"; ValueData: ""; Flags: uninsdeletekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\Applications\oh_my_notes.exe\SupportedTypes"; ValueType: string; ValueName: ".markdown"; ValueData: ""; Flags: uninsdeletekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\Applications\oh_my_notes.exe\SupportedTypes"; ValueType: string; ValueName: ".mdz"; ValueData: ""; Flags: uninsdeletekey; Check: not IsStage
; Folders: "Open with Oh My Notes" in the Explorer's context menu, listed under 本机文件.
Root: HKA; Subkey: "Software\Classes\Directory\shell\OhMyNotes"; ValueType: string; ValueName: ""; ValueData: "Open with Oh My Notes"; Flags: uninsdeletekey; Tasks: contextmenu; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\Directory\shell\OhMyNotes"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\oh_my_notes.exe,0"; Tasks: contextmenu; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\Directory\shell\OhMyNotes\command"; ValueType: string; ValueName: ""; ValueData: """{app}\oh_my_notes.exe"" ""%1"""; Tasks: contextmenu; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\Directory\shell\OhMyNotes"; ValueType: none; Flags: deletekey dontcreatekey; Tasks: not contextmenu; Check: not IsStage
; ohmynotes:// (and legacy ohmynote://) links (`omn open`): they only navigate, see crates/core/src/app_url.rs.
Root: HKA; Subkey: "Software\Classes\ohmynotes"; ValueType: string; ValueName: ""; ValueData: "URL:Oh My Notes link"; Flags: uninsdeletekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\ohmynotes"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\ohmynotes\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\oh_my_notes.exe,0"; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\ohmynotes\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\oh_my_notes.exe"" ""%1"""; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\ohmynote"; ValueType: string; ValueName: ""; ValueData: "URL:Oh My Notes link"; Flags: uninsdeletekey; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\ohmynote"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\ohmynote\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\oh_my_notes.exe,0"; Check: not IsStage
Root: HKA; Subkey: "Software\Classes\ohmynote\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\oh_my_notes.exe"" ""%1"""; Check: not IsStage

[Run]
Filename: "{app}\oh_my_notes.exe"; Description: "Launch Oh My Notes"; Flags: nowait postinstall skipifsilent; Check: not IsStage
; The in-app updater installs silently with /UPDATE=1 and expects the app back afterwards.
Filename: "{app}\oh_my_notes.exe"; Flags: nowait; Check: IsUpdate

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

function IsStage: Boolean;
begin
  Result := ExpandConstant('{param:STAGE|0}') = '1';
end;

// The install folder on the current user's PATH (HKCU\Environment), once however
// often it is installed; taken off again on uninstall, or when the task is unticked.
const EnvKey = 'Environment';

function PathPos(Paths, Dir: String): Integer;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Paths) + ';');
end;

procedure AddToPath(Dir: String);
var Paths: String;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Paths) then Paths := '';
  if PathPos(Paths, Dir) > 0 then exit;
  if (Paths <> '') and (Paths[Length(Paths)] <> ';') then Paths := Paths + ';';
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Paths + Dir);
end;

procedure RemoveFromPath(Dir: String);
var Paths: String; At: Integer;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Paths) then exit;
  At := PathPos(Paths, Dir);
  if At = 0 then exit;
  Paths := ';' + Paths + ';';
  Delete(Paths, At, Length(Dir) + 1);
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Copy(Paths, 2, Length(Paths) - 2));
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssPostInstall then exit;
  SaveStringToFile(ExpandConstant('{app}\registration'), '{#Registration}', False);
  if IsStage then exit;
  if WizardIsTaskSelected('addtopath') then AddToPath(ExpandConstant('{app}')) else RemoveFromPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then RemoveFromPath(ExpandConstant('{app}'));
end;

procedure InitializeWizard;
begin
  WizardForm.Caption := 'Oh My Notes';
end;

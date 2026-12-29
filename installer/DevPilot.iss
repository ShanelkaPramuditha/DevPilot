; DevPilot installer (Inno Setup 6.3 or later).
;
; Built by .github/workflows/release.yml for each architecture:
;   ISCC.exe /DAppVersion=1.2.0 /DNumericVersion=1.2.0 /DArch=x64 ^
;            /DSourceDir=artifacts\publish\x64 /DOutputDir=artifacts installer\DevPilot.iss
;
; The defaults below let you compile it locally after:
;   cargo build --locked --release
;   mkdir artifacts\publish\x64
;   copy target\release\devpilot.exe artifacts\publish\x64\DevPilot.exe

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef NumericVersion
  #define NumericVersion "1.0.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif
#ifndef SourceDir
  #define SourceDir "..\artifacts\publish\" + Arch
#endif
#ifndef OutputDir
  #define OutputDir "..\artifacts"
#endif

#define AppName "DevPilot"
#define AppExe "DevPilot.exe"
#define AppPublisher "Shanelka Pramuditha"

[Setup]
; Never change AppId: Windows uses it to recognise upgrades of the same app.
AppId={{47391CDA-BB77-4575-9FB8-506AA03AACCE}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppCopyright=Copyright (C) 2026 {#AppPublisher}
VersionInfoVersion={#NumericVersion}.0
VersionInfoProductVersion={#NumericVersion}.0
VersionInfoDescription={#AppName} {#AppVersion} setup ({#Arch})

; Install for the current user without admin rights; the user can choose all users instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
UsePreviousAppDir=yes

#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
; x64 also installs on ARM64 Windows 11 (runs under emulation); the arm64 build is faster there.
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif

; WSL 2 needs Windows 10 version 2004 (build 19041) or later.
MinVersion=10.0.19041

OutputDir={#OutputDir}
OutputBaseFilename={#AppName}-{#AppVersion}-win-{#Arch}-setup
SetupIconFile=..\assets\DevPilot.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes

; Close a running DevPilot during upgrades and uninstall, and restart it afterwards.
CloseApplications=yes
RestartApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

; DevPilot 1 brought .NET along. Its DevPilot.deps.json, which goes last, tells that it is there.
[InstallDelete]
Type: files; Name: "{app}\*.dll"; Check: ReplacesVersion1
Type: files; Name: "{app}\createdump.exe"; Check: ReplacesVersion1
Type: files; Name: "{app}\DevPilot.pdb"; Check: ReplacesVersion1
Type: files; Name: "{app}\DevPilot.runtimeconfig.json"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\cs"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\de"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\es"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\fr"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\it"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\ja"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\ko"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\pl"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\pt-BR"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\ru"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\tr"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\zh-Hans"; Check: ReplacesVersion1
Type: filesandordirs; Name: "{app}\zh-Hant"; Check: ReplacesVersion1
Type: files; Name: "{app}\DevPilot.deps.json"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; In-app updates run the setup silently with /LAUNCH: start DevPilot again afterwards,
; as the signed-in user even when the update needed admin rights.
Filename: "{app}\{#AppExe}"; Flags: nowait runasoriginaluser; Check: LaunchAfterUpdate

; DevPilot adds this entry itself, when it is told to start with Windows (see src/platform/windows.rs).
[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "DevPilot"; Flags: uninsdeletevalue

; User preferences in %LocalAppData%\DevPilot are kept on uninstall, like most apps.

[Code]
function ReplacesVersion1: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\DevPilot.deps.json'));
end;

// True when DevPilot started this setup to update itself (see src/updates.rs).
function LaunchAfterUpdate: Boolean;
begin
  Result := WizardSilent and (Pos('/LAUNCH', Uppercase(GetCmdTail)) > 0);
end;

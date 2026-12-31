; RustLink Windows Installer (Inno Setup 6)
; Build: iscc packaging\rustlink.iss

#define MyAppName "RustLink"
#define MyAppVersion "0.4.5"
#define MyAppPublisher "Mohit Patel"
#define MyAppURL "https://rustlink.mohitpatel.work/"
#define MyAppExeName "rustlink.exe"

[Setup]
AppId={{6D2F9E4A-2E7B-4A6A-9D9E-2E7B4A6A9D9E}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL=https://github.com/patelmohitwork/RustLink/issues
AppUpdatesURL=https://github.com/patelmohitwork/RustLink/releases
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=dist
OutputBaseFilename=RustLink-v{#MyAppVersion}-Setup-x64
SetupIconFile=..\assets\logo.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\{#MyAppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "Start RustLink in the system tray when I sign in to Windows"; GroupDescription: "Startup:"

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\logo.png"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "RustLink"; ValueData: """{app}\{#MyAppExeName}"" --background"; Flags: uninsdeletevalue; Tasks: startup
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\RustLink"; ValueType: string; ValueName: "DisplayName"; ValueData: "RustLink"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\RustLink"; ValueType: dword; ValueName: "ShowInSettings"; ValueData: 1
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\RustLink"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\logo.png"

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

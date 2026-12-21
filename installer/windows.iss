; 1share installer (Inno Setup 6).
; Build:  iscc /DAppVersion=0.2.0 installer\windows.iss
; Input:  target\release\1share.exe, assets\icon.ico (rendered by CI from assets\icon.svg)
; Output: dist\1share-<version>-windows-x64-setup.exe

#ifndef AppVersion
  #error Pass the version: iscc /DAppVersion=x.y.z installer\windows.iss
#endif

#define AppName "1share"
#define AppExe "1share.exe"

[Setup]
AppId={{6B1E2C47-3D1A-4F6E-9C1B-1A5E0F7D2B84}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Rakibul Hasan
AppCopyright=Copyright (C) 2026 Rakibul Hasan
VersionInfoVersion={#AppVersion}
; Shown as a page the user accepts before installing.
LicenseFile=..\LICENSE
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Program Files for everyone, or the user's own folder without admin rights.
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; An upgrade or uninstall first closes the running app (gui.rs creates this mutex).
AppMutex=1shareAppMutex
CloseApplications=yes
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
OutputDir=..\dist
OutputBaseFilename=1share-{#AppVersion}-windows-x64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "autostart"; Description: "Start 1share with Windows"; Flags: unchecked

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"

[Registry]
; The same entry the app's own "Start at login" switch writes (auto-launch crate).
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; \
  ValueName: "{#AppName}"; ValueData: """{app}\{#AppExe}"" --tray"; \
  Flags: uninsdeletevalue; Tasks: autostart

[Run]
; Let other computers on a private network reach this one (TCP + UDP, mDNS).
; Needs admin: skipped silently in a per-user install.
Filename: "{sys}\netsh.exe"; \
  Parameters: "advfirewall firewall add rule name=""{#AppName}"" dir=in action=allow program=""{app}\{#AppExe}"" enable=yes profile=private"; \
  Flags: runhidden; Check: IsAdminInstallMode; StatusMsg: "Adding a firewall rule..."
Filename: "{app}\{#AppExe}"; Description: "Open 1share"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\netsh.exe"; \
  Parameters: "advfirewall firewall delete rule name=""{#AppName}"" program=""{app}\{#AppExe}"""; \
  Flags: runhidden; Check: IsAdminInstallMode; RunOnceId: "DelFirewallRule"

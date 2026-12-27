; The Windows installer, built with Inno Setup (https://jrsoftware.org/isinfo.php).
;
; The GitHub workflow builds it after the .exe, like this:
;   iscc /DAppVersion=0.5.0 /DRepository=owner/solander /DPublisher=owner installer\solander.iss
; To build it yourself, install Inno Setup, run `cargo build --release`, then
; open this file in Inno Setup and choose Build > Compile. The installer
; lands in target\installer. (/DExe=path uses a build from somewhere else.)
;
; It installs for you alone, into AppData\Local\Programs, so it never asks
; for administrator rights. Installing a newer version over an older one
; replaces the program and keeps your library, which lives in your AppData
; folder, not here. Uninstalling keeps the library too.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Repository
  #define Repository ""
#endif
#ifndef Publisher
  #define Publisher "Solander"
#endif
#ifndef Exe
  #define Exe "..\target\release\solander.exe"
#endif

[Setup]
; Identifies the app across versions, so a newer installer upgrades it in
; place. Never change it.
AppId={{5B2B30C2-BF71-401C-AB5A-BA84E10EDA4B}
AppName=Solander
AppVersion={#AppVersion}
AppPublisher={#Publisher}
#if Repository != ""
AppPublisherURL=https://github.com/{#Repository}
AppSupportURL=https://github.com/{#Repository}/issues
AppUpdatesURL=https://github.com/{#Repository}/releases
#endif
VersionInfoVersion={#AppVersion}.0
DefaultDirName={localappdata}\Programs\Solander
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\target\installer
OutputBaseFilename=solander-setup-{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\solander.exe
UninstallDisplayName=Solander
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; Closes Solander if it's open, so an update can replace it.
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
UninstalledAll=Solander was removed. Your library is still in your AppData folder, so reinstalling picks up where you left off.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "solander.exe"; Flags: ignoreversion

; Up to version 0.4 it was called Media Tracker.
[InstallDelete]
Type: files; Name: "{app}\media-tracker.exe"
Type: files; Name: "{autoprograms}\Media Tracker.lnk"
Type: files; Name: "{autodesktop}\Media Tracker.lnk"

[Icons]
Name: "{autoprograms}\Solander"; Filename: "{app}\solander.exe"
Name: "{autodesktop}\Solander"; Filename: "{app}\solander.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\solander.exe"; Description: "{cm:LaunchProgram,Solander}"; Flags: nowait postinstall skipifsilent

#ifndef Version
  #error Version is missing: ISCC /DVersion=X.Y.Z /DSource=<package folder> /DOutput=<folder>
#endif

[Setup]
AppId={{6F1C2C0E-6C0B-4B7B-9E55-0B7B3E6E4F10}
AppName=Frost Viewer
AppVerName=Frost Viewer
AppPublisher=FROST
AppPublisherURL=https://github.com/kevinlg88/Frost-ViewerMCP-SERVER
AppSupportURL=https://github.com/kevinlg88/Frost-ViewerMCP-SERVER
AppUpdatesURL=https://github.com/kevinlg88/Frost-ViewerMCP-SERVER/releases
VersionInfoVersion={#Version}
VersionInfoProductName=Frost Viewer
VersionInfoDescription=Frost Viewer Setup
DefaultDirName={localappdata}\Programs\Frost Viewer
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#Output}
OutputBaseFilename=Frost-Viewer-{#Version}-Setup
SetupIconFile=..\..\assets\branding\frost.ico
UninstallDisplayIcon={app}\aurora-viewer.exe
WizardStyle=modern dark
WizardSmallImageFile=..\..\assets\branding\frost-logo.png
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "pt"; MessagesFile: "compiler:Languages\Portuguese.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "nb"; MessagesFile: "compiler:Languages\Norwegian.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[InstallDelete]
Type: filesandordirs; Name: "{app}\assets"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Frost Viewer"; Filename: "{app}\aurora-viewer.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Frost Viewer"; Filename: "{app}\aurora-viewer.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\aurora-viewer.exe"; Description: "{cm:LaunchProgram,Frost Viewer}"; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\aurora-viewer.exe"
Type: files; Name: "{app}\aurora-install.json"
Type: files; Name: "{app}\LICENSE"
Type: files; Name: "{app}\NOTICE.md"
Type: files; Name: "{app}\README.md"
Type: filesandordirs; Name: "{app}\assets"
Type: files; Name: "{localappdata}\Programs\.Frost Viewer.update.lock"
Type: dirifempty; Name: "{app}"

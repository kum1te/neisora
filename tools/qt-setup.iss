[Setup]
AppId=local.kumite.vesper.qt.preview
AppName=neisora 2.0 Preview
AppVersion=2.0.0
AppVerName=neisora 2.0 Preview {#Build}
DefaultDirName={localappdata}\Programs\neisora-preview
DefaultGroupName=neisora 2.0 Preview
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#Output}
OutputBaseFilename={#Name}-setup
SetupIconFile=..\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\neisora-qt.exe
Compression=lzma2/fast
SolidCompression=yes
WizardStyle=modern
DisableProgramGroupPage=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Files]
Source: "{#Bundle}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\neisora 2.0 Preview"; Filename: "{app}\neisora-qt.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\neisora-qt.exe"; Description: "{cm:LaunchProgram,neisora}"; Flags: nowait postinstall skipifsilent

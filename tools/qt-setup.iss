[Setup]
AppId=local.kumite.vesper
AppName=neisora
AppPublisher=neisora
AppPublisherURL=https://github.com/kum1te/neisora
AppSupportURL=https://github.com/kum1te/neisora/issues/new/choose
AppUpdatesURL=https://github.com/kum1te/neisora/releases/latest
VersionInfoVersion=2.1.0.0
VersionInfoDescription=neisora Setup
VersionInfoProductName=neisora
AppVersion=2.1.0-alpha.3
AppVerName=neisora 2.1.0-alpha.3
DefaultDirName={localappdata}\Programs\neisora
DefaultGroupName=neisora
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#Output}
OutputBaseFilename={#Name}-setup
SetupIconFile=..\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\neisora.exe
Compression=lzma2/fast
SolidCompression=yes
WizardStyle=modern
DisableWelcomePage=no
ShowLanguageDialog=no
WizardImageFile=..\src-tauri\installer\sidebar.bmp
WizardSmallImageFile=..\src-tauri\installer\header.bmp
WizardImageStretch=yes
DisableProgramGroupPage=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Messages]
english.WelcomeLabel1=Install neisora.
english.WelcomeLabel2=Your YouTube Music picks and local collection, together in one player.%n%nSetup installs neisora for your Windows account. Playback components are included.
english.FinishedHeadingLabel=You're all set.
english.FinishedLabel=Sign in to YouTube Music for your recommendations, or open your local music collection.
russian.WelcomeLabel1=Установка neisora.
russian.WelcomeLabel2=Рекомендации YouTube Music и локальная коллекция в одном плеере.%n%nУстановщик добавит neisora для вашей учётной записи Windows. Компоненты воспроизведения уже в комплекте.
russian.FinishedHeadingLabel=neisora готова.
russian.FinishedLabel=Войдите в YouTube Music, чтобы открыть свои подборки, или добавьте папку с локальной музыкой.

[InstallDelete]
Type: files; Name: "{app}\neisora-qt.exe"; Check: IsPreviewUpgrade

[Files]
Source: "{#Bundle}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Icons]
Name: "{autodesktop}\neisora"; Filename: "{app}\neisora.exe"; WorkingDir: "{app}"; Tasks: desktopicon
Name: "{autoprograms}\neisora"; Filename: "{app}\neisora.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\neisora.exe"; Description: "{cm:LaunchProgram,neisora}"; Flags: nowait postinstall skipifsilent

[Code]
function IsPreviewUpgrade: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\unins000.dat')) and
            FileExists(ExpandConstant('{app}\neisora-login.exe'));
end;

procedure InitializeWizard;
var
  RightEdge, LabelWidth: Integer;
begin
  { The original header has a 150 by 57 aspect ratio. Inno defaults to a square. }
  with WizardForm.WizardSmallBitmapImage do
  begin
    RightEdge := Left + Width;
    Width := Height * 150 div 57;
    Left := RightEdge - Width;
    LabelWidth := Left - ScaleX(8);
  end;
  with WizardForm.PageNameLabel do Width := LabelWidth - Left;
  with WizardForm.PageDescriptionLabel do Width := LabelWidth - Left;
end;

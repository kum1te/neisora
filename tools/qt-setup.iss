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
english.WelcomeLabel2=Your YouTube Music picks and local collection, together in one player.%n%nSetup installs neisora for your Windows account. Playback components are included.%n%nClick Next to get started.
english.FinishedHeadingLabel=You're all set.
english.FinishedLabel=Sign in to YouTube Music for your recommendations, or open your local music collection.
russian.WelcomeLabel1=Установка neisora.
russian.WelcomeLabel2=Рекомендации YouTube Music и локальная коллекция в одном плеере.%n%nУстановщик добавит neisora для вашей учётной записи Windows. Компоненты воспроизведения уже в комплекте.%n%nНажмите «Далее», чтобы начать.
russian.FinishedHeadingLabel=neisora готова.
russian.FinishedLabel=Войдите в YouTube Music, чтобы открыть свои подборки, или добавьте папку с локальной музыкой.

[InstallDelete]
Type: files; Name: "{app}\neisora-qt.exe"; Check: IsPreviewUpgrade

[Files]
Source: "{#Bundle}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\neisora 2.0 Preview"; Filename: "{app}\neisora.exe"; WorkingDir: "{app}"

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

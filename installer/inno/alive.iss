; Alive installer — Inno Setup 6.7+
;
; Build online (default):
;   ISCC.exe /DAppVersion=1.0.0 /DSourceDir=dist\stage-online /DOutputDir=dist alive.iss
; Build offline:
;   ISCC.exe /DBundleFFmpeg=1 ... alive.iss
;
; The online build downloads the pinned FFmpeg archive and verifies its SHA-256.

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist\stage-online"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif
#ifndef BundleFFmpeg
  #define BundleFFmpeg 0
#endif
#ifndef FfmpegUrl
  #define FfmpegUrl ""
#endif
#ifndef FfmpegSha256
  #define FfmpegSha256 ""
#endif
#ifndef FfmpegSize
  #define FfmpegSize 0
#endif

#if BundleFFmpeg == "1"
  #define BuildSuffix "-offline"
#else
  #define BuildSuffix ""
#endif

[Setup]
AppId={{50092738-EF23-4AA0-8ECF-1BE446BDCA3C}
AppName=Alive
AppVersion={#AppVersion}
AppVerName=Alive {#AppVersion}
AppPublisher=Gabriel Lima
AppPublisherURL=https://github.com/gabrielSantosLima/alive
AppSupportURL=https://github.com/gabrielSantosLima/alive/issues
AppUpdatesURL=https://github.com/gabrielSantosLima/alive/releases
DefaultDirName={autopf}\Alive
DefaultGroupName=Alive
DisableProgramGroupPage=yes
AllowNoIcons=yes
LicenseFile=..\..\licenses\INSTALLER-LICENSE.txt
InfoBeforeFile=
OutputDir={#OutputDir}
OutputBaseFilename=AliveSetup-{#AppVersion}{#BuildSuffix}
SetupIconFile=..\..\assets\logo.ico
UninstallDisplayIcon={app}\alive.exe
UninstallDisplayName=Alive {#AppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
LZMAUseSeparateProcess=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.18362
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
CloseApplications=no
RestartApplications=no
SetupLogging=yes
SetupMutex=AliveSetup
ArchiveExtraction=full
VersionInfoVersion={#AppVersion}.0
VersionInfoProductName=Alive
VersionInfoDescription=Alive screen recorder installer
VersionInfoCompany=Gabriel Lima
VersionInfoCopyright=MIT

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\alive.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs

#if BundleFFmpeg == "1"
Source: "{#SourceDir}\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion
#else
Source: "{#FfmpegUrl}"; DestName: "alive-ffmpeg.zip"; DestDir: "{tmp}\alive-ffmpeg"; \
  Hash: "{#FfmpegSha256}"; ExternalSize: {#FfmpegSize}; \
  Flags: external download extractarchive recursesubdirs ignoreversion deleteafterinstall
#endif

[InstallDelete]
Type: files; Name: "{app}\uninstall.ps1"

[Icons]
Name: "{autoprograms}\Alive"; Filename: "{app}\alive.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Alive"; Filename: "{app}\alive.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\alive.exe"; \
  ValueType: string; ValueName: ""; ValueData: "{app}\alive.exe"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\alive.exe"; \
  ValueType: string; ValueName: "Path"; ValueData: "{app}"; Flags: uninsdeletekey

[Run]
Filename: "{app}\alive.exe"; Description: "{cm:LaunchProgram,Alive}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\ffmpeg.exe"

[Code]
function FindFFmpeg(const Dir: String; var Found: String): Boolean;
var
  FindRec: TFindRec;
  SubDir: String;
begin
  Result := False;
  if FindFirst(Dir + '\*', FindRec) then
  begin
    try
      repeat
        if (FindRec.Attributes and FILE_ATTRIBUTE_DIRECTORY) <> 0 then
        begin
          if (FindRec.Name <> '.') and (FindRec.Name <> '..') then
          begin
            SubDir := Dir + '\' + FindRec.Name;
            if FindFFmpeg(SubDir, Found) then
            begin
              Result := True;
              Exit;
            end;
          end;
        end
        else if CompareText(FindRec.Name, 'ffmpeg.exe') = 0 then
        begin
          Found := Dir + '\' + FindRec.Name;
          Result := True;
          Exit;
        end;
      until not FindNext(FindRec);
    finally
      FindClose(FindRec);
    end;
  end;
end;

procedure RemoveLegacyInstall;
begin
  RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Alive');
  RegDeleteKeyIncludingSubkeys(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Alive');
  DeleteFile(ExpandConstant('{app}\uninstall.ps1'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
  I: Integer;
begin
  Result := '';
  NeedsRestart := False;

  if CheckForMutexes('alive-screen-recorder') then
  begin
    if WizardSilent then
    begin
      Result := 'Alive is running. Close it before installing.';
      Exit;
    end;

    if MsgBox('Alive is running. Close it now and continue?', mbConfirmation, MB_YESNO) <> IDYES then
    begin
      Result := 'Installation cancelled: close Alive first.';
      Exit;
    end;

    Exec(ExpandConstant('{app}\alive.exe'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    for I := 0 to 15 do
    begin
      if not CheckForMutexes('alive-screen-recorder') then
        Break;
      Sleep(500);
    end;
    if CheckForMutexes('alive-screen-recorder') then
    begin
      Exec('taskkill.exe', '/F /IM alive.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
      Sleep(700);
    end;

    if CheckForMutexes('alive-screen-recorder') then
      Result := 'Could not close Alive. Quit it from the tray and try again.';
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Found: String;
  ResultCode: Integer;
  FfmpegPath: String;
begin
  if CurStep = ssInstall then
  begin
    RemoveLegacyInstall;
  end;

  if CurStep = ssPostInstall then
  begin
    FfmpegPath := ExpandConstant('{app}\ffmpeg.exe');

    if not FileExists(FfmpegPath) then
    begin
      if FindFFmpeg(ExpandConstant('{tmp}\alive-ffmpeg'), Found) then
        CopyFile(Found, FfmpegPath, False);
    end;

    DelTree(ExpandConstant('{tmp}\alive-ffmpeg'), True, True, True);

    if not FileExists(FfmpegPath) then
    begin
      MsgBox('FFmpeg was not installed. Use the offline installer or add ffmpeg.exe to the installation folder.', mbError, MB_OK);
      Abort;
    end;

    if not Exec(FfmpegPath, '-version', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) or (ResultCode <> 0) then
    begin
      MsgBox('The installed FFmpeg could not be started. Please reinstall using the offline installer.', mbError, MB_OK);
      Abort;
    end;
  end;
end;

procedure DeinitializeSetup;
begin
  DelTree(ExpandConstant('{tmp}\alive-ffmpeg'), True, True, True);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ResultCode: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    Exec(ExpandConstant('{app}\alive.exe'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    Sleep(1500);
  end;
end;

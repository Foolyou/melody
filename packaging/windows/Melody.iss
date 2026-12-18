#ifndef SourceDir
#define SourceDir "..\..\target\windows\release"
#endif
#ifndef Version
#define Version "0.1.0"
#endif

[Setup]
AppId=Melody.Workstation
AppName=Melody
AppVersion={#Version}
AppPublisher=Melody
DefaultDirName={localappdata}\Programs\Melody
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
DisableProgramGroupPage=yes
DisableWelcomePage=no
DisableDirPage=no
AllowNoIcons=yes
SetupIconFile=Melody.ico
UninstallDisplayIcon={app}\melody-app.exe
OutputDir=..\..\artifacts
OutputBaseFilename=Melody-{#Version}-windows-x64
Compression=lzma2/fast
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
SetupLogging=no
UsePreviousLanguage=no
VersionInfoVersion={#Version}.0

[Languages]
Name: en; MessagesFile: compiler:Default.isl
Name: zh; MessagesFile: compiler:Languages\ChineseSimplified.isl

[CustomMessages]
en.Running=Please exit Melody and stop each local Manager and Server before continuing. No tasks were interrupted.
zh.Running=请先退出 Melody，再停止本机各实例的 Manager 和 Server。正在运行的任务已保留。
en.Conflict=This directory already contains another program. Choose a different folder.
zh.Conflict=此目录已包含其他程序。请选择其他文件夹。
en.Startup=Could not remove Melody login entries. Check access and try again.
zh.Startup=无法移除 Melody 登录自启设置。请检查权限后重试。

[Files]
Source: "{#SourceDir}\melody.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\melody-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "installation.id"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Melody"; Filename: "{app}\melody-app.exe"; WorkingDir: "{app}"; Check: not WizardNoIcons

[Code]
function InUse(const Name: String): Boolean;
var
  Handle: TFileStream;
begin
  Result := False;
  if not FileExists(Name) then exit;
  try
    Handle := TFileStream.Create(Name, fmOpenReadWrite or fmShareExclusive);
    Handle.Free;
  except
    Result := True;
  end;
end;

function AppRunning(): Boolean;
begin
  Result := InUse(ExpandConstant('{app}\melody-app.exe')) or
            InUse(ExpandConstant('{app}\melody.exe'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Id: AnsiString;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\melody-app.exe')) or FileExists(ExpandConstant('{app}\melody.exe')) then
    if not LoadStringFromFile(ExpandConstant('{app}\installation.id'), Id) or
       (Trim(String(Id)) <> 'Melody.Workstation') then begin
      Result := CustomMessage('Conflict');
      exit;
    end;
  if AppRunning() then Result := CustomMessage('Running');
end;

function InitializeUninstall(): Boolean;
begin
  Result := not AppRunning();
  if not Result then SuppressibleMsgBox(CustomMessage('Running'), mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Code: Integer;
  Cli: String;
begin
  if Step = usUninstall then begin
    Cli := ExpandConstant('{app}\melody.exe');
    if FileExists(Cli) then
      if not Exec(Cli, 'unregister-installation', ExpandConstant('{app}'), SW_HIDE,
                  ewWaitUntilTerminated, Code) or (Code <> 0) then
        RaiseException(CustomMessage('Startup'));
  end;
end;

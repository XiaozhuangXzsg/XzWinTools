; XzIsland Native Inno Setup 6 Installer Script
; 由 scripts/build-release.ps1 或 GitHub Actions 调用 ISCC.exe 编译

#ifndef MyAppVersion
  #define MyAppVersion "6.8.0"
#endif

#ifndef StageDir
  #define StageDir "..\dist\XzIsland-v6.8.0-x64"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

#ifndef OutputBaseName
  #define OutputBaseName "XzIsland-Setup-v6.8.0-x64"
#endif

#define MyAppName "XzIsland Native"
#define MyAppExeName "xz-island.exe"
#define MyAppRepo "https://github.com/XiaozhuangXzsg/XzWinTools"

[Setup]
AppId={{B8F6C2C4-31E4-4E53-A7B9-9A617D38C402}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} v{#MyAppVersion}
AppPublisher=XiaozhuangXzsg
AppPublisherURL={#MyAppRepo}
AppSupportURL={#MyAppRepo}/issues
AppUpdatesURL={#MyAppRepo}/releases
DefaultDirName={localappdata}\Programs\XzIsland
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
LicenseFile={#StageDir}\docs\LICENSE
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseName}
SetupIconFile=..\assets\icons\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
AllowNoIcons=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式 (Create Desktop Shortcut)"; GroupDescription: "附加选项 (Additional Tasks):"; Flags: unchecked
Name: "autostart"; Description: "开机自动启动 XzIsland Native (Launch on Windows startup)"; GroupDescription: "附加选项 (Additional Tasks):"; Flags: unchecked

[Dirs]
Name: "{app}\plugins"
Name: "{app}\data"
Name: "{app}\data\lyrics"
Name: "{app}\ai"
Name: "{app}\docs"
Name: "{app}\browser-companion"

[Files]
; 主程序始终覆盖更新
Source: "{#StageDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
; AI 引导包、浏览器字幕伴侣扩展与发行文档随版本同步更新
Source: "{#StageDir}\ai\*"; DestDir: "{app}\ai"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\browser-companion\*"; DestDir: "{app}\browser-companion"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
Source: "{#StageDir}\docs\*"; DestDir: "{app}\docs"; Flags: ignoreversion recursesubdirs createallsubdirs
; 插件目录：仅补充缺失示例与说明，绝不覆盖或删除用户已有插件！
Source: "{#StageDir}\plugins\README.md"; DestDir: "{app}\plugins"; Flags: ignoreversion
Source: "{#StageDir}\plugins\_example-status-card\*"; DestDir: "{app}\plugins\_example-status-card"; Flags: onlyifdoesntexist recursesubdirs createallsubdirs
Source: "{#StageDir}\plugins\temp-dns-cleaner\*"; DestDir: "{app}\plugins\temp-dns-cleaner"; Flags: onlyifdoesntexist recursesubdirs createallsubdirs

[Icons]
Name: "{userprograms}\{#MyAppName}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{userprograms}\{#MyAppName}\XzIsland 设置中心"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--settings"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "XzIsland"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#MyAppExeName}"; ValueType: string; ValueData: "{app}\{#MyAppExeName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#MyAppExeName}"; ValueType: string; ValueName: "Path"; ValueData: "{app}"

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "立即启动 XzIsland Native"; Flags: nowait postinstall skipifsilent

[Code]
function InitializeUninstall: Boolean;
var
  AppExe: String;
  ResultCode: Integer;
begin
  AppExe := ExpandConstant('{app}\{#MyAppExeName}');
  Result := not FileExists(AppExe);
  if not Result then
    if Exec(AppExe, '--shutdown-for-uninstall', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
      Result := ResultCode = 0;
  if (not Result) and (not UninstallSilent) then
    MsgBox('无法退出 XzIsland。请关闭托盘程序和悬浮窗后重试。' + #13#10 +
      'Close XzIsland and its widgets, then try again.', mbError, MB_OK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ProfileDir: String;
  LegacyLocalDir: String;
  HasAnyData: Boolean;
begin
  if CurUninstallStep <> usPostUninstall then
    Exit;

  RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'XzIsland');
  RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\App Paths\xz-island.exe');
  RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\XzIsland');
  ProfileDir := ExpandConstant('{userappdata}\XzIsland');
  LegacyLocalDir := ExpandConstant('{localappdata}\XzIsland');
  HasAnyData := DirExists(ProfileDir) or DirExists(LegacyLocalDir);
  if UninstallSilent or (not HasAnyData) then
    Exit;

  if MsgBox('是否永久删除 XzIsland 的全部个人用户数据？' + #13#10 +
    '包含：灵动岛设置、悬浮窗开关与位置、时区/天气/速记、个性化主题、歌词偏移、邮件凭据及已安装插件。' + #13#10 +
    ProfileDir + #13#10#13#10 +
    '选择「否」（默认）将保留所有用户数据，日后重装或更新版本时可无损继承。' + #13#10 +
    'Delete all XzIsland user data and plugins? Choose No (default) to keep them for future installs.',
    mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
  begin
    if DirExists(ProfileDir) and (not DelTree(ProfileDir, True, True, True)) then
      MsgBox('部分个人数据无法删除。请检查文件夹：' + #13#10 + ProfileDir, mbError, MB_OK);
    if DirExists(LegacyLocalDir) then
      DelTree(LegacyLocalDir, True, True, True);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  AppExe: String;
  ResultCode: Integer;
begin
  Result := '';
  AppExe := ExpandConstant('{app}\{#MyAppExeName}');
  // First attempt graceful shutdown (also restores managed toast/DND state on recent builds).
  if FileExists(AppExe) then
    Exec(AppExe, '--shutdown-for-uninstall', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  // Fallback: terminate any remaining instances (e.g. older builds lacking --shutdown-for-uninstall
  // or portable copies running from another directory) so file replacement never blocks.
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#MyAppExeName} /T', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

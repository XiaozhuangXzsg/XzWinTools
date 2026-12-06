; XzIsland Native Inno Setup 6 Installer Script
; 由 scripts/build-release.ps1 或 GitHub Actions 调用 ISCC.exe 编译

#ifndef MyAppVersion
  #define MyAppVersion "4.1.0"
#endif

#ifndef StageDir
  #define StageDir "..\dist\XzIsland-v4.1.0-x64"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

#ifndef OutputBaseName
  #define OutputBaseName "XzIsland-Setup-v4.1.0-x64"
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
AppMutex=Local\XzIsland.Main.SingleInstance,Local\XzIsland.Settings.SingleInstance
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

[Files]
; 主程序始终覆盖更新
Source: "{#StageDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
; AI 引导包与发行文档随版本同步更新
Source: "{#StageDir}\ai\*"; DestDir: "{app}\ai"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#StageDir}\docs\*"; DestDir: "{app}\docs"; Flags: ignoreversion recursesubdirs createallsubdirs
; 插件目录：仅补充缺失示例与说明，绝不覆盖或删除用户已有插件！
Source: "{#StageDir}\plugins\README.md"; DestDir: "{app}\plugins"; Flags: ignoreversion
Source: "{#StageDir}\plugins\_example-status-card\*"; DestDir: "{app}\plugins\_example-status-card"; Flags: onlyifdoesntexist recursesubdirs createallsubdirs
Source: "{#StageDir}\plugins\temp-dns-cleaner\*"; DestDir: "{app}\plugins\temp-dns-cleaner"; Flags: onlyifdoesntexist recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autoprograms}\XzIsland 设置中心"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--settings"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "XzIsland"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "立即启动 XzIsland Native"; Flags: nowait postinstall skipifsilent

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  // 覆盖升级前优雅终止后台托盘实例，避免 exe 文件被占用
  Exec('taskkill.exe', '/F /T /IM xz-island.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(250);
  Result := '';
end;

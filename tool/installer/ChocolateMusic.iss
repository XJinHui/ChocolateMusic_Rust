#ifndef AppVersion
  #error AppVersion is required. Use tool/build_installer.ps1
#endif
#define AppName "巧克力音乐"
#define AppExe "chocolatemusic.exe"
#define AppUrl "https://github.com/XJinHui/ChocolateMusic_Rust"
#define SourceDir "..\..\dist\ChocolateMusic-" + AppVersion + "-gpui-windows-x64"

[Setup]
AppId=com.xjh.chocolatemusic.gpui
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=XJinHui
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases/latest
VersionInfoCompany=XJinHui
VersionInfoProductName=Chocolate Music
VersionInfoDescription=巧克力音乐安装程序
VersionInfoVersion={#AppVersion}.0
DefaultDirName={localappdata}\Programs\ChocolateMusic
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
AllowNoIcons=yes
DisableWelcomePage=no
DisableDirPage=no
UsePreviousAppDir=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName} {#AppVersion}
WizardStyle=modern
WizardImageFile=..\..\target\installer-art\wizard.bmp
WizardSmallImageFile=..\..\target\installer-art\logo.bmp
SetupIconFile=..\..\desktop\icons\icon.ico
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
OutputDir=..\..\dist
OutputBaseFilename=ChocolateMusic-{#AppVersion}-windows-x64-setup

[Languages]
Name: "zhcn"; MessagesFile: "compiler:Default.isl,ChineseSimplified.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\Bootstrap-Icons-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"
Name: "{group}\{cm:UninstallProgram,{#AppName}}"; Filename: "{uninstallexe}"
Name: "{userdesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

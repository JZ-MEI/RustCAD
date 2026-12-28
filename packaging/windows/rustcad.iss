; RustCAD Inno Setup installer script
#define MyAppName "RustCAD"
#define MyAppVersion "0.8.0"
#define MyAppPublisher "RustCAD"
#define MyAppExeName "RustCAD.exe"

[Setup]
AppId={{B8E8F6B7-4E4F-4B7A-9E8A-2C3B5F1D7A90}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\RustCAD
DefaultGroupName=RustCAD
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\..\dist
OutputBaseFilename=RustCAD-0.8.0-win64-setup
SetupIconFile=rustcad.ico
UninstallDisplayIcon={app}\rustcad.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern light
DisableWelcomePage=no
WizardImageFile=wizard_banner.bmp
WizardSmallImageFile=wizard_small.bmp
WizardImageStretch=yes
WizardImageBackColor=$00F5F1EE
WizardSmallImageBackColor=$00F8F6F4
WizardBackColor=$00F8F6F4
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
VersionInfoVersion=0.8.0.0
VersionInfoCompany=RustCAD
VersionInfoDescription=RustCAD 安装程序
VersionInfoProductName=RustCAD
VersionInfoProductVersion=0.8.0

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "startmenu"; Description: "创建开始菜单快捷方式"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\..\dist\stage\RustCAD.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\stage\cad-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\stage\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\stage\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\stage\demo.rcad"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\stage\rustcad.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\stage\LICENSE-tabler.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\stage\LICENSE-lucide.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\RustCAD"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; IconFilename: "{app}\rustcad.ico"; Tasks: startmenu
Name: "{group}\Uninstall RustCAD"; Filename: "{uninstallexe}"; Tasks: startmenu
Name: "{autodesktop}\RustCAD"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; IconFilename: "{app}\rustcad.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[CustomMessages]
AdditionalIcons=附加快捷方式：
CreateDesktopIcon=创建桌面快捷方式(&D)
LaunchProgram=启动 %1

[Messages]
SetupAppTitle=安装程序
SetupWindowTitle=RustCAD 安装程序
UninstallAppTitle=卸载
UninstallAppFullTitle=%1 卸载
ButtonBack=< 上一步(&B)
ButtonNext=下一步(&N) >
ButtonInstall=安装(&I)
ButtonOK=确定
ButtonCancel=取消
ButtonYes=是(&Y)
ButtonNo=否(&N)
ButtonFinish=完成(&F)
ButtonBrowse=浏览(&B)...
ButtonWizardBrowse=浏览(&B)...
ButtonNewFolder=新建文件夹(&M)
WelcomeLabel1=欢迎使用 [name] 安装向导
WelcomeLabel2=即将在你的计算机上安装 [name/ver]。%n%n建议先关闭其他正在运行的程序，然后继续。
WizardSelectDir=选择安装位置
SelectDirDesc=将 [name] 安装到哪里？
SelectDirLabel3=安装程序将把 [name] 安装到以下文件夹。
SelectDirBrowseLabel=点击“下一步”继续。如需更改安装位置，请点击“浏览”。
DiskSpaceGBLabel=至少需要 [gb] GB 可用磁盘空间。
DiskSpaceMBLabel=至少需要 [mb] MB 可用磁盘空间。
WizardSelectTasks=选择附加任务
SelectTasksDesc=安装时还需要执行哪些附加任务？
SelectTasksLabel2=选择安装 [name] 时需要执行的附加任务，然后点击“下一步”。
WizardReady=准备安装
ReadyLabel1=安装程序已准备好在你的计算机上安装 [name]。
ReadyLabel2a=点击“安装”开始安装；如需检查或修改设置，请点击“上一步”。
ReadyLabel2b=点击“安装”开始安装。
WizardPreparing=正在准备安装
PreparingDesc=正在准备在计算机上安装 [name]...
WizardInstalling=正在安装
InstallingLabel=请稍候，正在安装 [name]...
FinishedHeadingLabel=[name] 安装完成
FinishedLabelNoIcons=[name] 已成功安装到你的计算机。
FinishedLabel=[name] 已成功安装到你的计算机，可通过已创建的快捷方式启动。
ClickFinish=点击“完成”退出安装程序。
PrivilegesRequiredOverrideTitle=选择安装模式
PrivilegesRequiredOverrideInstruction=请选择安装模式
PrivilegesRequiredOverrideText1=%1 可以安装给所有用户（需要管理员权限），也可以仅安装给当前用户。
PrivilegesRequiredOverrideText2=%1 可以仅安装给当前用户，也可以安装给所有用户（需要管理员权限）。
PrivilegesRequiredOverrideAllUsers=为所有用户安装(&A)
PrivilegesRequiredOverrideAllUsersRecommended=为所有用户安装（推荐）(&A)
PrivilegesRequiredOverrideCurrentUser=仅为我安装(&M)
PrivilegesRequiredOverrideCurrentUserRecommended=仅为我安装（推荐）(&M)
ExitSetupTitle=退出安装
ExitSetupMessage=安装尚未完成。如果现在退出，程序将不会安装。%n%n稍后可以重新运行安装程序完成安装。%n%n确定要退出吗？
ConfirmUninstall=确定要完全卸载 %1 及其所有组件吗？
UninstallStatusLabel=请稍候，正在卸载 %1...
UninstalledAll=%1 已从你的计算机上成功卸载。
UninstalledMost=%1 卸载完成。%n%n部分项目无法删除，可能需要手动清理。
UninstallAppRunningError=卸载程序检测到 %1 正在运行。%n%n请关闭所有实例后点击“确定”继续，或点击“取消”退出。
WizardUninstalling=正在卸载
StatusUninstalling=正在卸载 %1...
ClickNext=点击“下一步”继续，或点击“取消”退出安装程序。
ReadyMemoDir=安装位置：
ReadyMemoGroup=开始菜单文件夹：
ReadyMemoTasks=附加任务：
ReadyMemoType=安装类型：
CannotContinue=安装程序无法继续，请点击“取消”退出。
DiskSpaceWarningTitle=磁盘空间不足
DiskSpaceWarning=安装至少需要 %1 KB 可用空间，但所选磁盘仅有 %2 KB 可用。%n%n是否仍要继续？
ConfirmTitle=确认
ErrorTitle=错误
StatusClosingApplications=正在关闭应用程序...
StatusCreateDirs=正在创建目录...
StatusExtractFiles=正在解压文件...
StatusCreateIcons=正在创建快捷方式...
StatusCreateRegistryEntries=正在写入注册表...
StatusRegisterFiles=正在注册文件...
StatusSavingUninstall=正在保存卸载信息...
StatusRunProgram=正在完成安装...
StatusRollback=正在回滚更改...
ErrorCreatingDir=安装程序无法创建目录“%1”
UninstallNotFound=文件“%1”不存在，无法卸载。
UninstalledMost=卸载完成。%n%n部分文件无法删除，可能需要手动清理。

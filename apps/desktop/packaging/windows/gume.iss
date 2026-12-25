; Windows installer for Gume, built by .github/workflows/desktop-release.yml:
;   iscc /DAppVersion=0.8.0 /DSourceDir=dist\Gume /DOutputDir=dist gume.iss
; Installs for the current user by default (no administrator rights needed),
; or for everyone if the user picks that in the first dialog.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\\..\\..\\..\\dist\\Gume"
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
AppId={{283CEED4-60AE-4C38-BFBB-5BA84A2DC946}
AppName=Gume
AppVersion={#AppVersion}
AppVerName=Gume {#AppVersion}
AppPublisher=Gume
AppPublisherURL=https://github.com/gume-app/gume
DefaultDirName={autopf}\Gume
DefaultGroupName=Gume
DisableProgramGroupPage=yes
; Not the menu folder of OpenCut, as the app was called.
UsePreviousGroup=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir={#OutputDir}
OutputBaseFilename=Gume-{#AppVersion}-windows-x86_64-setup
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\Gume.exe
UninstallDisplayName=Gume
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[InstallDelete]
; This updates OpenCut in the folder it is in: its program and shortcuts go.
Type: files; Name: "{app}\OpenCut.exe"
Type: files; Name: "{autoprograms}\OpenCut\OpenCut.lnk"
Type: dirifempty; Name: "{autoprograms}\OpenCut"
Type: files; Name: "{autodesktop}\OpenCut.lnk"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Gume"; Filename: "{app}\Gume.exe"
Name: "{autodesktop}\Gume"; Filename: "{app}\Gume.exe"; Tasks: desktopicon

[Registry]
; Double-clicking a .gume project opens it in Gume.
Root: HKA; Subkey: "Software\Classes\.gume"; ValueType: string; ValueName: ""; ValueData: "Gume.Project"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.opencut"; ValueType: string; ValueName: ""; ValueData: "Gume.Project"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Gume.Project"; ValueType: string; ValueName: ""; ValueData: "Gume project"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Gume.Project\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\Gume.exe,0"
Root: HKA; Subkey: "Software\Classes\Gume.Project\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\Gume.exe"" ""%1"""

[Run]
Filename: "{app}\Gume.exe"; Description: "{cm:LaunchProgram,Gume}"; Flags: nowait postinstall skipifsilent

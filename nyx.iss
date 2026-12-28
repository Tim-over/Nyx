; Installateur Windows de Nyx (Inno Setup).
; Produit dist\Nyx-Setup-<version>.exe : assistant d'installation classique,
; raccourcis, déclaration comme navigateur, désinstallation propre.
;
; Le plus simple : lancer build-installer.ps1 (compile Nyx puis ce script).
; À la main :  cargo build --release   puis   iscc nyx.iss

#ifndef MyAppVersion
  #define MyAppVersion "0.8.1"
#endif
#define MyAppName "Nyx"
#define MyAppExe "Nyx.exe"

[Setup]
; Identifiant fixe : NE PAS le changer, il permet les mises à jour par-dessus l'ancienne version.
AppId={{81A8C6FB-3DDC-4378-ABD9-E1FE030F8468}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher=Tim-over
AppComments=Navigateur web léger écrit en Rust
; Installation pour l'utilisateur courant par défaut (pas besoin d'être administrateur) ;
; l'assistant propose aussi « pour tous les utilisateurs ».
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=dist
OutputBaseFilename=Nyx-Setup-{#MyAppVersion}
SetupIconFile=assets\nyx.ico
UninstallDisplayIcon={app}\{#MyAppExe}
UninstallDisplayName={#MyAppName}
WizardStyle=modern
Compression=lzma2/ultra64
SolidCompression=yes
; Ferme Nyx s'il est ouvert pendant une mise à jour
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "browser"; Description: "Déclarer Nyx comme navigateur web (pour pouvoir le choisir par défaut)"; GroupDescription: "Intégration à Windows :"

[Files]
Source: "target\release\nyx-browser.exe"; DestDir: "{app}"; DestName: "{#MyAppExe}"; Flags: ignoreversion
Source: "assets\nyx.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"; Comment: "Navigateur web léger"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"; Tasks: desktopicon

[Registry]
; HKA = HKCU (installation personnelle) ou HKLM (pour tous), selon le choix fait dans l'assistant.
; Type de fichier « page web Nyx »
Root: HKA; Subkey: "Software\Classes\NyxHTML"; ValueType: string; ValueName: ""; ValueData: "Page web Nyx"; Flags: uninsdeletekey; Tasks: browser
Root: HKA; Subkey: "Software\Classes\NyxHTML\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExe}"",0"; Tasks: browser
Root: HKA; Subkey: "Software\Classes\NyxHTML\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExe}"" ""%1"""; Tasks: browser
; Fiche « navigateur » lue par Windows (Paramètres > Applications par défaut)
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx"; ValueType: string; ValueName: ""; ValueData: "Nyx"; Flags: uninsdeletekey; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExe}"",0"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExe}"""; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Nyx"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Navigateur web léger"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: """{app}\{#MyAppExe}"",0"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "NyxHTML"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "NyxHTML"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "NyxHTML"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "NyxHTML"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "NyxHTML"; Tasks: browser
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Nyx\Capabilities\FileAssociations"; ValueType: string; ValueName: ".svg"; ValueData: "NyxHTML"; Tasks: browser
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Nyx"; ValueData: "Software\Clients\StartMenuInternet\Nyx\Capabilities"; Flags: uninsdeletevalue; Tasks: browser

[Run]
Filename: "{app}\{#MyAppExe}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent
Filename: "ms-settings:defaultapps"; Description: "Choisir Nyx comme navigateur par défaut (Paramètres Windows)"; Flags: shellexec nowait postinstall skipifsilent unchecked; Tasks: browser

; Nyx peut tourner sans fenêtre (musique) : on l'arrête avant de désinstaller
[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im {#MyAppExe}"; Flags: runhidden; RunOnceId: "StopNyx"

; Les données de l'utilisateur (%APPDATA%\Nyx : favoris, historique, réglages) sont
; volontairement conservées à la désinstallation.

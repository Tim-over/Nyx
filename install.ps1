# Installe Nyx comme une vraie application Windows (pour l'utilisateur courant, sans droits admin) :
#  - compile la version optimisée ;
#  - copie Nyx.exe dans %LOCALAPPDATA%\Programs\Nyx ;
#  - crée les raccourcis Bureau + menu Démarrer ;
#  - déclare Nyx comme navigateur (il apparaît dans Paramètres > Applications par défaut) ;
#  - l'ajoute à « Ajout/Suppression de programmes » (désinstallable proprement).
#
# Utilisation (PowerShell, dans le dossier du projet) :
#   powershell -ExecutionPolicy Bypass -File .\install.ps1

$ErrorActionPreference = "Stop"
$ProjectDir = $PSScriptRoot
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Nyx"
$Exe = Join-Path $InstallDir "Nyx.exe"

Write-Host "1/5 Compilation de Nyx (version optimisée)..." -ForegroundColor Cyan
Push-Location $ProjectDir
cargo build --release
if ($LASTEXITCODE -ne 0) { Pop-Location; throw "La compilation a échoué." }
Pop-Location

Write-Host "2/5 Copie dans $InstallDir" -ForegroundColor Cyan
# Nyx ouvert empêcherait la copie : on le ferme
Get-Process -Name "Nyx" -ErrorAction SilentlyContinue | Stop-Process -Force
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item (Join-Path $ProjectDir "target\release\nyx-browser.exe") $Exe -Force
Copy-Item (Join-Path $ProjectDir "assets\nyx.ico") (Join-Path $InstallDir "nyx.ico") -Force
Copy-Item (Join-Path $ProjectDir "uninstall.ps1") (Join-Path $InstallDir "uninstall.ps1") -Force

Write-Host "3/5 Raccourcis Bureau et menu Démarrer" -ForegroundColor Cyan
$Shell = New-Object -ComObject WScript.Shell
$Targets = @(
    (Join-Path ([Environment]::GetFolderPath("Desktop")) "Nyx.lnk"),
    (Join-Path ([Environment]::GetFolderPath("Programs")) "Nyx.lnk")
)
foreach ($Path in $Targets) {
    $Link = $Shell.CreateShortcut($Path)
    $Link.TargetPath = $Exe
    $Link.WorkingDirectory = $InstallDir
    $Link.IconLocation = "$Exe,0"
    $Link.Description = "Nyx — navigateur web léger"
    $Link.Save()
}

Write-Host "4/5 Déclaration comme navigateur web" -ForegroundColor Cyan
$Cmd = "`"$Exe`" `"%1`""
function Set-Key($Path, $Values) {
    New-Item -Path $Path -Force | Out-Null
    foreach ($Name in $Values.Keys) {
        $Key = if ($Name -eq "(default)") { "(Default)" } else { $Name }
        Set-ItemProperty -Path $Path -Name $Key -Value $Values[$Name]
    }
}
# Type de fichier « page web Nyx »
Set-Key "HKCU:\Software\Classes\NyxHTML" @{ "(default)" = "Page web Nyx" }
Set-Key "HKCU:\Software\Classes\NyxHTML\DefaultIcon" @{ "(default)" = "$Exe,0" }
Set-Key "HKCU:\Software\Classes\NyxHTML\shell\open\command" @{ "(default)" = $Cmd }
# Fiche « navigateur » lue par Windows
$Client = "HKCU:\Software\Clients\StartMenuInternet\Nyx"
Set-Key $Client @{ "(default)" = "Nyx" }
Set-Key "$Client\DefaultIcon" @{ "(default)" = "$Exe,0" }
Set-Key "$Client\shell\open\command" @{ "(default)" = "`"$Exe`"" }
Set-Key "$Client\Capabilities" @{
    "ApplicationName" = "Nyx"
    "ApplicationDescription" = "Navigateur web léger"
    "ApplicationIcon" = "$Exe,0"
}
Set-Key "$Client\Capabilities\URLAssociations" @{ "http" = "NyxHTML"; "https" = "NyxHTML" }
Set-Key "$Client\Capabilities\FileAssociations" @{ ".htm" = "NyxHTML"; ".html" = "NyxHTML"; ".pdf" = "NyxHTML"; ".svg" = "NyxHTML" }
Set-Key "HKCU:\Software\RegisteredApplications" @{ "Nyx" = "Software\Clients\StartMenuInternet\Nyx\Capabilities" }

Write-Host "5/5 Ajout à la liste des programmes installés" -ForegroundColor Cyan
Set-Key "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nyx" @{
    "DisplayName" = "Nyx"
    "DisplayIcon" = "$Exe,0"
    "Publisher" = "Tim-over"
    "DisplayVersion" = "0.2.0"
    "InstallLocation" = $InstallDir
    "UninstallString" = "powershell -ExecutionPolicy Bypass -File `"$InstallDir\uninstall.ps1`""
    "NoModify" = 1
    "NoRepair" = 1
}

Write-Host ""
Write-Host "Nyx est installé ! Raccourcis créés sur le Bureau et dans le menu Démarrer." -ForegroundColor Green
$Answer = Read-Host "Ouvrir les Paramètres pour choisir Nyx comme navigateur par défaut ? (o/n)"
if ($Answer -match "^[oOyY]") { Start-Process "ms-settings:defaultapps" }
Start-Process $Exe

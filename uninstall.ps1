# Désinstalle Nyx (programme, raccourcis, déclarations dans le registre).
# Vos données (favoris, historique, réglages) dans %APPDATA%\Nyx sont conservées,
# sauf si vous répondez « o » à la dernière question.

$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Nyx"

Get-Process -Name "Nyx" -ErrorAction SilentlyContinue | Stop-Process -Force

Remove-Item (Join-Path ([Environment]::GetFolderPath("Desktop")) "Nyx.lnk") -ErrorAction SilentlyContinue
Remove-Item (Join-Path ([Environment]::GetFolderPath("Programs")) "Nyx.lnk") -ErrorAction SilentlyContinue

Remove-Item "HKCU:\Software\Classes\NyxHTML" -Recurse -ErrorAction SilentlyContinue
Remove-Item "HKCU:\Software\Clients\StartMenuInternet\Nyx" -Recurse -ErrorAction SilentlyContinue
Remove-ItemProperty "HKCU:\Software\RegisteredApplications" -Name "Nyx" -ErrorAction SilentlyContinue
Remove-Item "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nyx" -Recurse -ErrorAction SilentlyContinue

# Le script tourne peut-être depuis le dossier d'installation : on le supprime en différé.
Start-Process cmd -ArgumentList "/c timeout /t 2 >nul & rmdir /s /q `"$InstallDir`"" -WindowStyle Hidden

$Answer = Read-Host "Supprimer aussi vos données (favoris, historique, réglages) ? (o/n)"
if ($Answer -match "^[oOyY]") {
    Remove-Item (Join-Path $env:APPDATA "Nyx") -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host "Nyx a été désinstallé." -ForegroundColor Green

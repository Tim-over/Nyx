# Crée l'installateur Windows de Nyx : dist\Nyx-Setup-<version>.exe
#
# Utilisation (PowerShell, dans le dossier du projet) :
#   powershell -ExecutionPolicy Bypass -File .\build-installer.ps1
#
# Étapes : trouve (ou installe) Inno Setup, compile Nyx en version optimisée,
# génère l'installateur, puis ouvre le dossier dist.

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

# --- 1. Version lue dans Cargo.toml (une seule source de vérité) ---
$Version = (Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "Nyx version $Version" -ForegroundColor Cyan

# --- 2. Trouver le compilateur d'Inno Setup (ISCC.exe) ---
function Find-Iscc {
    $cmd = Get-Command "iscc.exe" -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $roots = @(${env:ProgramFiles(x86)}, $env:ProgramFiles, (Join-Path $env:LOCALAPPDATA "Programs")) | Where-Object { $_ }
    foreach ($root in $roots) {
        # Inno Setup 7, 6… : on prend la version la plus récente trouvée
        $found = Get-ChildItem -Path $root -Directory -Filter "Inno Setup*" -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            ForEach-Object { Join-Path $_.FullName "ISCC.exe" } |
            Where-Object { Test-Path $_ } |
            Select-Object -First 1
        if ($found) { return $found }
    }
    return $null
}

$Iscc = Find-Iscc
if (-not $Iscc) {
    Write-Host "Inno Setup n'est pas installé (outil gratuit qui fabrique les installateurs)." -ForegroundColor Yellow
    $answer = Read-Host "L'installer maintenant avec winget ? (o/n)"
    if ($answer -notmatch "^[oOyY]") { throw "Inno Setup est nécessaire : https://jrsoftware.org/isdl.php" }
    winget install --id JRSoftware.InnoSetup -e -s winget --accept-package-agreements --accept-source-agreements
    $Iscc = Find-Iscc
    if (-not $Iscc) { throw "Inno Setup installé mais ISCC.exe introuvable : relancez ce script dans un nouveau PowerShell." }
}
Write-Host "Inno Setup : $Iscc" -ForegroundColor DarkGray

# --- 3. Compiler Nyx ---
Write-Host "Compilation de Nyx (version optimisée)..." -ForegroundColor Cyan
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "La compilation de Nyx a échoué." }

# --- 4. Générer l'installateur ---
Write-Host "Création de l'installateur..." -ForegroundColor Cyan
& $Iscc "/DMyAppVersion=$Version" "nyx.iss"
if ($LASTEXITCODE -ne 0) { throw "Inno Setup a échoué (voir les messages ci-dessus)." }

$Setup = Join-Path $PSScriptRoot "dist\Nyx-Setup-$Version.exe"
Write-Host ""
Write-Host "Installateur prêt : $Setup" -ForegroundColor Green
Write-Host "Vous pouvez l'envoyer à n'importe qui : pas besoin de Rust pour l'installer."
Start-Process explorer.exe -ArgumentList "/select,`"$Setup`""

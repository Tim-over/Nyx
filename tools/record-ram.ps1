# Enregistre la mémoire de chaque processus de Nyx (toutes les 3 secondes).
#
# Utilisation (PowerShell, dans le dossier du projet) :
#   powershell -ExecutionPolicy Bypass -File .\tools\record-ram.ps1
# Ctrl+C pour arrêter. Résultat : target\mesures\ram.jsonl (une ligne JSON par relevé).
#
# Seuls Nyx et ses propres processus WebView2 sont lus (pas ceux des autres applications).
# Aucune adresse de page n'est enregistrée.

param([int]$IntervalSeconds = 3, [int]$MaxMinutes = 120)

$ProjectDir = Split-Path $PSScriptRoot -Parent
$OutDir = Join-Path $ProjectDir "target\mesures"
$OutFile = Join-Path $OutDir "ram.jsonl"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

function Get-Arg($CommandLine, $Name) {
    # --nom=valeur ou --nom="valeur avec espaces"
    if ($CommandLine -match "--$Name=(`"[^`"]*`"|\S+)") { return $Matches[1].Trim('"') }
    return ""
}

# Processus Nyx + tous leurs descendants
function Get-NyxTree {
    $All = @(Get-CimInstance Win32_Process -Filter "Name='Nyx.exe' OR Name='nyx-browser.exe' OR Name='msedgewebview2.exe'")
    $Ids = @{}
    foreach ($P in $All) { if ($P.Name -ne "msedgewebview2.exe") { $Ids[[int]$P.ProcessId] = $true } }
    do {
        $Added = $false
        foreach ($P in $All) {
            if (-not $Ids[[int]$P.ProcessId] -and $Ids[[int]$P.ParentProcessId]) {
                $Ids[[int]$P.ProcessId] = $true
                $Added = $true
            }
        }
    } while ($Added)
    return @($All | Where-Object { $Ids[[int]$_.ProcessId] })
}

# Un clic dans une console Windows classique la met en pause (« QuickEdit ») : on coupe ce mode
try {
    Add-Type -Namespace Nyx -Name Console -MemberDefinition @'
[DllImport("kernel32.dll")] public static extern IntPtr GetStdHandle(int handle);
[DllImport("kernel32.dll")] public static extern bool GetConsoleMode(IntPtr handle, out uint mode);
[DllImport("kernel32.dll")] public static extern bool SetConsoleMode(IntPtr handle, uint mode);
'@
    $Handle = [Nyx.Console]::GetStdHandle(-10)
    $Mode = [uint32]0
    if ([Nyx.Console]::GetConsoleMode($Handle, [ref]$Mode)) {
        # 0x40 = QuickEdit, 0x80 = options étendues (nécessaire pour le changer)
        [void][Nyx.Console]::SetConsoleMode($Handle, [uint32](($Mode -bor 0x80) -band (-bnot 0x40)))
    }
} catch { Write-Host "Ne cliquez pas dans cette fenêtre : cela mettrait l'enregistrement en pause." }

$End = (Get-Date).AddMinutes($MaxMinutes)
Write-Host "Enregistrement dans $OutFile (Ctrl+C pour arrêter)" -ForegroundColor Cyan
while ((Get-Date) -lt $End) {
    $Tree = @(Get-NyxTree)

    # « Plage de travail privée » = la colonne Mémoire du Gestionnaire des tâches
    $Private = @{}
    Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess, WorkingSetPrivate -ErrorAction SilentlyContinue |
        ForEach-Object { $Private[[int]$_.IDProcess] = [int64]$_.WorkingSetPrivate }

    # Mémoire vidéo par processus (dédiée = carte graphique, partagée = RAM)
    $Dedicated = @{}; $Shared = @{}
    Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue | ForEach-Object {
        if ($_.Name -match "^pid_(\d+)_") {
            $Id = [int]$Matches[1]
            $Dedicated[$Id] = [int64]$Dedicated[$Id] + [int64]$_.DedicatedUsage
            $Shared[$Id] = [int64]$Shared[$Id] + [int64]$_.SharedUsage
        }
    }

    $Rows = @(foreach ($P in $Tree) {
        $Id = [int]$P.ProcessId
        $Type = Get-Arg $P.CommandLine "type"
        if ($Type -eq "" ) { $Type = if ($P.Name -eq "msedgewebview2.exe") { "browser" } else { "nyx" } }
        [ordered]@{
            pid = $Id
            type = $Type
            service = Get-Arg $P.CommandLine "utility-sub-type"
            dataDir = Get-Arg $P.CommandLine "user-data-dir"
            privateWsMB = [math]::Round([int64]$Private[$Id] / 1MB, 1)
            workingSetMB = [math]::Round($P.WorkingSetSize / 1MB, 1)
            commitMB = [math]::Round($P.PrivatePageCount / 1MB, 1)
            gpuDedicatedMB = [math]::Round([int64]$Dedicated[$Id] / 1MB, 1)
            gpuSharedMB = [math]::Round([int64]$Shared[$Id] / 1MB, 1)
            cpuSeconds = [math]::Round(($P.KernelModeTime + $P.UserModeTime) / 1e7, 2)
        }
    })
    $Total = 0.0
    foreach ($R in $Rows) { $Total += $R.privateWsMB }
    $Line = [ordered]@{ time = (Get-Date).ToString("HH:mm:ss"); totalMB = [math]::Round($Total, 1); processes = $Rows } |
        ConvertTo-Json -Depth 4 -Compress
    [IO.File]::AppendAllText($OutFile, $Line + "`n")
    Write-Host ("{0}  {1} processus  {2:N0} Mo" -f (Get-Date).ToString("HH:mm:ss"), $Rows.Count, $Total)
    Start-Sleep -Seconds $IntervalSeconds
}

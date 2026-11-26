# Baut island-core (Release) und registriert es als Windows-Dienst.
# Muss als Administrator laufen. Mit -Uninstall wird der Dienst entfernt.
param([switch]$Uninstall)

$ErrorActionPreference = "Stop"
$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Error "Bitte PowerShell als Administrator starten."
}

$root = Split-Path $PSScriptRoot -Parent
$target = Join-Path $env:ProgramFiles "Island"
$exe = Join-Path $target "island-core.exe"

if ($Uninstall) {
    if (Test-Path $exe) { & $exe uninstall }
    exit 0
}

Set-Location $root
cargo build --release -p island-core -p island-cli
if ($LASTEXITCODE -ne 0) { exit 1 }

# Sensor-Hilfsprogramm als eine Datei ohne .NET-Abhängigkeit.
$sensorsOut = "$root\target\sensors"
dotnet publish "$root\sensors\IslandSensors" -c Release -o $sensorsOut
if ($LASTEXITCODE -ne 0) { exit 1 }

# Dienst-Binary liegt unter Program Files (nur Admins dürfen dort schreiben).
if (Test-Path $exe) { & $exe uninstall 2>$null }
New-Item -ItemType Directory -Force $target | Out-Null
Copy-Item "$root\target\release\island-core.exe", "$root\target\release\island.exe", "$sensorsOut\island-sensors.exe" $target -Force
& $exe install

if (-not (Get-Service PawnIO -ErrorAction SilentlyContinue) -and -not (sc.exe query PawnIO | Select-String RUNNING)) {
    Write-Warning "PawnIO-Treiber fehlt: keine CPU-Temperaturen und Lüfter. Installieren mit: winget install namazso.PawnIO"
}

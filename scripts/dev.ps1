# Startet island-core (Konsole) und die Insel im Dev-Modus.
#   .\scripts\dev.ps1          echte Hardware
#   .\scripts\dev.ps1 -Mock    Testdaten inkl. Demo-Alerts
param([switch]$Mock)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

cargo build -p island-core -p island-cli
if ($LASTEXITCODE -ne 0) { exit 1 }

$coreArgs = @("console")
if ($Mock) { $coreArgs += "--mock" }
$core = Start-Process -FilePath "$root\target\debug\island-core.exe" -ArgumentList $coreArgs -PassThru -WindowStyle Minimized
Write-Host "island-core läuft (PID $($core.Id))"

try {
    Set-Location "$root\ui"
    if (-not (Test-Path node_modules)) { npm install }
    npm run tauri dev
}
finally {
    Stop-Process -Id $core.Id -ErrorAction SilentlyContinue
}

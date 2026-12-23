# Installs and uninstalls GLOOM for real, with and without deleting the user's data.
# For throwaway build machines only: it removes GLOOM's settings from the account it runs in.
param([Parameter(Mandatory)][string]$Installer)

$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne "true") { throw "This deletes GLOOM's data, so it only runs on GitHub Actions." }

$dir = Join-Path $env:RUNNER_TEMP "GLOOM Install Test"
$app = Join-Path $dir "gloom.exe"
$uninstaller = Join-Path $dir "uninstall.exe"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GLOOM"
$data = @("$env:APPDATA\com.nandu.gloom", "$env:LOCALAPPDATA\com.nandu.gloom")
$neighbour = "$env:APPDATA\com.nandu.gloom-other\keep.txt"

function Wait-Until([scriptblock]$Condition, [string]$What, [int]$Seconds = 60) {
    $end = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Condition)) {
        if ((Get-Date) -gt $end) { throw "Timed out waiting for: $What" }
        Start-Sleep -Milliseconds 500
    }
    Write-Host "ok: $What"
}

function Install-Gloom {
    Start-Process $Installer -ArgumentList "--auto-install", "`"--install-dir=$dir`""
    Wait-Until { (Test-Path $app) -and (Test-Path $uninstaller) -and (Test-Path $key) } "GLOOM is installed and registered"
    Wait-Until { -not (Get-Process ([IO.Path]::GetFileNameWithoutExtension($Installer)) -ErrorAction SilentlyContinue) } "setup closed by itself"
}

function Uninstall-Gloom([string[]]$ExtraArgs) {
    $process = Start-Process $uninstaller -ArgumentList (@("--uninstall", "--auto-uninstall") + $ExtraArgs) -PassThru
    Wait-Until { -not (Test-Path $key) } "GLOOM is unregistered"
    # The uninstaller deletes itself once its last screen is closed.
    Start-Sleep -Seconds 3
    $process.CloseMainWindow() | Out-Null
    Wait-Until { -not (Test-Path $app) -and -not (Test-Path $uninstaller) } "program files are gone"
}

New-Item -ItemType Directory -Force (Split-Path $neighbour) | Out-Null
"keep" | Set-Content $neighbour

Install-Gloom
foreach ($folder in $data) {
    New-Item -ItemType Directory -Force $folder | Out-Null
    "test" | Set-Content "$folder\marker.txt"
}
Uninstall-Gloom
foreach ($folder in $data) {
    if (-not (Test-Path "$folder\marker.txt")) { throw "A normal uninstall deleted user data in $folder" }
}
Write-Host "ok: a normal uninstall keeps user data"

Install-Gloom
Uninstall-Gloom "`"--remove-data-from=$env:APPDATA`""
foreach ($folder in $data) {
    if (Test-Path $folder) { throw "User data was left in $folder" }
}
if (-not (Test-Path $neighbour)) { throw "Uninstalling deleted another app's data" }
Write-Host "ok: uninstalling with the delete option removes only GLOOM's data"

# Project GLOOM - Build app payload and Windows installer

$ErrorActionPreference = "Stop"

Write-Host "=========================================" -ForegroundColor Cyan
Write-Host " PROJECT GLOOM - Production Build" -ForegroundColor Cyan
Write-Host "=========================================" -ForegroundColor Cyan

# 1. Verify Prerequisites
Write-Host "`n[1/3] Verifying toolchain..." -ForegroundColor Yellow
$nodeVersion = node --version
$npmVersion = npm --version
$rustcVersion = rustc --version
Write-Host "Node.js: $nodeVersion | npm: $npmVersion" -ForegroundColor Gray
Write-Host "Rust: $rustcVersion" -ForegroundColor Gray

# 2. Build the main app, bundle it into the installer payload, then build setup.
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$payloadScript = Join-Path $root "installer-app/scripts/build-payload.ps1"
$installerDir = Join-Path $root "installer-app"

Write-Host "`n[2/2] Building GLOOM and its Windows installer..." -ForegroundColor Yellow
& $payloadScript
if ($LASTEXITCODE -ne 0) { throw "Main app payload build failed." }

Push-Location $installerDir
try {
    npm run tauri build -- --no-bundle
    if ($LASTEXITCODE -ne 0) { throw "Windows installer build failed." }
} finally {
    Pop-Location
}

Write-Host "`nBuild complete! Installer: $installerDir\src-tauri\target\release\gloom-installer.exe" -ForegroundColor Green

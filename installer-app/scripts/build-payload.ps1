# Builds the main app in release mode (no bundling) and zips the exe into
# installer-app/src-tauri/payload.zip, which the installer embeds at compile time
# via `include_bytes!` (see src-tauri/src/payload.rs). Run this before building
# installer-app itself, and re-run it any time the main app changes.

$ErrorActionPreference = "Stop"

$root = Resolve-Path "$PSScriptRoot/../.."
$desktopDir = Join-Path $root "Desktop"
$mainSrcTauri = Join-Path $desktopDir "src-tauri"
$installerSrcTauri = Join-Path $root "installer-app/src-tauri"

Write-Host "Building GLOOM main app (release, no bundle)..."
Push-Location $desktopDir
try {
    npm run tauri build -- --no-bundle
    if ($LASTEXITCODE -ne 0) { throw "Main app build failed with exit code $LASTEXITCODE." }
} finally {
    Pop-Location
}

$exePath = Join-Path $mainSrcTauri "target/release/gloom.exe"
if (-not (Test-Path $exePath)) {
    throw "Expected build output not found at $exePath"
}

$stream = [System.IO.File]::OpenRead($exePath)
try {
    $reader = [System.IO.BinaryReader]::new($stream)
    if ($reader.ReadUInt16() -ne 0x5A4D) { throw "Main app output is not a Windows executable." }
    $stream.Position = 0x3C
    $peOffset = $reader.ReadUInt32()
    if ($peOffset -lt 64 -or $peOffset + 6 -gt $stream.Length) { throw "Main app output has an invalid PE header." }
    $stream.Position = $peOffset
    if ($reader.ReadUInt32() -ne 0x00004550 -or $reader.ReadUInt16() -ne 0x8664) {
        throw "Main app output is not a 64-bit Windows executable."
    }
} finally {
    $stream.Dispose()
}

$payloadZip = Join-Path $installerSrcTauri "payload.zip"
if (Test-Path $payloadZip) { Remove-Item $payloadZip -Force }

Write-Host "Zipping payload to $payloadZip..."
Compress-Archive -Path $exePath -DestinationPath $payloadZip -Force

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($payloadZip)
try {
    if ($archive.Entries.Count -ne 1 -or $archive.Entries[0].FullName -ne "gloom.exe") {
        throw "Installer payload must contain only a root-level gloom.exe."
    }
} finally {
    $archive.Dispose()
}

$sizeMb = [Math]::Round((Get-Item $payloadZip).Length / 1MB, 1)
Write-Host "Payload written to $payloadZip ($sizeMb MB)"
Write-Host ""
Write-Host "Now build the installer itself:"
Write-Host "  cd installer-app; npm install; npm run tauri build -- --no-bundle"

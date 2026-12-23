# GLOOM Windows Dedicated Clean Uninstaller
# Automated one-line uninstaller for GLOOM Dynamic Island & Fluid Dock on Windows 11/10.

$ErrorActionPreference = 'SilentlyContinue'

Clear-Host -ErrorAction SilentlyContinue

Write-Host @"
 ╭──────────────────────────────────────────────────────────────╮
 │   GLOOM Dynamic Island & Fluid Dock — Clean Uninstaller      │
 ╰──────────────────────────────────────────────────────────────╯
"@ -ForegroundColor Cyan

# The uninstaller closes GLOOM itself, which also gives the Windows taskbar back.
Write-Host " [1/2] Running the GLOOM uninstaller..." -ForegroundColor Blue
$uninstallers = @(
    (Join-Path $env:LOCALAPPDATA "Programs\GLOOM\uninstall.exe"),
    (Join-Path $env:ProgramFiles "GLOOM\uninstall.exe"),
    (Join-Path $env:LOCALAPPDATA "Programs\GLOOM\unins000.exe"),
    (Join-Path $env:ProgramFiles "GLOOM\unins000.exe"),
    (Join-Path ${env:ProgramFiles(x86)} "GLOOM\unins000.exe")
)
$unins = $uninstallers | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($unins) {
    $uninstallArgs = if ($unins.EndsWith("uninstall.exe")) { "--uninstall --auto-uninstall" } else { "/VERYSILENT /NORESTART /SUPPRESSMSGBOXES" }
    Start-Process -FilePath $unins -ArgumentList $uninstallArgs -Wait
    Write-Host "       ✔ Native uninstaller completed." -ForegroundColor Green
}

# Clean any residual shortcuts, configs, and temporary files
Write-Host " [2/2] Removing leftover files, settings and shortcuts..." -ForegroundColor Blue
Remove-Item -Path (Join-Path $env:LOCALAPPDATA "GLOOM") -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -Path (Join-Path $env:LOCALAPPDATA "Programs\GLOOM") -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -Path (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\GLOOM") -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -Path (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Startup\GLOOM.lnk") -Force -ErrorAction SilentlyContinue
Remove-Item -Path (Join-Path ([Environment]::GetFolderPath("Desktop")) "GLOOM.lnk") -Force -ErrorAction SilentlyContinue
foreach ($name in "com.nandu.gloom", "com.nandu.gloom.installer") {
    Remove-Item -Path (Join-Path $env:APPDATA $name), (Join-Path $env:LOCALAPPDATA $name) -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host "`n ✔ GLOOM and its settings have been removed.`n" -ForegroundColor Green

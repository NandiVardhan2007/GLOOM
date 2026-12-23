use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

pub fn stop_running_gloom(install_dir: &Path) {
    let target = install_dir
        .join("gloom.exe")
        .to_string_lossy()
        .replace('\'', "''");
    let command = format!(
        "$target='{target}'; \
         $ids = @(Get-CimInstance Win32_Process -Filter \"Name='gloom.exe'\" | \
           Where-Object {{ $_.ExecutablePath -and $_.ExecutablePath.Equals($target, [StringComparison]::OrdinalIgnoreCase) }} | \
           ForEach-Object {{ [uint32]$_.ProcessId }}); \
         foreach ($id in $ids) {{ try {{ (Get-Process -Id $id -ErrorAction Stop).CloseMainWindow() | Out-Null }} catch {{ }} }}; \
         for ($i = 0; $i -lt 24; $i++) {{ \
           $alive = @($ids | Where-Object {{ Get-Process -Id $_ -ErrorAction SilentlyContinue }}); \
           if ($alive.Count -eq 0) {{ break }}; \
           Start-Sleep -Milliseconds 250 \
         }}; \
         $ids | ForEach-Object {{ Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }}",
    );
    // Passing the script as a Unicode command also avoids command line code-page loss
    // for installs under directories with non-ASCII names.
    let encoded: Vec<u16> = command.encode_utf16().collect();
    use base64::Engine;
    let encoded_command = base64::engine::general_purpose::STANDARD.encode(
        encoded
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect::<Vec<_>>(),
    );
    let _ = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &encoded_command,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

fn run_once_key(all_users: bool) -> &'static str {
    if all_users {
        r"HKLM:\Software\Microsoft\Windows\CurrentVersion\RunOnce"
    } else {
        r"HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce"
    }
}

// Files GLOOM itself puts in the install folder (the payload is just gloom.exe)
const APP_FILES: &[&str] = &[
    "gloom.exe",
    "uninstall.exe",
    ".install-scope",
    ".gloom-install.lock",
];

fn remove_app_files_command(install_dir: &Path, all_users: bool) -> String {
    let dir = install_dir.to_string_lossy().replace('\'', "''");
    let paths: Vec<String> = APP_FILES
        .iter()
        .map(|f| install_dir.join(f).to_string_lossy().replace('\'', "''"))
        .collect();
    let files = paths
        .iter()
        .map(|p| format!("'{p}'"))
        .collect::<Vec<_>>()
        .join(", ");
    let del_args = paths
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         $files = @({files}); \
         $left = {{ @($files | Where-Object {{ Test-Path -LiteralPath $_ }}) }}; \
         for ($i = 0; $i -lt 40 -and (& $left).Count; $i++) {{ \
           & $left | ForEach-Object {{ Remove-Item -LiteralPath $_ -Force -ErrorAction SilentlyContinue -ErrorVariable +failed }}; \
           if ((& $left).Count) {{ Start-Sleep -Milliseconds 500 }} \
         }}; \
         if ((& $left).Count) {{ \
           Add-Content (Join-Path $env:TEMP 'gloom-uninstall.log') (\"Could not remove GLOOM files from {dir}: \" + ($failed | Out-String)); \
           New-ItemProperty -Path '{run_once}' -Name 'GloomCleanup' -Value 'cmd /c del /f /q {del_args}' -Force -ErrorAction SilentlyContinue | Out-Null \
         }}",
        pid = std::process::id(),
        run_once = run_once_key(all_users)
    )
}

/// Returns whether the user's data was removed.
pub fn uninstall(
    install_dir: &Path,
    all_users: bool,
    shortcuts: &[PathBuf],
    remove_data: bool,
) -> Result<bool, String> {
    stop_running_gloom(install_dir);

    let exe = crate::payload::app_exe_path(install_dir);
    let mut data_removed = false;
    if exe.is_file() {
        crate::commands::run_agent_hooks(&exe, "remove-hooks");
        data_removed = remove_data && crate::commands::run_agent_hooks(&exe, "remove-data");
    }

    for s in shortcuts {
        let _ = std::fs::remove_file(s);
    }

    let _ = crate::registry::remove_uninstall_entry(all_users);

    let ps_command = remove_app_files_command(install_dir, all_users);

    let spawn = |flags: u32| {
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &ps_command,
            ])
            .current_dir(std::env::temp_dir())
            .creation_flags(flags)
            .spawn()
    };
    spawn(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| spawn(CREATE_NO_WINDOW))
        .map_err(|e| e.to_string())?;

    Ok(data_removed)
}

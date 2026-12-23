use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegDeleteTreeW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_TOPMOST, MB_YESNO,
    SW_SHOWNORMAL,
};

use crate::uninstall_registry::{
    desktop_dir, legacy_start_menu_dir, start_menu_programs_dir, wide, UNINSTALL_SUBKEY,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TITLE: &str = "GLOOM";

pub fn requested() -> bool {
    let by_arg = std::env::args().skip(1).any(|a| a == "--uninstall");
    let by_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        .is_some_and(|n| n == "uninstall.exe");
    by_arg || by_name
}

fn message(
    text: &str,
    flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE,
) -> windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_RESULT {
    let text_w = wide(text);
    let title_w = wide(TITLE);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            flags | MB_TOPMOST,
        )
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

pub fn run_elevated(exe: &Path, args: &str) -> bool {
    let exe_w: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let verb_w = wide("runas");
    let args_w = wide(args);
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(exe_w.as_ptr()),
            PCWSTR(args_w.as_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
    (result.0 as isize) > 32
}

fn run_hidden(program: &str, args: &[&str]) -> Option<String> {
    std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
}

fn stop_running_gloom() {
    let not_self = format!("PID ne {}", std::process::id());
    for proc_name in ["gloom.exe"] {
        let filters = [
            "/FI",
            &format!("IMAGENAME eq {proc_name}"),
            "/FI",
            not_self.as_str(),
        ];

        let still_running = || {
            run_hidden("tasklist", &filters)
                .is_some_and(|out| out.to_lowercase().contains(proc_name))
        };

        let _ = run_hidden("taskkill", &filters);
        for _ in 0..8 {
            if !still_running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }

        let mut forced = vec!["/F"];
        forced.extend_from_slice(&filters);
        let _ = run_hidden("taskkill", &forced);
    }
}

pub fn restore_taskbar_if_left_hidden() {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return;
    };
    for id in ["com.nandu.gloom"] {
        let flag: PathBuf = Path::new(&appdata).join(id).join("taskbar_hidden.flag");
        if flag.exists() {
            crate::utils::set_taskbar_visibility(true, true);
            let _ = std::fs::remove_file(&flag);
        }
    }
}

fn remove_shortcuts(all_users: bool) {
    let mut lnks = Vec::new();
    for name in ["GLOOM.lnk", "Gloom.lnk"] {
        if let Some(d) = start_menu_programs_dir(all_users) {
            lnks.push(d.join(name));
        }
        if let Some(d) = legacy_start_menu_dir(all_users) {
            lnks.push(d.join(name));
        }
        if let Some(d) = desktop_dir(all_users) {
            lnks.push(d.join(name));
        }
    }
    for lnk in lnks {
        let _ = std::fs::remove_file(lnk);
    }
}

fn remove_registry(all_users: bool) {
    unsafe {
        let root = if all_users {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        };
        let subkey_w = wide(UNINSTALL_SUBKEY);
        let _ = RegDeleteTreeW(root, PCWSTR(subkey_w.as_ptr()));
        let install_key = wide(r"Software\nandu\gloom");
        let _ = RegDeleteTreeW(root, PCWSTR(install_key.as_ptr()));
    }
}

pub fn remove_autostart() {
    crate::startup::delete_task();
    unsafe {
        let run_key = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let approved_key =
            wide(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
        let value = wide("gloom");
        for key in [run_key, approved_key] {
            let _ = RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
            );
        }
    }
}

fn remove_folder(dir: &Path) -> bool {
    // WebView2 can hold its files for a moment after GLOOM closes.
    for _ in 0..20 {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(250)),
        }
    }
    false
}

/// Deletes this Windows account's GLOOM settings, history and saved calendar logins.
/// GLOOM must already be closed. False when something was left behind.
pub fn remove_user_data() -> bool {
    let folder = |var: &str| {
        std::env::var_os(var)
            .filter(|v| !v.is_empty())
            .map(|v| PathBuf::from(v).join("com.nandu.gloom"))
    };
    let (Some(roaming), Some(local)) = (folder("APPDATA"), folder("LOCALAPPDATA")) else {
        return false;
    };
    let read = |name: &str| std::fs::read(roaming.join(name)).ok();

    // The logins are listed in the files, so they go first.
    let mut clean = true;
    let settings = read("settings.json")
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .unwrap_or_default();
    if let Some(user) = settings["gloom-caldav-username"]
        .as_str()
        .filter(|u| !u.is_empty())
    {
        clean &= crate::caldav::forget_password(user);
    }
    let links = read(crate::ics::LINKS_FILE)
        .and_then(|b| serde_json::from_slice::<Vec<crate::ics::LinkMeta>>(&b).ok())
        .unwrap_or_default();
    for link in links {
        clean &= crate::ics::forget_link(&link.id);
    }

    clean &= remove_folder(&roaming);
    clean &= remove_folder(&local);
    clean
}

// Files GLOOM itself puts in the install folder. Keep user-created files intact.
const APP_FILES: &[&str] = &["gloom.exe", "uninstall.exe", ".install-scope"];

fn remove_app_files_command(install_dir: &Path, run_once: &str) -> String {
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
    format!(
        "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         $files = @({files}); \
         $left = {{ @($files | Where-Object {{ Test-Path -LiteralPath $_ }}) }}; \
         for ($i = 0; $i -lt 40 -and (& $left).Count; $i++) {{ \
           & $left | ForEach-Object {{ Remove-Item -LiteralPath $_ -Force -ErrorAction SilentlyContinue -ErrorVariable +failed }}; \
           if ((& $left).Count) {{ Start-Sleep -Milliseconds 500 }} \
         }}; \
         if ((& $left).Count) {{ \
           Add-Content (Join-Path $env:TEMP 'gloom-uninstall.log') (\"Could not remove Gloom files from {dir}: \" + ($failed | Out-String)); \
           New-ItemProperty -Path '{run_once}' -Name 'GloomCleanup' -Value 'cmd /c del /f /q {del_args}' -Force -ErrorAction SilentlyContinue | Out-Null \
         }}",
        pid = std::process::id(),
        del_args = paths.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join(" "),
    )
}

pub fn run() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(install_dir) = exe.parent().map(Path::to_path_buf) else {
        return;
    };

    let all_users = crate::uninstall_registry::install_scope(&install_dir).unwrap_or(false);

    if all_users && !is_elevated() {
        if !run_elevated(&exe, "--uninstall") {
            message("GLOOM was installed for all users, so uninstalling it needs administrator permission.", MB_OK | MB_ICONINFORMATION);
        }
        return;
    }

    if message(
        "Uninstall GLOOM?\n\nThis removes the app and its shortcuts. Your settings are kept in case you reinstall.",
        MB_YESNO | MB_ICONQUESTION,
    ) != IDYES
    {
        return;
    }

    stop_running_gloom();
    restore_taskbar_if_left_hidden();
    remove_shortcuts(all_users);
    remove_registry(all_users);
    remove_autostart();

    let run_once = if all_users {
        r"HKLM:\Software\Microsoft\Windows\CurrentVersion\RunOnce"
    } else {
        r"HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce"
    };
    let ps_command = remove_app_files_command(&install_dir, run_once);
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
    let spawned = spawn(CREATE_NO_WINDOW | 0x0100_0000).or_else(|_| spawn(CREATE_NO_WINDOW));

    if spawned.is_err() {
        let text = format!(
            "GLOOM was unregistered, but its files couldn't be removed automatically. You can delete {} yourself from:\n\n{}",
            APP_FILES.join(", "),
            install_dir.display()
        );
        message(&text, MB_OK | MB_ICONINFORMATION);
        return;
    }
    message("GLOOM has been uninstalled.", MB_OK | MB_ICONINFORMATION);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_only_targets_files_created_by_gloom() {
        let cmd = remove_app_files_command(Path::new(r"D:\Apps"), r"HKCU:\RunOnce");
        assert!(cmd.contains(r"'D:\Apps\gloom.exe'"));
        assert!(cmd.contains(r"'D:\Apps\uninstall.exe'"));
        assert!(!cmd.contains("-Recurse"));
        assert!(!cmd.contains("rd /s"));
        assert!(!cmd.contains("GloomCleanup' -Value 'cmd /c rd"));
    }
}

use tauri::Emitter;

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitialState {
    pub uninstall_mode: bool,
    pub default_install_dir_user: String,
    pub default_install_dir_all_users: String,
    pub prefill_install_dir: Option<String>,
    pub prefill_all_users: bool,
    pub prefill_desktop_shortcut: bool,
    pub auto_install: bool,
    pub auto_uninstall: bool,
    pub remove_data: bool,
    pub app_version: String,
    pub payload_present: bool,
}

#[tauri::command]
pub fn get_initial_state() -> InitialState {
    let launch = crate::state::parse_launch_args();
    InitialState {
        uninstall_mode: launch.uninstall,
        default_install_dir_user: crate::known_folders::default_install_dir(false)
            .to_string_lossy()
            .to_string(),
        default_install_dir_all_users: crate::known_folders::default_install_dir(true)
            .to_string_lossy()
            .to_string(),
        prefill_install_dir: launch.prefill_install_dir,
        prefill_all_users: launch.prefill_all_users,
        prefill_desktop_shortcut: launch.prefill_desktop_shortcut,
        auto_install: launch.auto_install,
        auto_uninstall: launch.auto_uninstall,
        remove_data: launch.remove_data_from.is_some(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        payload_present: crate::payload::payload_present(),
    }
}

#[tauri::command]
pub async fn pick_install_dir(app: tauri::AppHandle, current: String) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .set_directory(&current)
        .pick_folder(move |folder| {
            let _ = tx.send(folder);
        });
    rx.recv().ok().flatten().map(|p| p.to_string())
}

#[tauri::command]
pub fn needs_elevation(all_users: bool) -> bool {
    all_users && !crate::elevate::is_elevated()
}

#[tauri::command]
pub fn relaunch_elevated(
    app: tauri::AppHandle,
    install_dir: String,
    all_users: bool,
    desktop_shortcut: bool,
) -> Result<(), String> {
    let mut args = vec![
        crate::elevate::quote_arg(&format!("--install-dir={install_dir}")),
        "--auto-install".to_string(),
    ];
    if all_users {
        args.push("--all-users".to_string());
    }
    if !desktop_shortcut {
        args.push("--no-desktop-shortcut".to_string());
    }
    crate::elevate::relaunch_elevated(&args).map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent {
    stage: String,
    percent: f32,
    message: String,
}

fn dir_size_kb(dir: &std::path::Path) -> u32 {
    let mut total: u64 = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    (total / 1024) as u32
}

fn remove_legacy_shortcuts(all_users: bool) {
    let programs = crate::known_folders::start_menu_programs_dir(all_users);
    let desktop = crate::known_folders::desktop_dir(all_users);
    if let Some(start_menu) = crate::known_folders::legacy_start_menu_dir(all_users) {
        for name in [
            "GLOOM Dynamic Island.lnk",
            "Uninstall GLOOM Dynamic Island.lnk",
        ] {
            let _ = std::fs::remove_file(start_menu.join(name));
        }
    }

    if let Some(programs) = programs {
        let legacy_group = programs.join("GLOOM Dynamic Island");
        for folder in [&programs, &legacy_group] {
            for name in [
                "GLOOM Dynamic Island.lnk",
                "Uninstall GLOOM Dynamic Island.lnk",
            ] {
                let _ = std::fs::remove_file(folder.join(name));
            }
        }
        if std::fs::read_dir(&legacy_group).is_ok_and(|mut entries| entries.next().is_none()) {
            let _ = std::fs::remove_dir(legacy_group);
        }
    }

    if let Some(desktop) = desktop {
        for name in [
            "GLOOM Dynamic Island.lnk",
            "Uninstall GLOOM Dynamic Island.lnk",
        ] {
            let _ = std::fs::remove_file(desktop.join(name));
        }
    }

    for env in ["APPDATA", "PROGRAMDATA"] {
        if let Some(root) = std::env::var_os(env).map(std::path::PathBuf::from) {
            let startup = root.join("Microsoft/Windows/Start Menu/Programs/Startup");
            for name in [
                "GLOOM Dynamic Island.lnk",
                "Uninstall GLOOM Dynamic Island.lnk",
            ] {
                let _ = std::fs::remove_file(startup.join(name));
            }
        }
    }
}

fn schedule_updater_installer_cleanup() {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if !crate::state::parse_launch_args().cleanup_self {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Ok(temp_dir) = std::env::temp_dir().canonicalize() else {
        return;
    };
    let Ok(parent) = exe
        .parent()
        .unwrap_or(std::path::Path::new(""))
        .canonicalize()
    else {
        return;
    };
    let name = exe.file_name().and_then(|name| name.to_str()).unwrap_or("");
    if parent != temp_dir || !name.starts_with("GLOOM-Setup-Update-") || !name.ends_with(".exe") {
        return;
    }
    let path = exe.to_string_lossy().replace('\'', "''");
    let command = format!(
        "Wait-Process -Id {} -ErrorAction SilentlyContinue; Remove-Item -LiteralPath '{}' -Force -ErrorAction SilentlyContinue",
        std::process::id(),
        path
    );
    let _ = std::process::Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &command])
        .current_dir(temp_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[tauri::command]
pub async fn start_install(
    app: tauri::AppHandle,
    install_dir: String,
    all_users: bool,
    desktop_shortcut: bool,
) -> Result<String, String> {
    if all_users && !crate::elevate::is_elevated() {
        return Err("elevation_required".to_string());
    }
    if !crate::payload::payload_present() {
        return Err("This installer was built without a bundled app payload.".to_string());
    }

    let install_path = std::path::PathBuf::from(install_dir.trim());
    if !install_path.is_absolute() {
        return Err(
            "Choose a full folder path to install to, such as C:\\Apps\\GLOOM.".to_string(),
        );
    }
    let _install_lock = crate::payload::acquire_install_lock(&install_path)?;

    let app_extract = app.clone();
    let install_path_extract = install_path.clone();
    let wait_pid = crate::state::parse_launch_args().wait_pid;
    let desktop_lnk = crate::known_folders::desktop_dir(all_users).map(|dir| dir.join("GLOOM.lnk"));
    // An update keeps the user's choice: a desktop shortcut they deleted stays deleted.
    let desktop_shortcut = desktop_shortcut
        && (wait_pid.is_none() || desktop_lnk.as_ref().is_some_and(|lnk| lnk.exists()));
    tauri::async_runtime::spawn_blocking(move || {
        crate::payload::install(&install_path_extract, wait_pid, |p, _msg| {
            let _ = app_extract.emit(
                "install-progress",
                ProgressEvent {
                    stage: "extracting".into(),
                    percent: p * 0.7,
                    message: "Extracting and verifying GLOOM...".into(),
                },
            );
        })
    })
    .await
    .map_err(|e| e.to_string())??;

    let _ = app.emit(
        "install-progress",
        ProgressEvent {
            stage: "shortcuts".into(),
            percent: 0.75,
            message: "Creating shortcuts...".into(),
        },
    );

    let exe_path = crate::payload::app_exe_path(&install_path);
    let uninstall_exe = install_path.join("uninstall.exe");

    if let Some(dir) = crate::known_folders::start_menu_programs_dir(all_users) {
        let lnk = dir.join("GLOOM.lnk");
        let _ = crate::shortcuts::create_shortcut(&lnk, &exe_path, "", &exe_path, "GLOOM");
    }
    if desktop_shortcut {
        if let Some(lnk) = desktop_lnk {
            let _ = crate::shortcuts::create_shortcut(&lnk, &exe_path, "", &exe_path, "GLOOM");
        }
    }

    let _ = app.emit(
        "install-progress",
        ProgressEvent {
            stage: "registry".into(),
            percent: 0.88,
            message: "Registering with Windows...".into(),
        },
    );

    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::copy(&self_exe, &uninstall_exe).map_err(|e| {
        format!("GLOOM was installed, but the uninstaller could not be copied: {e}")
    })?;

    std::fs::write(
        install_path.join(".install-scope"),
        if all_users { "all-users" } else { "user" },
    )
    .map_err(|e| {
        format!("GLOOM was installed, but its install scope could not be recorded: {e}")
    })?;

    let size_kb = dir_size_kb(&install_path);
    let uninstall_string = format!("\"{}\" --uninstall", uninstall_exe.to_string_lossy());
    let install_location = install_path.to_string_lossy().to_string();
    let icon_str = format!("{},0", exe_path.to_string_lossy());
    let info = crate::registry::UninstallInfo {
        display_name: "GLOOM",
        display_icon: &icon_str,
        display_version: env!("CARGO_PKG_VERSION"),
        publisher: "Nandu",
        install_location: &install_location,
        uninstall_string: &uninstall_string,
        estimated_size_kb: size_kb,
    };
    crate::registry::write_uninstall_entry(all_users, &info)
        .map_err(|e| format!("Files were installed, but registering with Windows failed: {e}. Try running the installer as Administrator."))?;
    crate::registry::remove_legacy_entries(all_users);
    remove_legacy_shortcuts(all_users);

    run_agent_hooks(&exe_path, "install-hooks");
    schedule_updater_installer_cleanup();

    let _ = app.emit(
        "install-progress",
        ProgressEvent {
            stage: "done".into(),
            percent: 1.0,
            message: "Done".into(),
        },
    );

    Ok(exe_path.to_string_lossy().to_string())
}

pub fn run_agent_hooks(exe: &std::path::Path, action: &str) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new(exe)
        .args(["agent", action])
        .creation_flags(0x0800_0000)
        .status()
        .is_ok_and(|status| status.success())
}

#[tauri::command]
pub fn launch_app(exe_path: String) -> Result<(), String> {
    if !std::path::Path::new(&exe_path).is_file() {
        return Err("GLOOM is not installed in this folder.".to_string());
    }
    if crate::elevate::is_elevated() {
        std::process::Command::new("explorer.exe")
            .arg(&exe_path)
            .spawn()
            .map_err(|e| e.to_string())?;
    } else {
        std::process::Command::new(&exe_path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn open_install_folder(path: String) -> Result<(), String> {
    std::process::Command::new("explorer")
        .arg(&path)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    unsafe {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let open_w: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let url_w: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();

        let result = ShellExecuteW(
            None,
            PCWSTR(open_w.as_ptr()),
            PCWSTR(url_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );

        if (result.0 as isize) <= 32 {
            return Err(format!(
                "Could not open browser (error {})",
                result.0 as isize
            ));
        }
    }
    Ok(())
}

fn install_is_all_users(install_dir: &std::path::Path) -> bool {
    if let Ok(scope) = std::fs::read_to_string(install_dir.join(".install-scope")) {
        return scope.trim() == "all-users";
    }
    crate::known_folders::program_files_dir().is_some_and(|pf| {
        install_dir
            .to_string_lossy()
            .to_lowercase()
            .starts_with(&pf.to_string_lossy().to_lowercase())
    })
}

/// Another administrator may have approved the prompt; their data isn't what was asked for.
fn is_own_data(requested_from: Option<&str>, own: &str) -> bool {
    requested_from.is_none_or(|from| from.eq_ignore_ascii_case(own))
}

/// Returns whether everything the user asked to remove is gone.
#[tauri::command]
pub async fn start_uninstall(app: tauri::AppHandle, remove_data: bool) -> Result<bool, String> {
    let own_data = std::env::var("APPDATA").unwrap_or_default();
    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let install_dir = self_exe.parent().ok_or("no parent dir")?.to_path_buf();

    let all_users_install = install_is_all_users(&install_dir);
    if all_users_install && !crate::elevate::is_elevated() {
        let mut args = vec!["--uninstall".to_string(), "--auto-uninstall".to_string()];
        if remove_data {
            args.push(crate::elevate::quote_arg(&format!(
                "--remove-data-from={own_data}"
            )));
        }
        crate::elevate::relaunch_elevated(&args).map_err(|_| {
            "Uninstalling an all-users install needs administrator permission.".to_string()
        })?;
        app.exit(0);
        return Ok(true);
    }

    let requested_from = crate::state::parse_launch_args().remove_data_from;
    let remove_own_data = remove_data && is_own_data(requested_from.as_deref(), &own_data);

    let _install_lock = crate::payload::acquire_install_lock(&install_dir)?;

    let _ = app.emit(
        "uninstall-progress",
        ProgressEvent {
            stage: "removing".into(),
            percent: 0.3,
            message: "Removing shortcuts...".into(),
        },
    );

    let mut shortcuts = Vec::new();
    for all_users in [false, true] {
        if let Some(dir) = crate::known_folders::start_menu_programs_dir(all_users) {
            shortcuts.push(dir.join("GLOOM.lnk"));
            shortcuts.push(dir.join("GLOOM Dynamic Island/GLOOM Dynamic Island.lnk"));
            shortcuts.push(dir.join("GLOOM Dynamic Island/Uninstall GLOOM Dynamic Island.lnk"));
            shortcuts.push(dir.join("GLOOM Dynamic Island.lnk"));
        }
        if let Some(dir) = crate::known_folders::legacy_start_menu_dir(all_users) {
            shortcuts.push(dir.join("GLOOM.lnk"));
            shortcuts.push(dir.join("GLOOM Dynamic Island.lnk"));
        }
        if let Some(dir) = crate::known_folders::desktop_dir(all_users) {
            shortcuts.push(dir.join("GLOOM.lnk"));
            shortcuts.push(dir.join("GLOOM Dynamic Island.lnk"));
        }
    }
    if let Some(dir) = crate::known_folders::start_menu_programs_dir(all_users_install) {
        let legacy_group = dir.join("GLOOM Dynamic Island");
        if std::fs::read_dir(&legacy_group).is_ok_and(|mut entries| entries.next().is_none()) {
            let _ = std::fs::remove_dir(legacy_group);
        }
    }

    let _ = app.emit(
        "uninstall-progress",
        ProgressEvent {
            stage: "removing".into(),
            percent: 0.6,
            message: "Removing registry entries...".into(),
        },
    );

    let data_removed =
        crate::uninstall::uninstall(&install_dir, all_users_install, &shortcuts, remove_own_data)?;

    let _ = app.emit(
        "uninstall-progress",
        ProgressEvent {
            stage: "done".into(),
            percent: 1.0,
            message: "Done".into(),
        },
    );

    Ok(!remove_data || data_removed)
}

#[cfg(test)]
mod tests {
    use super::is_own_data;

    #[test]
    fn another_accounts_data_is_never_deleted() {
        let own = r"C:\Users\Admin\AppData\Roaming";
        assert!(is_own_data(None, own));
        assert!(is_own_data(Some(r"c:\users\admin\appdata\roaming"), own));
        assert!(!is_own_data(Some(r"C:\Users\Sam\AppData\Roaming"), own));
    }
}

#[tauri::command]
pub fn window_minimize(window: tauri::WebviewWindow) {
    let _ = window.minimize();
}

#[tauri::command]
pub fn window_close(window: tauri::WebviewWindow) {
    let _ = window.close();
}

#[tauri::command]
pub fn ui_ready(window: tauri::WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

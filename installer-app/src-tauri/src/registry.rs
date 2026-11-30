use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const UNINSTALL_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\GLOOM";
const LEGACY_INNO_UNINSTALL_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{A786F351-4E89-4B52-9E11-23F1C45DE9A8}_is1";
const LEGACY_INSTALL_SUBKEY: &str = r"Software\nandu\gloom";

pub struct UninstallInfo<'a> {
    pub display_name: &'a str,
    pub display_icon: &'a str,
    pub display_version: &'a str,
    pub publisher: &'a str,
    pub install_location: &'a str,
    pub uninstall_string: &'a str,
    pub estimated_size_kb: u32,
}

pub fn write_uninstall_entry(all_users: bool, info: &UninstallInfo) -> windows::core::Result<()> {
    unsafe {
        let root = if all_users {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        };
        let subkey_w = wide(UNINSTALL_SUBKEY);
        let mut hkey = HKEY::default();

        RegCreateKeyExW(
            root,
            PCWSTR(subkey_w.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .ok()?;

        set_string(hkey, "DisplayName", info.display_name)?;
        set_string(hkey, "DisplayIcon", info.display_icon)?;
        set_string(hkey, "DisplayVersion", info.display_version)?;
        set_string(hkey, "Publisher", info.publisher)?;
        set_string(hkey, "InstallLocation", info.install_location)?;
        set_string(hkey, "UninstallString", info.uninstall_string)?;
        set_dword(hkey, "NoModify", 1)?;
        set_dword(hkey, "NoRepair", 1)?;
        set_dword(hkey, "EstimatedSize", info.estimated_size_kb)?;

        RegCloseKey(hkey).ok()?;
    }
    Ok(())
}

unsafe fn set_string(hkey: HKEY, name: &str, value: &str) -> windows::core::Result<()> {
    let name_w = wide(name);
    let value_w = wide(value);
    let bytes = std::slice::from_raw_parts(value_w.as_ptr() as *const u8, value_w.len() * 2);
    RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), Some(0), REG_SZ, Some(bytes)).ok()
}

unsafe fn set_dword(hkey: HKEY, name: &str, value: u32) -> windows::core::Result<()> {
    let name_w = wide(name);
    let bytes = value.to_le_bytes();
    RegSetValueExW(
        hkey,
        PCWSTR(name_w.as_ptr()),
        Some(0),
        REG_DWORD,
        Some(&bytes),
    )
    .ok()
}

pub fn remove_uninstall_entry(all_users: bool) -> windows::core::Result<()> {
    unsafe {
        let root = if all_users {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        };
        let subkey_w = wide(UNINSTALL_SUBKEY);
        let install_key = wide(LEGACY_INSTALL_SUBKEY);
        let legacy_uninstall_key = wide(LEGACY_INNO_UNINSTALL_SUBKEY);
        let _ = RegDeleteTreeW(root, PCWSTR(install_key.as_ptr()));
        let _ = RegDeleteTreeW(root, PCWSTR(legacy_uninstall_key.as_ptr()));
        RegDeleteTreeW(root, PCWSTR(subkey_w.as_ptr())).ok()
    }
}

/// Removes the exact legacy Inno Setup registration and old install metadata
/// after a verified replacement has been installed.
pub fn remove_legacy_entries(all_users: bool) {
    unsafe {
        let root = if all_users {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        };
        for path in [LEGACY_INNO_UNINSTALL_SUBKEY, LEGACY_INSTALL_SUBKEY] {
            let subkey = wide(path);
            let _ = RegDeleteTreeW(root, PCWSTR(subkey.as_ptr()));
        }
    }
}

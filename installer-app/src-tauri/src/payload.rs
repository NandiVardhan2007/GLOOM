use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use zip::ZipArchive;

static PAYLOAD: &[u8] = include_bytes!("../payload.zip");

const APP_EXE: &str = "gloom.exe";
const INSTALL_LOCK: &str = ".gloom-install.lock";
const MAX_PAYLOAD_BYTES: u64 = 512 * 1024 * 1024;

pub struct InstallLock {
    path: PathBuf,
    token: String,
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        if std::fs::read_to_string(&self.path).is_ok_and(|value| value == self.token) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Serializes install and uninstall transactions across installer processes.
/// A dead owner's lock is recovered; an active or unverifiable owner is left alone.
pub fn acquire_install_lock(dest: &Path) -> Result<InstallLock, String> {
    use std::io::ErrorKind;

    std::fs::create_dir_all(dest).map_err(|e| format!("could not access install folder: {e}"))?;
    let path = dest.join(INSTALL_LOCK);
    let token = format!("{}:{}", std::process::id(), unique_token());

    for _ in 0..3 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                use std::io::Write;
                if let Err(error) = file
                    .write_all(token.as_bytes())
                    .and_then(|_| file.sync_all())
                {
                    let _ = std::fs::remove_file(&path);
                    return Err(format!(
                        "could not reserve the GLOOM install folder: {error}"
                    ));
                }
                return Ok(InstallLock { path, token });
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                let owner = std::fs::read_to_string(&path)
                    .map_err(|e| format!("another installer is using this folder: {e}"))?;
                let pid = owner
                    .split(':')
                    .next()
                    .and_then(|value| value.parse::<u32>().ok())
                    .ok_or_else(|| {
                        "the install folder is reserved by another GLOOM installer".to_string()
                    })?;
                if process_is_running(pid)? {
                    return Err(
                        "another GLOOM install or update is already running for this folder".into(),
                    );
                }
                // The owner has exited. Only remove the exact stale lock contents
                // we inspected so a newly started installer cannot be unlinked.
                if std::fs::read_to_string(&path).is_ok_and(|current| current == owner) {
                    let _ = std::fs::remove_file(&path);
                }
            }
            Err(error) => {
                return Err(format!(
                    "could not reserve the GLOOM install folder: {error}"
                ))
            }
        }
    }

    Err("another GLOOM install or update is already running for this folder".into())
}

fn process_is_running(pid: u32) -> Result<bool, String> {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(process) => {
            let state = unsafe { WaitForSingleObject(process, 0) };
            let _ = unsafe { CloseHandle(process) };
            match state {
                WAIT_TIMEOUT => Ok(true),
                WAIT_OBJECT_0 => Ok(false),
                _ => Err("could not check the install lock owner".into()),
            }
        }
        // OpenProcess reports ERROR_INVALID_PARAMETER for a process ID that no
        // longer exists. Other failures may mean access was denied, so keep the
        // lock instead of risking overlapping installs.
        Err(error) if error.code().0 == 0x8007_0057u32 as i32 => Ok(false),
        Err(_) => Ok(true),
    }
}

pub fn payload_present() -> bool {
    !PAYLOAD.is_empty()
}

pub fn app_exe_path(install_dir: &Path) -> PathBuf {
    install_dir.join(APP_EXE)
}

pub fn install<F: FnMut(f32, &str)>(
    dest: &Path,
    wait_pid: Option<u32>,
    on_progress: F,
) -> Result<PathBuf, String> {
    if !payload_present() {
        return Err("This installer was built without a bundled app payload.".into());
    }

    install_payload(PAYLOAD, dest, wait_pid, on_progress)
}

fn install_payload<F: FnMut(f32, &str)>(
    payload: &[u8],
    dest: &Path,
    wait_pid: Option<u32>,
    mut on_progress: F,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("could not create install folder: {e}"))?;

    let token = unique_token();
    let staging_dir = std::env::temp_dir().join(format!("GLOOM-Install-{token}"));
    std::fs::create_dir(&staging_dir)
        .map_err(|e| format!("could not create staging folder: {e}"))?;

    let result = (|| {
        extract_archive(payload, &staging_dir, &mut on_progress)?;
        let staged_exe = app_exe_path(&staging_dir);
        validate_windows_executable(&staged_exe)?;
        if let Some(pid) = wait_pid {
            wait_for_process_exit(pid)?;
        }
        if app_exe_path(dest).exists() {
            crate::uninstall::stop_running_gloom(dest);
        }
        replace_installed_executable(&staged_exe, dest, &token)
    })();

    let _ = std::fs::remove_dir_all(&staging_dir);
    if result.is_ok() {
        cleanup_stale_staging_files(dest);
    }
    result
}

fn wait_for_process_exit(pid: u32) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("could not wait for the running GLOOM process: {e}"))?;
        if !output.status.success() {
            return Err("could not check whether the previous GLOOM process has exited".into());
        }

        let listing = String::from_utf8_lossy(&output.stdout);
        let still_running = listing.lines().any(|line| {
            let fields: Vec<_> = line
                .split(',')
                .map(|field| field.trim().trim_matches('"'))
                .collect();
            fields.get(1).and_then(|value| value.parse::<u32>().ok()) == Some(pid)
        });
        if !still_running {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(
                "the previous GLOOM process did not close; close it and run the installer again"
                    .into(),
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

fn cleanup_stale_staging_files(install_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(install_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if (name.starts_with(".gloom-new-") || name.starts_with(".gloom-previous-"))
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
            && path.is_file()
        {
            // A second installer may be staging a unique candidate concurrently.
            // Only prune abandoned files after they have been stale for a day.
            let stale = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age.as_secs() >= 24 * 60 * 60);
            if stale {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn extract_archive<F: FnMut(f32, &str)>(
    payload: &[u8],
    dest: &Path,
    on_progress: &mut F,
) -> Result<(), String> {
    let mut archive = ZipArchive::new(std::io::Cursor::new(payload))
        .map_err(|e| format!("invalid app payload: {e}"))?;
    if archive.len() != 1 {
        return Err("the app payload must contain exactly one application file".into());
    }

    let mut entry = archive
        .by_index(0)
        .map_err(|e| format!("could not read app payload: {e}"))?;
    if entry.is_dir()
        || !entry
            .enclosed_name()
            .is_some_and(|path| path == Path::new(APP_EXE))
    {
        return Err("the app payload must contain only gloom.exe at its root".into());
    }
    if entry.size() == 0 || entry.size() > MAX_PAYLOAD_BYTES {
        return Err("the app payload has an invalid application size".into());
    }

    let out_path = dest.join(APP_EXE);
    let mut out_file =
        std::fs::File::create(&out_path).map_err(|e| format!("could not stage GLOOM: {e}"))?;
    std::io::copy(&mut entry, &mut out_file)
        .map_err(|e| format!("could not extract GLOOM: {e}"))?;
    out_file
        .sync_all()
        .map_err(|e| format!("could not flush staged GLOOM: {e}"))?;
    on_progress(1.0, APP_EXE);
    Ok(())
}

fn validate_windows_executable(path: &Path) -> Result<u64, String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("could not open staged GLOOM: {e}"))?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if size < 70 || size > MAX_PAYLOAD_BYTES {
        return Err("the staged GLOOM executable has an invalid size".into());
    }

    let mut dos_header = [0u8; 64];
    file.read_exact(&mut dos_header)
        .map_err(|_| "the staged GLOOM executable is incomplete".to_string())?;
    if &dos_header[..2] != b"MZ" {
        return Err("the staged GLOOM file is not a Windows executable".into());
    }

    let pe_offset = u32::from_le_bytes(
        dos_header[0x3c..0x40]
            .try_into()
            .expect("fixed DOS header range"),
    ) as u64;
    if pe_offset < dos_header.len() as u64
        || pe_offset.checked_add(6).map_or(true, |end| end > size)
    {
        return Err("the staged GLOOM executable has an invalid PE header".into());
    }

    file.seek(SeekFrom::Start(pe_offset))
        .map_err(|e| e.to_string())?;
    let mut pe_header = [0u8; 6];
    file.read_exact(&mut pe_header)
        .map_err(|_| "the staged GLOOM executable is incomplete".to_string())?;
    if &pe_header[..4] != b"PE\0\0" || u16::from_le_bytes([pe_header[4], pe_header[5]]) != 0x8664 {
        return Err("the staged GLOOM executable is not a 64-bit Windows application".into());
    }

    Ok(size)
}

fn replace_installed_executable(
    staged_exe: &Path,
    install_dir: &Path,
    token: &str,
) -> Result<PathBuf, String> {
    let target = app_exe_path(install_dir);
    let incoming = install_dir.join(format!(".gloom-new-{token}.exe"));
    let backup = install_dir.join(format!(".gloom-previous-{token}.exe"));

    let mut source = std::fs::File::open(staged_exe).map_err(|e| e.to_string())?;
    let mut candidate = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&incoming)
        .map_err(|e| format!("could not stage the new GLOOM executable: {e}"))?;
    if let Err(e) = std::io::copy(&mut source, &mut candidate).and_then(|_| candidate.sync_all()) {
        let _ = std::fs::remove_file(&incoming);
        return Err(format!("could not write the new GLOOM executable: {e}"));
    }
    drop(candidate);

    let staged_size = std::fs::metadata(staged_exe)
        .map_err(|e| e.to_string())?
        .len();
    let incoming_size = match validate_windows_executable(&incoming) {
        Ok(size) => size,
        Err(error) => {
            let _ = std::fs::remove_file(&incoming);
            return Err(error);
        }
    };
    if incoming_size != staged_size {
        let _ = std::fs::remove_file(&incoming);
        return Err("the staged GLOOM executable did not verify after copying".into());
    }

    let had_previous = target.exists();
    if had_previous && target.is_dir() {
        let _ = std::fs::remove_file(&incoming);
        return Err("the GLOOM executable path is occupied by a folder".into());
    }
    if had_previous {
        if let Err(e) = std::fs::rename(&target, &backup) {
            let _ = std::fs::remove_file(&incoming);
            return Err(format!(
                "could not safely replace the installed GLOOM executable: {e}"
            ));
        }
    }

    if let Err(e) = std::fs::rename(&incoming, &target) {
        let restore = if had_previous {
            std::fs::rename(&backup, &target).err()
        } else {
            None
        };
        let _ = std::fs::remove_file(&incoming);
        return Err(match restore {
            Some(restore_error) => format!(
                "could not install GLOOM ({e}) or restore the previous version ({restore_error})"
            ),
            None => format!("could not install GLOOM: {e}"),
        });
    }

    if let Err(error) = validate_windows_executable(&target) {
        let _ = std::fs::remove_file(&target);
        let restore = if had_previous {
            std::fs::rename(&backup, &target).err()
        } else {
            None
        };
        return Err(match restore {
            Some(restore_error) => format!("the installed executable failed verification ({error}) and the previous version could not be restored ({restore_error})"),
            None => error,
        });
    }

    // The new version is in place. A backup that is still locked (antivirus, a
    // lingering process) is pruned by a later install, so it must not undo this one.
    let _ = std::fs::remove_file(&backup);

    Ok(target)
}

fn unique_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{}-{nanos}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn test_exe() -> Vec<u8> {
        let mut bytes = vec![0u8; 128];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&64u32.to_le_bytes());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        bytes
    }

    fn test_archive(name: &str, exe: &[u8]) -> Vec<u8> {
        let cursor = Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(exe).unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn test_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("gloom-installer-test-{label}-{}", unique_token()))
    }

    #[test]
    fn install_lock_rejects_an_active_owner_and_releases_on_drop() {
        let dir = test_dir("lock");
        let lock = acquire_install_lock(&dir).unwrap();
        assert!(acquire_install_lock(&dir).is_err());
        drop(lock);
        assert!(!dir.join(INSTALL_LOCK).exists());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn install_lock_recovers_a_dead_owner() {
        let dir = test_dir("stale-lock");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(INSTALL_LOCK), "4294967295:stale").unwrap();
        let lock = acquire_install_lock(&dir).unwrap();
        drop(lock);
        assert!(!dir.join(INSTALL_LOCK).exists());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn verifies_a_64_bit_windows_executable() {
        let dir = test_dir("pe");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(APP_EXE);
        std::fs::write(&exe, test_exe()).unwrap();
        assert_eq!(validate_windows_executable(&exe).unwrap(), 128);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn installs_a_verified_payload_and_removes_its_transaction_files() {
        let install_dir = test_dir("install");
        std::fs::create_dir_all(&install_dir).unwrap();
        std::fs::write(app_exe_path(&install_dir), b"previous version").unwrap();

        let exe = test_exe();
        let installed =
            install_payload(&test_archive(APP_EXE, &exe), &install_dir, None, |_, _| {}).unwrap();

        assert_eq!(installed, app_exe_path(&install_dir));
        assert_eq!(std::fs::read(&installed).unwrap(), exe);
        let leftovers = std::fs::read_dir(&install_dir)
            .unwrap()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .any(|name| name.starts_with(".gloom-new-") || name.starts_with(".gloom-previous-"));
        assert!(!leftovers);
        std::fs::remove_dir_all(install_dir).unwrap();
    }

    #[test]
    fn a_locked_previous_version_does_not_undo_the_install() {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ_AND_DELETE: u32 = 1 | 4;

        let install_dir = test_dir("locked");
        std::fs::create_dir_all(&install_dir).unwrap();
        let existing = app_exe_path(&install_dir);
        std::fs::write(&existing, b"previous version").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_AND_DELETE)
            .open(&existing)
            .unwrap();

        let exe = test_exe();
        install_payload(&test_archive(APP_EXE, &exe), &install_dir, None, |_, _| {}).unwrap();
        assert_eq!(std::fs::read(&existing).unwrap(), exe);
        drop(held);
        std::fs::remove_dir_all(install_dir).unwrap();
    }

    #[test]
    fn refuses_a_non_windows_payload_before_replacing_the_existing_app() {
        let install_dir = test_dir("rollback");
        std::fs::create_dir_all(&install_dir).unwrap();
        let existing = app_exe_path(&install_dir);
        std::fs::write(&existing, b"previous version").unwrap();

        let result = install_payload(
            &test_archive(APP_EXE, b"not a PE"),
            &install_dir,
            None,
            |_, _| {},
        );
        assert!(result.is_err());
        assert_eq!(std::fs::read(existing).unwrap(), b"previous version");
        std::fs::remove_dir_all(install_dir).unwrap();
    }

    #[test]
    fn rejects_unexpected_payload_files() {
        let install_dir = test_dir("filename");
        let result = install_payload(
            &test_archive("other.exe", &test_exe()),
            &install_dir,
            None,
            |_, _| {},
        );
        assert!(result.is_err());
        assert!(!app_exe_path(&install_dir).exists());
        std::fs::remove_dir_all(install_dir).unwrap();
    }
}

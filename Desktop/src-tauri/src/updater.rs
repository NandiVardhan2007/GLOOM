use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::Digest;
use tauri::{AppHandle, Emitter, Manager};

/// Minimum time between background update checks. Manual checks bypass this.
const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;
/// Network timeout for a single manifest or release request.
const CHECK_TIMEOUT_SECS: u64 = 15;
/// A release must be at least this old before auto-update installs it, so a
/// broken release cannot reach everyone within minutes of being published.
const MIN_AUTO_INSTALL_AGE_SECS: i64 = 24 * 60 * 60;
const STATE_FILE: &str = "update-state.json";
const GITHUB_LATEST_API: &str =
    "https://api.github.com/repos/NandiVardhan2007/GLOOM/releases/latest";
const GITHUB_ALL_RELEASES_API: &str =
    "https://api.github.com/repos/NandiVardhan2007/GLOOM/releases?per_page=10";
const LATEST_MANIFEST: &str =
    "https://github.com/NandiVardhan2007/GLOOM/releases/latest/download/latest.json";
const RELEASES_PAGE: &str = "https://github.com/NandiVardhan2007/GLOOM/releases/latest";
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
const MAX_RELEASE_METADATA_BYTES: usize = 2 * 1024 * 1024;

/// Serializes manifest requests so concurrent callers share a single network hit.
static CHECK_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);
static LAST_CHECK: Mutex<Option<UpdateCheckResult>> = Mutex::new(None);

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
pub struct UpdateCheckResult {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct PersistedUpdateState {
    last_check: i64,
    app_version: String,
    version: String,
    date: String,
    #[serde(default)]
    channel: String,
    #[serde(default)]
    download_url: Option<String>,
}

/// Parses a semver-like version string into a (major, minor, patch) tuple.
pub fn parse_version_tuple(v: &str) -> Option<(u64, u64, u64)> {
    let clean = v.trim().trim_start_matches(|c| c == 'v' || c == 'V');
    let mut parts = clean.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch_part = parts.next().unwrap_or("0");
    let patch_digits: String = patch_part
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let patch = if patch_digits.is_empty() {
        0
    } else {
        patch_digits.parse().ok()?
    };
    Some((major, minor, patch))
}

/// Returns true if candidate is strictly newer than current version.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let Some(curr) = parse_version_tuple(current) else {
        return false;
    };
    let Some(cand) = parse_version_tuple(candidate) else {
        return false;
    };
    cand > curr
}

fn normalized_release_version(version: &str) -> Option<String> {
    let value = version.trim().trim_start_matches(['v', 'V']);
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
    {
        return None;
    }
    let core = value.split(['-', '+']).next()?;
    let parts: Vec<_> = core.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    parse_version_tuple(value)?;
    Some(value.to_string())
}

fn versioned_setup_url(version: &str) -> Option<String> {
    let version = normalized_release_version(version)?;
    Some(format!(
        "https://github.com/NandiVardhan2007/GLOOM/releases/download/v{version}/GLOOM-Setup-{version}.exe"
    ))
}

fn is_expected_setup_url(url: &str, version: &str) -> bool {
    versioned_setup_url(version).as_deref() == Some(url)
}

fn github_http_client(user_agent: String, timeout: Duration) -> Result<reqwest::Client, String> {
    let client = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            let url = attempt.url();
            let trusted = url.scheme() == "https"
                && matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "api.github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                );
            if trusted {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))?;
    Ok(client)
}

/// Parses either a GitHub API release object/array or a latest.json manifest.
pub fn parse_release_json(
    val: &serde_json::Value,
    current_version: &str,
) -> Option<UpdateCheckResult> {
    if let Some(arr) = val.as_array() {
        for item in arr {
            if let Some(res) = parse_single_release_json(item, current_version) {
                if res.available {
                    return Some(res);
                }
            }
        }
        return Some(UpdateCheckResult::default());
    }
    parse_single_release_json(val, current_version)
}

fn parse_single_release_json(
    val: &serde_json::Value,
    current_version: &str,
) -> Option<UpdateCheckResult> {
    // 1. GitHub API format (release object)
    if let Some(tag) = val.get("tag_name").and_then(|v| v.as_str()) {
        let is_draft = val.get("draft").and_then(|v| v.as_bool()).unwrap_or(false);
        if is_draft {
            return None;
        }

        let newer = is_newer_version(current_version, tag);
        let date = val
            .get("published_at")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let body = val
            .get("body")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);

        let clean_version = normalized_release_version(tag)?;
        let expected_url = versioned_setup_url(&clean_version)?;
        let mut download_url = None;
        if let Some(assets) = val.get("assets").and_then(|v| v.as_array()) {
            let expected_name = format!("GLOOM-Setup-{clean_version}.exe");
            download_url = assets.iter().find_map(|asset| {
                let name = asset.get("name")?.as_str()?;
                let url = asset.get("browser_download_url")?.as_str()?;
                (name == expected_name && url == expected_url).then(|| url.to_string())
            });
        }

        return Some(UpdateCheckResult {
            available: newer && download_url.is_some(),
            version: Some(clean_version),
            date,
            body,
            download_url,
        });
    }

    // 2. latest.json format
    if let Some(version) = val.get("version").and_then(|v| v.as_str()) {
        let newer = is_newer_version(current_version, version);
        let date = val
            .get("pub_date")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let body = val
            .get("notes")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let clean_version = normalized_release_version(version)?;
        let download_url = val
            .get("platforms")
            .and_then(|p| p.get("windows-x86_64"))
            .and_then(|w| w.get("url"))
            .and_then(|u| u.as_str())
            .filter(|url| is_expected_setup_url(url, &clean_version))
            .map(ToString::to_string);

        return Some(UpdateCheckResult {
            available: newer && download_url.is_some(),
            version: Some(clean_version),
            date,
            body,
            download_url,
        });
    }

    None
}

fn prerelease_channel(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, "gloom-update-channel").as_deref() == Some("prerelease")
}

fn channel_name(app: &AppHandle) -> &'static str {
    if prerelease_channel(app) {
        "prerelease"
    } else {
        "stable"
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn state_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(STATE_FILE))
}

fn read_state(app: &AppHandle) -> PersistedUpdateState {
    state_path(app)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default()
}

fn write_state(app: &AppHandle, state: &PersistedUpdateState) {
    if let Some(path) = state_path(app) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(content) = serde_json::to_string(state) {
            let _ = std::fs::write(path, content);
        }
    }
}

fn result_from_state(state: &PersistedUpdateState) -> UpdateCheckResult {
    if state.version.is_empty() {
        return UpdateCheckResult::default();
    }
    UpdateCheckResult {
        available: true,
        version: Some(state.version.clone()),
        date: (!state.date.is_empty()).then(|| state.date.clone()),
        body: None,
        download_url: state.download_url.clone(),
    }
}

/// Returns a cached result only when the last check is recent and was made
/// against the version currently running (so updating invalidates the cache).
fn cached_result(app: &AppHandle) -> Option<UpdateCheckResult> {
    let state = read_state(app);
    if state.last_check == 0 || now_secs() - state.last_check >= CHECK_INTERVAL_SECS {
        return None;
    }
    if state.app_version != app.package_info().version.to_string()
        || state.channel != channel_name(app)
    {
        return None;
    }
    Some(result_from_state(&state))
}

pub fn release_is_old_enough(result: &UpdateCheckResult) -> bool {
    match result.date.as_deref().and_then(parse_rfc3339_utc) {
        Some(published) => now_secs() - published >= MIN_AUTO_INSTALL_AGE_SECS,
        None => false,
    }
}

/// Off means GLOOM only goes online for updates when the user presses the check button.
fn automatic_checks_enabled(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, "gloom-update-check").as_deref() != Some("false")
}

/// Checks for an update at most once per `CHECK_INTERVAL_SECS` unless `force`
/// is set. Queries GitHub Releases API directly with raw manifest fallback.
pub async fn check(app: &AppHandle, force: bool) -> Result<UpdateCheckResult, String> {
    if !force {
        if let Some(cached) = cached_result(app) {
            return Ok(cached);
        }
        if !automatic_checks_enabled(app) {
            return Ok(UpdateCheckResult::default());
        }
        #[cfg(debug_assertions)]
        {
            return Ok(UpdateCheckResult::default());
        }
    }

    let _guard = CHECK_LOCK.lock().await;

    // Another caller may have completed a check while we waited for the lock.
    if !force {
        if let Some(cached) = cached_result(app) {
            return Ok(cached);
        }
    }

    let current_version = app.package_info().version.to_string();
    let is_prerelease = prerelease_channel(app);

    let client = github_http_client(
        format!("GLOOM/{}", current_version),
        Duration::from_secs(CHECK_TIMEOUT_SECS),
    )?;

    let url = if is_prerelease {
        GITHUB_ALL_RELEASES_API
    } else {
        GITHUB_LATEST_API
    };

    let response = client.get(url).send().await;

    let body = match response {
        Ok(res) if res.status().is_success() => read_release_metadata(res).await,
        _ if !is_prerelease => {
            crate::diagnostics::log("update: github api rate limit or error, falling back to the latest release manifest");
            if let Ok(fallback_res) = client.get(LATEST_MANIFEST).send().await {
                if fallback_res.status().is_success() {
                    read_release_metadata(fallback_res).await
                } else {
                    None
                }
            } else {
                None
            }
        }
        _ => None,
    };

    let Some(raw_text) = body else {
        return Err("failed to fetch release information from GitHub".to_string());
    };

    let val: serde_json::Value =
        serde_json::from_str(&raw_text).map_err(|e| format!("failed to parse update JSON: {e}"))?;

    let result = parse_release_json(&val, &current_version).unwrap_or_default();

    write_state(
        app,
        &PersistedUpdateState {
            last_check: now_secs(),
            app_version: current_version,
            version: if result.available {
                result.version.clone().unwrap_or_default()
            } else {
                String::new()
            },
            date: if result.available {
                result.date.clone().unwrap_or_default()
            } else {
                String::new()
            },
            channel: channel_name(app).to_string(),
            download_url: result.download_url.clone(),
        },
    );

    if let Ok(mut cached) = LAST_CHECK.lock() {
        *cached = Some(result.clone());
    }

    Ok(result)
}

async fn read_release_metadata(response: reqwest::Response) -> Option<String> {
    if response
        .content_length()
        .is_some_and(|size| size > MAX_RELEASE_METADATA_BYTES as u64)
    {
        return None;
    }
    let bytes = response.bytes().await.ok()?;
    if bytes.len() > MAX_RELEASE_METADATA_BYTES {
        return None;
    }
    String::from_utf8(bytes.to_vec()).ok()
}

/// Downloads and installs the available update via custom setup wizard.
pub async fn install(app: &AppHandle) -> Result<(), String> {
    if !is_installed_copy() {
        crate::diagnostics::log("update: this copy is not installed (portable or development build), opening the release page instead of running the installer");
        let _ = tauri_plugin_opener::open_url(RELEASES_PAGE, None::<&str>);
        let _ = app.emit(
            "auto-update-status",
            serde_json::json!({ "status": "done" }),
        );
        return Ok(());
    }
    if UPDATE_BUSY.swap(true, Ordering::SeqCst) {
        return Err("an update is already in progress".to_string());
    }
    let result = install_inner(app).await;
    UPDATE_BUSY.store(false, Ordering::SeqCst);
    if let Err(e) = &result {
        crate::diagnostics::log(&format!("update install failed: {e}"));
        // Every failure must close the full-screen progress overlay.
        let _ = app.emit(
            "auto-update-status",
            serde_json::json!({ "status": "done" }),
        );
    }
    result
}

fn is_installed_copy() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .is_some_and(|dir| crate::uninstall_registry::install_scope(&dir).is_some())
}

fn install_needs_unavailable_elevation() -> bool {
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    else {
        return false;
    };
    crate::uninstall_registry::install_scope(&dir) == Some(true)
        && !crate::native_uninstall::is_elevated()
}

async fn install_inner(app: &AppHandle) -> Result<(), String> {
    let update_info = {
        let cached = LAST_CHECK.lock().ok().and_then(|c| c.clone());
        match cached {
            Some(res) if res.available && res.download_url.is_some() => res,
            _ => check(app, true).await?,
        }
    };

    if !update_info.available {
        return Err("no update available".to_string());
    }

    let version = update_info
        .version
        .ok_or_else(|| "the update release has no valid version".to_string())?;
    let version = normalized_release_version(&version)
        .ok_or_else(|| "the update release version is invalid".to_string())?;
    let download_url = update_info
        .download_url
        .ok_or_else(|| "the update release has no installer asset".to_string())?;
    if !is_expected_setup_url(&download_url, &version) {
        return Err(
            "the update release installer URL did not match the expected GLOOM release asset"
                .into(),
        );
    }

    crate::diagnostics::log(&format!(
        "update: downloading installer from {download_url}"
    ));
    let expected_hash = fetch_installer_checksum(app, &download_url, &version).await?;
    let temp_installer =
        download_verified_installer(app, &download_url, &version, expected_hash).await?;

    crate::diagnostics::log("update: download complete, launching installer");

    let _ = app.emit(
        "auto-update-status",
        serde_json::json!({
            "status": "installing",
            "progress": 100
        }),
    );

    let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let install_dir = current_exe.parent().unwrap_or(std::path::Path::new(""));
    let all_users = crate::uninstall_registry::install_scope(install_dir).unwrap_or(false);

    let mut args = vec![
        "--auto-install".to_string(),
        format!("--install-dir={}", install_dir.display()),
        format!("--wait-pid={}", std::process::id()),
        "--cleanup-self".to_string(),
    ];
    if all_users {
        args.push("--all-users".to_string());
    }

    if let Err(error) = launch_installer(&temp_installer, &args, all_users) {
        let _ = std::fs::remove_file(&temp_installer);
        return Err(error);
    }

    crate::state::SHUTTING_DOWN.store(true, Ordering::Relaxed);
    // Exiting here skips the normal shutdown path, so give the taskbar back first.
    crate::utils::set_taskbar_visibility(true, true);
    app.cleanup_before_exit();
    std::process::exit(0);
}

fn launch_installer(
    installer: &std::path::Path,
    args: &[String],
    all_users: bool,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

    if all_users && !crate::native_uninstall::is_elevated() {
        // Ask for permission before GLOOM exits, so declining leaves it running.
        let args = args
            .iter()
            .map(|arg| quote_arg(arg))
            .collect::<Vec<_>>()
            .join(" ");
        return if crate::native_uninstall::run_elevated(installer, &args) {
            Ok(())
        } else {
            Err("administrator permission is needed to update an all-users install".into())
        };
    }

    let spawn = |flags: u32| {
        std::process::Command::new(installer)
            .args(args)
            .creation_flags(flags)
            .spawn()
    };
    // Some launchers put GLOOM in a job that forbids breaking away.
    spawn(CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| spawn(0))
        .map(|_| ())
        .map_err(|error| format!("failed to start the installer: {error}"))
}

/// Backslashes before the closing quote must be doubled, or they escape it.
fn quote_arg(arg: &str) -> String {
    let trailing = arg.len() - arg.trim_end_matches('\\').len();
    format!("\"{arg}{}\"", "\\".repeat(trailing))
}

async fn fetch_installer_checksum(
    app: &AppHandle,
    url: &str,
    version: &str,
) -> Result<[u8; 32], String> {
    let client = github_http_client(
        format!("GLOOM/{}", app.package_info().version),
        Duration::from_secs(60),
    )?;
    let response = client
        .get(format!("{url}.sha256"))
        .send()
        .await
        .map_err(|e| format!("failed to fetch installer checksum: {e}"))?;
    if !response.status().is_success() || !is_trusted_github_download(response.url()) {
        return Err("the installer checksum could not be fetched from GitHub".into());
    }
    if response.content_length().is_some_and(|size| size > 4096) {
        return Err("the installer checksum file is unexpectedly large".into());
    }
    let body = response
        .bytes()
        .await
        .map_err(|e| format!("failed to read installer checksum: {e}"))?;
    if body.len() > 4096 {
        return Err("the installer checksum file is unexpectedly large".into());
    }
    let expected_name = format!("GLOOM-Setup-{version}.exe");
    parse_sha256_sidecar(
        std::str::from_utf8(&body).map_err(|_| "the installer checksum is not valid text")?,
        &expected_name,
    )
}

fn parse_sha256_sidecar(contents: &str, expected_name: &str) -> Result<[u8; 32], String> {
    let mut fields = contents.split_whitespace();
    let hex = fields
        .next()
        .ok_or_else(|| "the installer checksum is empty".to_string())?;
    let filename = fields
        .next()
        .ok_or_else(|| "the installer checksum has no filename".to_string())?;
    if filename.trim_start_matches('*') != expected_name
        || hex.len() != 64
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("the installer checksum does not match the expected release asset".into());
    }
    let mut digest = [0u8; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)
            .map_err(|_| "the installer checksum is malformed")?;
    }
    Ok(digest)
}

async fn download_verified_installer(
    app: &AppHandle,
    url: &str,
    version: &str,
    expected_hash: [u8; 32],
) -> Result<PathBuf, String> {
    let client = github_http_client(
        format!("GLOOM/{}", app.package_info().version),
        // Generous, for slow connections; a stalled one hits the read timeout instead.
        Duration::from_secs(30 * 60),
    )?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("failed to connect to installer download: {e}"))?;
    if !response.status().is_success() || !is_trusted_github_download(response.url()) {
        return Err(format!(
            "installer download failed with status {}",
            response.status()
        ));
    }
    let total_size = response.content_length();
    if total_size.is_some_and(|size| size == 0 || size > MAX_INSTALLER_BYTES) {
        return Err("the installer has an invalid download size".into());
    }

    let token = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp_installer = std::env::temp_dir().join(format!(
        "GLOOM-Setup-Update-{version}-{}-{token}.exe",
        std::process::id()
    ));
    let result = async {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_installer)
            .map_err(|e| format!("failed to create temporary installer: {e}"))?;
        let mut hasher = sha2::Sha256::new();
        let mut downloaded: u64 = 0;
        let mut last_percent = u32::MAX;

        let _ = app.emit(
            "auto-update-status",
            serde_json::json!({ "status": "downloading", "progress": 0 }),
        );
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("installer stream error: {e}"))?
        {
            downloaded = downloaded
                .checked_add(chunk.len() as u64)
                .ok_or("installer size overflow")?;
            if downloaded > MAX_INSTALLER_BYTES
                || total_size.is_some_and(|total| downloaded > total)
            {
                return Err("the installer download exceeded its expected size".into());
            }
            hasher.update(&chunk);
            file.write_all(&chunk)
                .map_err(|e| format!("failed to write installer: {e}"))?;
            if let Some(total) = total_size.filter(|total| *total > 0) {
                let percent = ((downloaded as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as u32;
                if percent != last_percent {
                    last_percent = percent;
                    let _ = app.emit(
                        "auto-update-status",
                        serde_json::json!({ "status": "downloading", "progress": percent }),
                    );
                }
            }
        }
        if downloaded == 0 || total_size.is_some_and(|total| downloaded != total) {
            return Err("the installer download was incomplete".into());
        }
        file.flush()
            .map_err(|e| format!("failed to flush installer: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("failed to sync installer: {e}"))?;
        drop(file);

        if hasher.finalize()[..] != expected_hash[..] {
            return Err("the installer SHA-256 checksum did not match the release".into());
        }
        validate_windows_installer(&temp_installer)?;
        Ok::<(), String>(())
    }
    .await;

    if let Err(error) = result {
        let _ = std::fs::remove_file(&temp_installer);
        return Err(error);
    }
    Ok(temp_installer)
}

fn is_trusted_github_download(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

fn validate_windows_installer(path: &std::path::Path) -> Result<(), String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("could not open downloaded installer: {e}"))?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if !(70..=MAX_INSTALLER_BYTES).contains(&size) {
        return Err("the downloaded installer has an invalid size".into());
    }
    let mut dos_header = [0u8; 64];
    file.read_exact(&mut dos_header)
        .map_err(|_| "the downloaded installer is incomplete".to_string())?;
    if &dos_header[..2] != b"MZ" {
        return Err("the downloaded installer is not a Windows executable".into());
    }
    let pe_offset = u32::from_le_bytes(
        dos_header[0x3c..0x40]
            .try_into()
            .expect("fixed DOS header range"),
    ) as u64;
    if pe_offset < 64 || pe_offset.checked_add(6).map_or(true, |end| end > size) {
        return Err("the downloaded installer has an invalid PE header".into());
    }
    file.seek(SeekFrom::Start(pe_offset))
        .map_err(|e| e.to_string())?;
    let mut pe_header = [0u8; 6];
    file.read_exact(&mut pe_header)
        .map_err(|_| "the downloaded installer is incomplete".to_string())?;
    if &pe_header[..4] != b"PE\0\0" || u16::from_le_bytes([pe_header[4], pe_header[5]]) != 0x8664 {
        return Err("the downloaded installer is not a 64-bit Windows application".into());
    }
    Ok(())
}

/// Startup entry point: always checks so the UI can show an update badge, and
/// auto-installs only when the user enabled it and the release has aged.
pub async fn run_startup_check(app: AppHandle) {
    let auto_update = automatic_checks_enabled(&app)
        && crate::utils::get_setting_str(&app, "gloom-auto-update").as_deref() == Some("true");

    if auto_update {
        let _ = app.emit(
            "auto-update-status",
            serde_json::json!({ "status": "checking" }),
        );
    }

    let ready_to_install =
        |result: &UpdateCheckResult| prerelease_channel(&app) || release_is_old_enough(result);

    let result = match check(&app, false).await {
        Ok(result) => result,
        Err(_) => {
            if auto_update {
                let _ = app.emit(
                    "auto-update-status",
                    serde_json::json!({ "status": "done" }),
                );
            }
            return;
        }
    };

    let _ = app.emit("update-available", &result);

    if !result.available {
        if auto_update {
            let _ = app.emit(
                "auto-update-status",
                serde_json::json!({ "status": "done" }),
            );
        }
        return;
    }

    if auto_update && ready_to_install(&result) && !is_installed_copy() {
        crate::diagnostics::log("auto-update: skipping silent install, this copy is not installed (portable or development build); leaving update available");
        let _ = app.emit(
            "auto-update-status",
            serde_json::json!({ "status": "done" }),
        );
    } else if auto_update && ready_to_install(&result) && install_needs_unavailable_elevation() {
        crate::diagnostics::log("auto-update: skipping silent install, all-users install needs elevation this process doesn't have; leaving update available for manual install");
        let _ = app.emit(
            "auto-update-status",
            serde_json::json!({ "status": "done" }),
        );
    } else if auto_update && ready_to_install(&result) {
        let _ = install(&app).await;
    } else if auto_update {
        let _ = app.emit(
            "auto-update-status",
            serde_json::json!({ "status": "done" }),
        );
    }
}

/// Runs the startup check, then keeps the update badge current on PCs that
/// stay on for days. Only startup auto-installs, so an update never interrupts work.
pub async fn run_update_checks(app: AppHandle) {
    run_startup_check(app.clone()).await;
    loop {
        // `check` itself goes online at most once per CHECK_INTERVAL_SECS. The hourly
        // wake-up picks that up after sleep and retries sooner when offline.
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
        let known = get_update_state(app.clone());
        if let Ok(result) = check(&app, false).await {
            if result.available && result.version != known.version {
                let _ = app.emit("update-available", &result);
            }
        }
    }
}

#[tauri::command]
pub async fn check_for_updates(app: AppHandle, force: bool) -> Result<UpdateCheckResult, String> {
    let result = check(&app, force).await?;
    let _ = app.emit("update-available", &result);
    Ok(result)
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    install(&app).await
}

#[tauri::command]
pub fn get_update_state(app: AppHandle) -> UpdateCheckResult {
    if let Ok(cached) = LAST_CHECK.lock() {
        if let Some(result) = cached.as_ref() {
            return result.clone();
        }
    }
    result_from_state(&read_state(&app))
}

fn parse_rfc3339_utc(value: &str) -> Option<i64> {
    if value.len() < 20 || !value.ends_with('Z') {
        return None;
    }
    let bytes = value.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return None;
    }
    let year: i64 = value.get(0..4)?.parse().ok()?;
    let month: i64 = value.get(5..7)?.parse().ok()?;
    let day: i64 = value.get(8..10)?.parse().ok()?;
    let hour: i64 = value.get(11..13)?.parse().ok()?;
    let minute: i64 = value.get(14..16)?.parse().ok()?;
    let second: i64 = value.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Howard Hinnant's days-from-civil algorithm.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tauri_action_pub_date() {
        assert_eq!(parse_rfc3339_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_utc("2026-09-13T18:14:46Z"),
            Some(1_789_323_286)
        );
        assert_eq!(
            parse_rfc3339_utc("2026-09-13T18:14:46.123Z"),
            Some(1_789_323_286)
        );
    }

    #[test]
    fn rejects_non_utc_and_malformed_dates() {
        assert_eq!(parse_rfc3339_utc("2026-09-13T18:14:46+02:00"), None);
        assert_eq!(parse_rfc3339_utc("not-a-date"), None);
        assert_eq!(parse_rfc3339_utc("2026-13-40T99:99:99Z"), None);
    }

    #[test]
    fn computes_civil_days() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 9, 13), 20_709);
    }

    #[test]
    fn parses_version_tuples_correctly() {
        assert_eq!(parse_version_tuple("2.7.0"), Some((2, 7, 0)));
        assert_eq!(parse_version_tuple("v2.7.1"), Some((2, 7, 1)));
        assert_eq!(parse_version_tuple("V3.0.12-beta.1"), Some((3, 0, 12)));
        assert_eq!(parse_version_tuple("1.0"), Some((1, 0, 0)));
        assert_eq!(parse_version_tuple("invalid"), None);
    }

    #[test]
    fn accepts_only_safe_three_part_release_versions() {
        assert_eq!(normalized_release_version("v2.8.0"), Some("2.8.0".into()));
        assert_eq!(
            normalized_release_version("2.8.0-beta.1"),
            Some("2.8.0-beta.1".into())
        );
        assert_eq!(normalized_release_version("2.8"), None);
        assert_eq!(normalized_release_version("2.8.0/other.exe"), None);
    }

    #[test]
    fn parses_only_matching_sha256_sidecars() {
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let parsed = parse_sha256_sidecar(
            &format!("{hash}  GLOOM-Setup-2.8.0.exe\n"),
            "GLOOM-Setup-2.8.0.exe",
        )
        .unwrap();
        assert_eq!(parsed[0], 0x01);
        assert_eq!(parsed[31], 0xef);
        assert!(
            parse_sha256_sidecar(&format!("{hash}  other.exe"), "GLOOM-Setup-2.8.0.exe").is_err()
        );
        assert!(
            parse_sha256_sidecar("bad  GLOOM-Setup-2.8.0.exe", "GLOOM-Setup-2.8.0.exe").is_err()
        );
    }

    #[test]
    fn quotes_installer_arguments() {
        assert_eq!(
            quote_arg(r"--install-dir=C:\Program Files\GLOOM"),
            r#""--install-dir=C:\Program Files\GLOOM""#
        );
        assert_eq!(quote_arg(r"--install-dir=D:\"), r#""--install-dir=D:\\""#);
    }

    #[test]
    fn compares_versions_correctly() {
        assert!(is_newer_version("2.7.0", "2.7.1"));
        assert!(is_newer_version("2.7.0", "v2.7.1"));
        assert!(is_newer_version("2.7.1", "2.8.0"));
        assert!(is_newer_version("2.7.1", "3.0.0"));
        assert!(!is_newer_version("2.7.1", "2.7.1"));
        assert!(!is_newer_version("2.7.1", "v2.7.1"));
        assert!(!is_newer_version("2.7.1", "2.7.0"));
        assert!(!is_newer_version("3.0.0", "2.9.9"));
    }

    #[test]
    fn parses_github_release_payload() {
        let json = serde_json::json!({
            "tag_name": "v2.8.0",
            "published_at": "2026-11-20T12:00:00Z",
            "body": "Awesome update notes",
            "draft": false,
            "assets": [
                {
                    "name": "GLOOM-2.8.0-portable.zip",
                    "browser_download_url": "https://github.com/NandiVardhan2007/GLOOM/releases/download/v2.8.0/GLOOM-2.8.0-portable.zip"
                },
                {
                    "name": "GLOOM-Setup-2.8.0.exe",
                    "browser_download_url": "https://github.com/NandiVardhan2007/GLOOM/releases/download/v2.8.0/GLOOM-Setup-2.8.0.exe"
                }
            ]
        });

        let res = parse_release_json(&json, "2.7.1").expect("should parse");
        assert!(res.available);
        assert_eq!(res.version.as_deref(), Some("2.8.0"));
        assert_eq!(res.download_url.as_deref(), Some("https://github.com/NandiVardhan2007/GLOOM/releases/download/v2.8.0/GLOOM-Setup-2.8.0.exe"));
        assert_eq!(res.body.as_deref(), Some("Awesome update notes"));
    }

    #[test]
    fn parses_latest_json_manifest() {
        let json = serde_json::json!({
            "version": "v2.8.0",
            "pub_date": "2026-11-20T12:00:00Z",
            "notes": "Manifest update notes",
            "platforms": {
                "windows-x86_64": {
                    "url": "https://github.com/NandiVardhan2007/GLOOM/releases/download/v2.8.0/GLOOM-Setup-2.8.0.exe"
                }
            }
        });

        let res = parse_release_json(&json, "2.7.1").expect("should parse");
        assert!(res.available);
        assert_eq!(res.version.as_deref(), Some("2.8.0"));
        assert_eq!(res.download_url.as_deref(), Some("https://github.com/NandiVardhan2007/GLOOM/releases/download/v2.8.0/GLOOM-Setup-2.8.0.exe"));
    }

    #[test]
    fn ignores_unversioned_or_untrusted_installer_assets() {
        let json = serde_json::json!({
            "tag_name": "v2.8.0",
            "draft": false,
            "assets": [
                { "name": "GLOOM-Setup.exe", "browser_download_url": "https://github.com/NandiVardhan2007/GLOOM/releases/download/v2.8.0/GLOOM-Setup.exe" },
                { "name": "GLOOM-Setup-2.8.0.exe", "browser_download_url": "https://example.com/GLOOM-Setup-2.8.0.exe" }
            ]
        });
        let res = parse_release_json(&json, "2.7.1").unwrap();
        assert!(!res.available);
        assert!(res.download_url.is_none());
    }
}

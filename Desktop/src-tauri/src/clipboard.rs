use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

pub const MAX_CLIPBOARD_ITEMS: usize = 30;
const HISTORY_FILE: &str = "clipboard-history.json";

static CLIPBOARD_HISTORY: Mutex<Vec<ClipboardItem>> = Mutex::new(Vec::new());

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct ClipboardItem {
    pub id: String,
    pub text: String,
    pub timestamp: u64,
    pub char_count: usize,
}

fn history_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(HISTORY_FILE))
}

/// Encrypts or decrypts for the signed-in Windows account, so the file can't be
/// read by other accounts or from a copied disk.
fn dpapi(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into().ok()?,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        if encrypt {
            CryptProtectData(&input, None, None, None, None, flags, &mut output)
        } else {
            CryptUnprotectData(&input, None, None, None, None, flags, &mut output)
        }
        .ok()?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Some(bytes)
    }
}

/// The saved items, and whether they came from the plain text file older versions wrote.
fn decode_history(bytes: &[u8]) -> (Vec<ClipboardItem>, bool) {
    match dpapi(bytes, false) {
        Some(json) => (serde_json::from_slice(&json).unwrap_or_default(), false),
        None => match serde_json::from_slice(bytes) {
            Ok(items) => (items, true),
            Err(_) => (Vec::new(), false),
        },
    }
}

pub fn load_history(app: &AppHandle) -> Vec<ClipboardItem> {
    let (items, plain_text) = history_path(app)
        .and_then(|p| std::fs::read(p).ok())
        .map(|bytes| decode_history(&bytes))
        .unwrap_or_default();
    if plain_text {
        save_history(app, &items);
    }

    if let Ok(mut guard) = CLIPBOARD_HISTORY.lock() {
        *guard = items.clone();
    }
    items
}

fn save_history(app: &AppHandle, items: &[ClipboardItem]) {
    if let Some(path) = history_path(app) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let encrypted = serde_json::to_vec(items)
            .ok()
            .and_then(|json| dpapi(&json, true));
        if let Some(content) = encrypted {
            let _ = std::fs::write(path, content);
        } else {
            crate::diagnostics::log("clipboard: history could not be encrypted, not saved");
        }
    }
}

/// The panel's switch in settings also controls recording: off means nothing is kept.
pub fn enabled(app: &AppHandle) -> bool {
    crate::utils::get_setting_str(app, "gloom-panel-clipboard-enabled").as_deref() != Some("false")
}

pub fn push_clip_internal(history: &mut Vec<ClipboardItem>, text: String) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    // Do nothing if identical to the most recent clip
    if let Some(first) = history.first() {
        if first.text == text {
            return false;
        }
    }

    // If it exists earlier in history, remove the old instance so it moves to top
    history.retain(|item| item.text != text);

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let char_count = text.chars().count();
    let id = format!("{}_{}", now, char_count);

    history.insert(
        0,
        ClipboardItem {
            id,
            text,
            timestamp: now,
            char_count,
        },
    );

    if history.len() > MAX_CLIPBOARD_ITEMS {
        history.truncate(MAX_CLIPBOARD_ITEMS);
    }

    true
}

pub fn add_clip(app: &AppHandle, text: String) {
    if !enabled(app) {
        return;
    }
    let mut history = match CLIPBOARD_HISTORY.lock() {
        Ok(guard) => guard,
        Err(_) => return,
    };

    if !push_clip_internal(&mut history, text) {
        return;
    }

    let items_clone = history.clone();
    drop(history);

    save_history(app, &items_clone);
    let _ = app.emit("clipboard-history-updated", &items_clone);
}

/// Password managers mark what they copy so clipboard tools leave it alone.
/// The clipboard must already be open.
#[cfg(windows)]
unsafe fn marked_as_private() -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{
        GetClipboardData, IsClipboardFormatAvailable, RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    for name in [
        w!("ExcludeClipboardContentFromMonitorProcessing"),
        w!("Clipboard Viewer Ignore"),
    ] {
        if IsClipboardFormatAvailable(RegisterClipboardFormatW(name)).is_ok() {
            return true;
        }
    }

    let allowed = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
    if IsClipboardFormatAvailable(allowed).is_err() {
        return false;
    }
    let Ok(handle) = GetClipboardData(allowed) else {
        return true;
    };
    let memory = HGLOBAL(handle.0);
    if GlobalSize(memory) < std::mem::size_of::<u32>() {
        return true;
    }
    let value = GlobalLock(memory) as *const u32;
    if value.is_null() {
        return true;
    }
    let private = value.read_unaligned() == 0;
    let _ = GlobalUnlock(memory);
    private
}

#[cfg(windows)]
pub fn read_win32_clipboard_text() -> Option<String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    const CF_UNICODETEXT: u32 = 13;

    unsafe {
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        if !opened {
            return None;
        }

        let result = (|| {
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() || marked_as_private() {
                return None;
            }

            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            if handle.is_invalid() {
                return None;
            }

            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal);
            if ptr.is_null() {
                return None;
            }

            let u16_ptr = ptr as *const u16;
            // Apps don't always terminate the text, so never read past the allocation.
            let limit = (GlobalSize(hglobal) / 2).min(500_000);
            let mut len = 0;
            while len < limit && *u16_ptr.add(len) != 0 {
                len += 1;
            }

            let slice = std::slice::from_raw_parts(u16_ptr, len);
            let text = String::from_utf16_lossy(slice);

            let _ = GlobalUnlock(hglobal);
            Some(text)
        })();

        let _ = CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
pub fn read_win32_clipboard_text() -> Option<String> {
    None
}

pub fn start_clipboard_monitor(app_handle: AppHandle) {
    #[cfg(windows)]
    {
        use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

        load_history(&app_handle);

        std::thread::spawn(move || {
            let mut last_seq: u32 = unsafe { GetClipboardSequenceNumber() };

            if let Some(initial_text) = read_win32_clipboard_text() {
                add_clip(&app_handle, initial_text);
            }

            loop {
                std::thread::sleep(std::time::Duration::from_millis(300));

                if crate::state::SHUTTING_DOWN.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }

                let current_seq = unsafe { GetClipboardSequenceNumber() };
                if current_seq != last_seq {
                    last_seq = current_seq;

                    if let Some(text) = read_win32_clipboard_text() {
                        add_clip(&app_handle, text);
                    }
                }
            }
        });
    }

    #[cfg(not(windows))]
    {
        let _ = app_handle;
    }
}

#[tauri::command]
pub fn get_clipboard_history(app: AppHandle) -> Vec<ClipboardItem> {
    if let Ok(guard) = CLIPBOARD_HISTORY.lock() {
        if !guard.is_empty() {
            return guard.clone();
        }
    }
    load_history(&app)
}

#[tauri::command]
pub fn clear_clipboard_history(app: AppHandle) -> Result<(), String> {
    if let Ok(mut guard) = CLIPBOARD_HISTORY.lock() {
        guard.clear();
    }
    save_history(&app, &[]);
    let _ = app.emit("clipboard-history-updated", Vec::<ClipboardItem>::new());
    Ok(())
}

/// The notch never takes focus, and browsers refuse clipboard access to an
/// unfocused page, so the copy happens here.
#[tauri::command]
pub fn copy_text(text: String) -> Result<(), String> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    const CF_UNICODETEXT: u32 = 13;
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let memory =
            GlobalAlloc(GMEM_MOVEABLE, utf16.len() * 2).map_err(|e| format!("copy failed: {e}"))?;
        let target = GlobalLock(memory) as *mut u16;
        let written = if target.is_null() || OpenClipboard(None).is_err() {
            Err("the clipboard is in use by another app".to_string())
        } else {
            std::ptr::copy_nonoverlapping(utf16.as_ptr(), target, utf16.len());
            let _ = GlobalUnlock(memory);
            let result = EmptyClipboard()
                .and_then(|_| SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))))
                .map(|_| ())
                .map_err(|e| format!("copy failed: {e}"));
            let _ = CloseClipboard();
            result
        };
        // Once it is set, the clipboard owns the memory.
        if written.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        written
    }
}

#[tauri::command]
pub fn request_notch_keyboard_focus(app: AppHandle, focus: bool) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        if focus {
            let _ = window.set_focus();
        } else {
            #[cfg(windows)]
            {
                use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
                unsafe {
                    let _ = SetFocus(None);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_is_encrypted_and_plain_text_files_still_load() {
        let mut items = Vec::new();
        push_clip_internal(&mut items, "secret text".to_string());
        let json = serde_json::to_vec(&items).unwrap();

        let encrypted = dpapi(&json, true).unwrap();
        assert!(!encrypted.windows(11).any(|w| w == b"secret text"));
        assert_eq!(decode_history(&encrypted), (items.clone(), false));
        assert_eq!(decode_history(&json), (items, true));
        assert_eq!(decode_history(b"damaged"), (Vec::new(), false));
    }

    #[test]
    fn test_clipboard_item_serialization() {
        let item = ClipboardItem {
            id: "123_4".to_string(),
            text: "Hello GLOOM".to_string(),
            timestamp: 1700000000,
            char_count: 11,
        };

        let json = serde_json::to_string(&item).expect("serialize");
        assert!(json.contains("\"char_count\":11"));
        assert!(json.contains("\"text\":\"Hello GLOOM\""));

        let deserialized: ClipboardItem = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(item, deserialized);
    }

    #[test]
    fn test_push_clip_internal_deduplication_and_limit() {
        let mut history = Vec::new();

        assert!(push_clip_internal(&mut history, "First Clip".to_string()));
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].text, "First Clip");

        // Duplicate consecutive insertion should be ignored
        assert!(!push_clip_internal(&mut history, "First Clip".to_string()));
        assert_eq!(history.len(), 1);

        // Blank or whitespace-only clips should be rejected
        assert!(!push_clip_internal(&mut history, "   ".to_string()));
        assert_eq!(history.len(), 1);

        // Second unique clip
        assert!(push_clip_internal(&mut history, "Second Clip".to_string()));
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].text, "Second Clip");
        assert_eq!(history[1].text, "First Clip");

        // Re-copying First Clip moves it to the top
        assert!(push_clip_internal(&mut history, "First Clip".to_string()));
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].text, "First Clip");
        assert_eq!(history[1].text, "Second Clip");

        // Fill past MAX_CLIPBOARD_ITEMS
        for i in 0..MAX_CLIPBOARD_ITEMS + 5 {
            push_clip_internal(&mut history, format!("Clip #{i}"));
        }
        assert_eq!(history.len(), MAX_CLIPBOARD_ITEMS);
    }
}

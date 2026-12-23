use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct ToastNotification {
    pub id: u32,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp: u64,
}

static NOTIFICATION_LISTENER_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(windows)]
pub fn start_notification_listener(app_handle: AppHandle) {
    if NOTIFICATION_LISTENER_ACTIVE.swap(true, Ordering::SeqCst) {
        return;
    }

    std::thread::spawn(move || {
        use windows::UI::Notifications::Management::{
            UserNotificationListener, UserNotificationListenerAccessStatus,
        };
        use windows::UI::Notifications::NotificationKinds;

        let Ok(listener) = UserNotificationListener::Current() else {
            crate::diagnostics::log(
                "notifications: UserNotificationListener not supported on this OS",
            );
            return;
        };

        let access = match listener.RequestAccessAsync() {
            Ok(op) => match op.get() {
                Ok(status) => status,
                Err(e) => {
                    crate::diagnostics::log(&format!("notifications: RequestAccess error: {e}"));
                    return;
                }
            },
            Err(e) => {
                crate::diagnostics::log(&format!("notifications: failed to request access: {e}"));
                return;
            }
        };

        if access != UserNotificationListenerAccessStatus::Allowed {
            crate::diagnostics::log(&format!("notifications: access not allowed ({access:?})"));
            return;
        }

        crate::diagnostics::log("notifications: access granted, listening for toast notifications");

        let mut seen: Option<HashSet<u32>> = None;
        loop {
            if crate::state::SHUTTING_DOWN.load(Ordering::Relaxed) {
                break;
            }

            if let Some(current) = listener
                .GetNotificationsAsync(NotificationKinds::Toast)
                .and_then(|op| op.get())
                .ok()
                .map(|list| list.into_iter().collect::<Vec<_>>())
            {
                let ids: Vec<u32> = current.iter().filter_map(|n| n.Id().ok()).collect();
                for id in fresh_ids(&mut seen, &ids) {
                    let toast = current
                        .iter()
                        .find(|n| n.Id().is_ok_and(|other| other == id))
                        .and_then(|n| read_toast(id, n));
                    if let Some(toast) = toast {
                        let _ = app_handle.emit("windows-toast-notification", &toast);
                    }
                }
            }

            std::thread::sleep(std::time::Duration::from_millis(1000));
        }
    });
}

/// Ids that were not there on the previous poll. The first poll only records
/// what is already in the notification center. Comparing whole sets, not just
/// the latest id, keeps a dismissed toast from bringing back the one below it.
fn fresh_ids(seen: &mut Option<HashSet<u32>>, current: &[u32]) -> Vec<u32> {
    let fresh = match seen {
        Some(seen) => current
            .iter()
            .copied()
            .filter(|id| !seen.contains(id))
            .collect(),
        None => Vec::new(),
    };
    *seen = Some(current.iter().copied().collect());
    fresh
}

#[cfg(windows)]
fn read_toast(
    id: u32,
    notification: &windows::UI::Notifications::UserNotification,
) -> Option<ToastNotification> {
    use windows::UI::Notifications::KnownNotificationBindings;

    let app_name = notification
        .AppInfo()
        .and_then(|info| info.DisplayInfo())
        .and_then(|display| display.DisplayName())
        .map(|name| name.to_string())
        .unwrap_or_else(|_| "Notification".to_string());

    let lines = notification
        .Notification()
        .and_then(|n| n.Visual())
        .and_then(|visual| visual.GetBinding(&KnownNotificationBindings::ToastGeneric()?))
        .and_then(|binding| binding.GetTextElements())
        .ok()?;
    let line = |index| {
        lines
            .GetAt(index)
            .and_then(|element| element.Text())
            .map(|text| text.to_string())
            .unwrap_or_default()
    };
    let (title, body) = (line(0), line(1));
    if title.is_empty() && body.is_empty() {
        return None;
    }

    Some(ToastNotification {
        id,
        app_name,
        title,
        body,
        timestamp: now_secs(),
    })
}

#[cfg(not(windows))]
pub fn start_notification_listener(app_handle: AppHandle) {
    let _ = app_handle;
}

#[tauri::command]
pub fn get_notification_listener_status() -> bool {
    NOTIFICATION_LISTENER_ACTIVE.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn announces_only_notifications_that_just_arrived() {
        let mut seen = None;
        assert!(fresh_ids(&mut seen, &[1, 2]).is_empty());
        assert_eq!(fresh_ids(&mut seen, &[1, 2, 3]), [3]);
        // Dismissing the newest must not announce the older one again.
        assert!(fresh_ids(&mut seen, &[1, 2]).is_empty());

        // The first notification after an empty notification center counts.
        let mut seen = None;
        assert!(fresh_ids(&mut seen, &[]).is_empty());
        assert_eq!(fresh_ids(&mut seen, &[7]), [7]);
    }

    #[test]
    fn test_toast_notification_serialization() {
        let toast = ToastNotification {
            id: 42,
            app_name: "Slack".to_string(),
            title: "New Message".to_string(),
            body: "Hey there!".to_string(),
            timestamp: 1700000000,
        };

        let json = serde_json::to_string(&toast).expect("serialize");
        assert!(json.contains("\"app_name\":\"Slack\""));
        assert!(json.contains("\"title\":\"New Message\""));

        let deserialized: ToastNotification = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(toast, deserialized);
    }
}

//! Desktop notifications.
//!
//! One rule: a broken or absent notification service must never break a session.
//! A Linux login without a notification daemon, a locked-down managed desktop, a
//! toast that the OS refuses — all of those are inert here. The in-app notice in
//! the UCAL window stays the reliable channel.

#[cfg(test)]
use std::sync::Mutex;

/// Delivers one OS-level notification.
pub trait ToastSink: Send + Sync {
    fn show(&self, summary: &str, body: &str);
}

/// The real desktop notification centre.
pub struct SystemToasts;

impl ToastSink for SystemToasts {
    fn show(&self, summary: &str, body: &str) {
        let shown = notify_rust::Notification::new()
            .appname("UCAL")
            .summary(summary)
            .body(body)
            .timeout(notify_rust::Timeout::Milliseconds(6_000))
            .show();
        // No daemon, no permission, no queue: the user still has the window.
        drop(shown);
    }
}

/// Remembers what would have been shown, so tests can assert on it.
#[cfg(test)]
#[derive(Default)]
pub struct RecordingToasts {
    shown: Mutex<Vec<(String, String)>>,
}

#[cfg(test)]
impl RecordingToasts {
    pub fn shown(&self) -> Vec<(String, String)> {
        self.shown.lock().unwrap().clone()
    }
}

#[cfg(test)]
impl ToastSink for RecordingToasts {
    fn show(&self, summary: &str, body: &str) {
        self.shown
            .lock()
            .unwrap()
            .push((summary.to_string(), body.to_string()));
    }
}

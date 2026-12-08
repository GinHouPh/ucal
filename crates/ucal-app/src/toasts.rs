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
            // Checklist NFR-8/G1: clicking the toast (or its button) brings
            // UCAL back to the foreground. The wait runs on its own thread
            // so the engine is never blocked by the notification centre.
            .action("open", "Open UCAL")
            .show();
        if let Ok(handle) = shown {
            std::thread::spawn(move || {
                handle.wait_for_action(|_action| request_focus());
            });
        }
    }
}

/// Installed once by the app; toast activation pushes through it and the
/// next frame focuses the window.
static FOCUS_CHANNEL: std::sync::OnceLock<std::sync::mpsc::Sender<()>> = std::sync::OnceLock::new();

/// Checklist NFR-8/G1: the notification callback is a static closure with no
/// app handle, so it can only push a focus request through this channel.
pub fn request_focus() {
    if let Some(sender) = FOCUS_CHANNEL.get() {
        let _ = sender.send(());
    }
}

/// Called once at startup; returns the receiver the frame loop drains.
/// Each received token means "a toast was clicked - focus the window".
pub fn install_focus_requester() -> std::sync::mpsc::Receiver<()> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let _ = FOCUS_CHANNEL.set(sender);
    receiver
}

#[cfg(test)]
mod focus_tests {
    use super::*;

    #[test]
    fn a_focus_request_without_an_installed_window_is_harmless() {
        // Startup ordering must not matter: a toast from a previous run or
        // a race before install_focus_requester cannot panic.
        request_focus();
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

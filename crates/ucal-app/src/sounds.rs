//! Sound cues.
//!
//! One rule, shared with desktop notifications: a broken or absent sound
//! service must never break a session. Every backend here is fire-and-forget.
//!
//! Backends: the Windows message beep (no audio assets to bundle), macOS
//! ships `afplay` and a system sound set, and Linux best-effort plays the
//! freedesktop bell through `paplay` when PulseAudio/PipeWire is present.
//! Where no player exists the cue is simply silent — the in-app notice stays
//! the reliable channel.

/// Plays one sound cue.
pub trait SoundSink: Send + Sync {
    fn play(&self);
}

/// The platform's own notification sound.
pub struct SystemSounds;

impl SoundSink for SystemSounds {
    fn play(&self) {
        #[cfg(windows)]
        {
            // The system asterisk cue: no bundled asset, no spawned process.
            // A failure is silent by design: the cue must never break a session.
            let _ = unsafe {
                windows::Win32::System::Diagnostics::Debug::MessageBeep(
                    windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(0x40),
                )
            };
        }
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("afplay")
                .arg("/System/Library/Sounds/Ping.aiff")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let _ = std::process::Command::new("paplay")
                .arg("/usr/share/sounds/freedesktop/stereo/bell.oga")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
        #[allow(unreachable_code)]
        {}
    }
}

/// Remembers how many cues would have played, so tests can assert on it.
#[cfg(test)]
#[derive(Default)]
pub struct RecordingSounds {
    played: std::sync::Mutex<usize>,
}

#[cfg(test)]
impl SoundSink for RecordingSounds {
    fn play(&self) {
        *self.played.lock().unwrap() += 1;
    }
}

#[cfg(test)]
impl RecordingSounds {
    pub fn played(&self) -> usize {
        *self.played.lock().unwrap()
    }
}

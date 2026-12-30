//! Telling the person a moment happened (`services/notifications/announce.ts`):
//! the taskbar button lights while Aurora is not in front, a tone plays (only
//! in the background unless that is off), and a chip in the header names the
//! chat that ended. `--quiet` turns light and tone off (for automated runs).

mod chip;
mod tone;

pub use chip::Ended;

use gpui_kit::Window;

use crate::{app_log, saved::Moment, shell::Shell, window_front};

/// What to do for a moment: `(light the taskbar, play the tone)`.
pub fn decide(moment: &Moment, in_front: bool) -> (bool, bool) {
    (
        moment.taskbar && !in_front,
        moment.sound && !(moment.only_in_background && in_front),
    )
}

#[cfg(target_os = "windows")]
fn glow(window: &Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FlashWindowEx, FLASHWINFO, FLASHW_TIMERNOFG, FLASHW_TRAY,
    };
    let Some(parent) = crate::native_view::Parent::of(window) else {
        return;
    };
    let info = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: parent.hwnd(),
        // Lights the button until the window comes to the front.
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 1,
        dwTimeout: 0,
    };
    // SAFETY: a struct of its own size naming this process's own window.
    unsafe { FlashWindowEx(&info) };
}

/// The one call of `winmm` this window makes. Declared here: turning the
/// feature on in `windows-sys` rebuilds every crate that uses it.
#[cfg(target_os = "windows")]
mod winmm {
    #[link(name = "winmm")]
    extern "system" {
        pub fn PlaySoundW(sound: *const u16, module: *const core::ffi::c_void, flags: u32) -> i32;
    }
    pub const ASYNC: u32 = 0x0001;
    pub const NODEFAULT: u32 = 0x0002;
    pub const MEMORY: u32 = 0x0004;
}

#[cfg(target_os = "windows")]
fn play(wav: Vec<u8>) {
    use std::sync::Mutex;
    // Windows reads the buffer while it plays, so the newest one is kept.
    static PLAYING: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    let Ok(mut held) = PLAYING.lock() else {
        return;
    };
    // SAFETY: a null sound stops the one playing, so the old buffer can go.
    unsafe { winmm::PlaySoundW(std::ptr::null(), std::ptr::null(), 0) };
    *held = wav;
    // SAFETY: with the memory flag the pointer is a WAV image in memory that
    // lives in `PLAYING` until the next call stops it.
    let played = unsafe {
        winmm::PlaySoundW(
            held.as_ptr().cast(),
            std::ptr::null(),
            winmm::MEMORY | winmm::ASYNC | winmm::NODEFAULT,
        )
    };
    if played == 0 {
        app_log::warn("could not play the notification sound");
    }
}

/// Preferences → Notifications → Play: the chosen tone at the chosen volume.
pub fn preview(tone: &str, volume: u8) {
    let tone = match tone {
        "soft" => crate::saved::Tone::Soft,
        "ping" => crate::saved::Tone::Ping,
        _ => crate::saved::Tone::Chime,
    };
    #[cfg(target_os = "windows")]
    if let Some(wav) = tone::wav(tone, volume) {
        play(wav);
    }
}

impl Shell {
    /// `in_mini`: the person is in the small window, which shows it.
    pub fn announce(&self, finished: bool, in_mini: bool, window: &mut Window) {
        if self.options.quiet || self.engine.link().is_none() {
            return;
        }
        let moment = if finished { self.saved.finished } else { self.saved.question };
        let (light, sound) = decide(&moment, in_mini || window_front::is_in_front(window));
        #[cfg(target_os = "windows")]
        {
            if light {
                glow(window);
            }
            if let Some(wav) = sound.then(|| tone::wav(moment.tone, moment.volume)).flatten() {
                play(wav);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::Saved;

    #[test]
    fn in_front_is_quiet_and_dark_by_default() {
        let moment = Saved::default().finished;
        assert_eq!(decide(&moment, true), (false, false));
        assert_eq!(decide(&moment, false), (true, true));
        let always = Moment { only_in_background: false, ..moment };
        assert_eq!(decide(&always, true), (false, true));
        let silent = Moment { sound: false, taskbar: false, ..moment };
        assert_eq!(decide(&silent, false), (false, false));
    }
}

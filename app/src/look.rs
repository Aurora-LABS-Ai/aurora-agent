//! The window's own look settings (`native-theme.json`), in a folder of its
//! own. Today's Aurora Appearance settings are never read or written.

use std::path::PathBuf;

use aurora_theme as theme;
use gpui_kit::{App, Window};

use crate::app_log;

/// Names the window's folder in place of its usual one.
pub const FOLDER_OVERRIDE: &str = aurora_host::places::WINDOW_OVERRIDE;

/// `~/.aurora-agent/settings`; `--data` keeps a run's window files with its
/// data. Tests get a folder of their own, so that they never read or write the
/// person's saved window.
pub fn folder() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("aurora-window-test-{}", std::process::id())));
    }
    aurora_host::places::window_folder()
}

/// Apply the saved settings, or the defaults. `light` is `--light`: light for
/// this run only.
pub fn load(cx: &mut App, light: bool) {
    let mut settings = folder()
        .map(|folder| theme::Settings::load(&folder))
        .unwrap_or_default();
    if light {
        settings.mode = theme::Mode::Light;
    }
    theme::apply(cx, &settings);
}

/// Follow Windows' light/dark for this window, and save every change made to
/// the settings from now on.
pub fn follow(window: &mut Window, cx: &mut App) {
    theme::follow_window(window);
    let mut saved = theme::get(cx).settings.clone();
    cx.observe_global::<theme::Theme>(move |cx| {
        let now = theme::get(cx).settings.clone();
        if now == saved {
            return;
        }
        saved = now;
        if let Some(folder) = folder() {
            if let Err(error) = saved.save(&folder) {
                app_log::warn(&format!("the look settings were not saved: {error}"));
            }
        }
    })
    .detach();
}

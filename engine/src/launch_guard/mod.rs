//! What runs at the click, before the Tauri builder, so Aurora opens fast.
//!
//! Measured 2026-12-14 (`.knowledge/lesson.md`): the wait between "Aurora
//! starting" and a window is Tauri building the main window's WebView2, before
//! any of our setup runs. It is 0.8–1.4 s normally and 8–13 s when an earlier
//! Aurora was killed and left its `msedgewebview2.exe` helpers holding the
//! browser profile. Clicking again while waiting started more Aurora copies,
//! which queued for the same profile.
//!
//! - **Leftover helpers** ([`leftover_webview`]): when this is the only
//!   Aurora, WebView2 processes still holding Aurora's profiles belong to an
//!   Aurora that is gone, and are ended before the window is built.
//! - **One Aurora** ([`single_window`]): a plain launch (an icon click) while
//!   another Aurora runs brings that Aurora's window forward and exits. The
//!   presence guard `aurora agent` reads is taken here, at the click, rather
//!   than after the window build, so a second `aurora agent` a few seconds
//!   later sees this Aurora coming instead of launching another.

mod leftover_webview;
mod single_window;

use std::time::Duration;

use single_instance::SingleInstance;

/// What [`begin`] decided.
pub enum Begin {
    /// Another Aurora was running and its window was brought forward: exit.
    HandedToRunningAurora,
    /// Start this Aurora. The presence guard goes to the app's managed state
    /// (`commands::CliPresence`) and must live as long as the process.
    Start(Option<SingleInstance>),
}

/// Everything before the Tauri builder. `plain_launch` is a launch with no
/// arguments (an icon click); only that kind is handed to a running Aurora,
/// because a launch naming a folder or `--agent` asks for something the
/// running window was not told.
pub fn begin(plain_launch: bool) -> Begin {
    let presence = crate::cli_delegate::presence::hold();
    let only_aurora = presence.as_ref().is_some_and(|guard| guard.is_single());
    let another_running = presence.as_ref().is_some_and(|guard| !guard.is_single());

    if another_running && plain_launch {
        if single_window::bring_running_aurora_forward(Duration::from_secs(3)) {
            crate::logging::log_info(
                "startup",
                "another Aurora is already running; brought its window forward instead of starting a second one",
            );
            return Begin::HandedToRunningAurora;
        }
        crate::logging::log_warn(
            "startup",
            "another Aurora is running but showed no window within 3 s; starting a second Aurora",
        );
    }

    if only_aurora {
        leftover_webview::end_leftover_helpers();
    } else if presence.is_none() {
        crate::logging::log_warn(
            "startup",
            "could not tell whether another Aurora runs (presence guard unavailable); left WebView2 helpers alone",
        );
    }

    Begin::Start(presence)
}

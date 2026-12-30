//! The window without Chromium, for the tests that start the real program. The
//! one a person opens is the library, started by CEF's bootstrap (`lib.rs`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    aurora_app::window();
}

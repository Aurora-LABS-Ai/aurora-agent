//! Aurora's native window, as a DLL: Chromium's sandbox needs the program to be
//! CEF's own `bootstrap.exe`, renamed, which loads the DLL of the same name
//! (`../../browser/READY.md`).

mod age;
mod app_log;
mod approvals;
mod archive;
mod archive_rows;
mod asks;
mod at_files;
mod browser_tab;
mod canvas_camera;
mod canvas_page;
mod chat_actions;
mod chat_menu;
mod chat_model;
mod chat_open;
mod chips;
mod command;
mod crash_trace;
mod desktop;
mod documents;
mod gallery;
#[cfg(test)]
mod editor_tests;
mod frames;
mod guarded_host;
mod home;
mod icon_rail;
mod live;
mod notify;
mod open_files;
mod saved;
mod status;
#[cfg(test)]
mod key_tests;
mod layout_memory;
#[cfg(test)]
mod list_tests;
mod look;
mod mcp_lanes;
mod memory_check;
mod native_view;
mod notices;
mod options;
mod outside;
#[cfg(test)]
mod outside_tests;
mod pages;
mod phone;
mod pick;
mod placement;
mod project_pins;
mod rail;
mod reach;
mod sample;
mod selected;
#[cfg(test)]
mod selected_tests;
mod send;
mod session;
mod sharp;
mod shell;
mod side_chat;
mod single_start;
mod surface;
mod side_panel;
mod sidebar;
mod sliding;
mod titlebar;
mod view;
mod waiting;
mod wake;
mod web_cycles;
mod web_panel;
mod window_front;

use std::time::Instant;

use aurora_theme as theme;
use gpui_kit::{size, AppContext as _, TaskExt as _, TitlebarOptions, WindowBounds, WindowOptions};

/// Called by CEF's bootstrap, once in every process of the program.
///
/// # Safety
/// The bootstrap passes this module's handle and its sandbox information.
#[no_mangle]
pub unsafe extern "C" fn RunWinMain(
    instance: aurora_browser::HINSTANCE,
    _command_line: *const u16,
    _show_command: i32,
    sandbox_info: *mut u8,
) -> i32 {
    browser_tab::program(instance, sandbox_info, window)
}

/// Open the window and stay until it is closed.
pub fn window() {
    let started = Instant::now();
    // Before anything that could make a window.
    let sharp = sharp::draw_sharp();
    let options = options::Options::from_args(std::env::args().skip(1));
    options.use_data_folder();
    app_log::use_sample_log(options.sample);
    crash_trace::install();
    if let Some(file) = &options.canvas_picture {
        return canvas_camera::try_out(file, options.canvas_width.unwrap_or(900));
    }
    // A window already open takes this start (CEF's program asked earlier).
    if !single_start::claim() {
        return;
    }
    if let Err(why) = sharp {
        app_log::warn(&why);
    }

    // WebView2 is a child window. With GPUI's DirectComposition on, the window's
    // own drawing covers it. Read by GPUI when it creates its renderer.
    #[cfg(target_os = "windows")]
    std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "true");

    gpui_kit::application()
        .with_assets(aurora_ui::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            command::bind_keys(cx);
            aurora_editor::init(cx);
            aurora_browser::surface::init(cx);
            look::load(cx, options.light);
            // Mini has a window of its own and never keeps the program running.
            let big = std::rc::Rc::new(std::cell::Cell::new(None));
            let main = big.clone();
            cx.on_window_closed(move |cx, _| {
                let windows = cx.windows();
                if main.get().map_or(windows.is_empty(), |main| !windows.contains(&main)) {
                    cx.quit();
                }
            })
            .detach();

            // Where it was last time, from the start: it appears there.
            let saved = if options.sample {
                None
            } else {
                placement::load()
            };
            let at = saved.and_then(|saved| placement::start_bounds(saved, cx));
            let window_options = WindowOptions {
                display_id: at.map(|(display, _)| display),
                window_bounds: Some(match at {
                    Some((_, bounds)) => WindowBounds::Windowed(bounds),
                    None => WindowBounds::centered(
                        None,
                        size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT),
                        cx,
                    ),
                }),
                window_min_size: Some(size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT)),
                focus: !options.no_focus,
                titlebar: Some(TitlebarOptions {
                    title: None,
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                ..Default::default()
            };
            let take_focus = !options.no_focus;
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                big.set(Some(window.window_handle()));
                // Exactly, and maximised if it was.
                if let Some(saved) = saved {
                    placement::apply(saved, take_focus, window);
                    // The window is still being made, so the size Windows just
                    // reported reached nobody: take it now, or the content is
                    // laid out for the size asked for, wider than the window.
                    window.bounds_changed(cx);
                }
                look::follow(window, cx);
                single_start::announce(window);
                cx.new(|cx| shell::Shell::new(options, started, window, cx))
            })
            .detach_and_log_err(cx);
            if take_focus {
                cx.activate(true);
            }
        });
}

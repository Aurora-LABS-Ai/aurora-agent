//! The settings page with a made-up engine. Nothing real is read or saved.
//!
//! `cargo run --example settings -- [--light] [--compact | --roomy]`
//! `--page preferences|agent|look|… --tab NAME` opens there.
//! `--query TEXT` opens searching. `--scroll N` shows the page N down.
//! `--fail` refuses every save and makes one change, to see the failure.
//! `--width N` sets the window's width, `--folder DIR` loads and saves the look.
//! `--away` opens off screen without taking the keyboard, for captures.

mod support;

use aurora_settings::{PageId, SettingsPage};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|at| args.get(at + 1))
            .cloned()
    };
    let settings = theme::Settings {
        mode: if has("--light") {
            theme::Mode::Light
        } else {
            theme::Mode::Dark
        },
        spacing: if has("--compact") {
            theme::Density::Compact
        } else if has("--roomy") {
            theme::Density::Roomy
        } else {
            theme::Density::Normal
        },
        ..theme::Settings::default()
    };
    let away = has("--away");
    let quiet = has("--quiet") || away || std::env::var_os("AURORA_SHOT").is_some();
    let folder = value("--folder").map(std::path::PathBuf::from);
    let settings = match &folder {
        Some(folder) => theme::Settings::load(folder),
        None => settings,
    };
    let query = value("--query");
    let page = value("--page").and_then(|key| PageId::from_key(&key));
    let tab = value("--tab");
    let scroll: f32 = value("--scroll").and_then(|n| n.parse().ok()).unwrap_or(0.0);
    let width: Pixels = value("--width")
        .and_then(|n| n.parse::<f32>().ok())
        .map(Pixels::from)
        .unwrap_or(theme::WINDOW_MIN_WIDTH * 1.25);
    let failing = has("--fail");
    let (has_overfull, has_empty, has_locked) = (has("--overfull"), has("--empty"), has("--locked"));

    gpui_kit::application()
        .with_assets(ui::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply(cx, &settings);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let window_size = size(width, theme::WINDOW_HEIGHT);
            let options = WindowOptions {
                // Opened without taking the keyboard from whoever is at this PC.
                focus: !quiet,
                window_bounds: Some(if away {
                    WindowBounds::Windowed(Bounds::new(
                        point(theme::WINDOW_WIDTH * -4.0, theme::WINDOW_HEIGHT * 0.0),
                        window_size,
                    ))
                } else {
                    WindowBounds::centered(None, window_size, cx)
                }),
                titlebar: Some(TitlebarOptions {
                    title: Some("Aurora settings".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let (query, tab) = (query.clone(), tab.clone());
            let folder = folder.clone();
            let (overfull, empty, locked) = (has_overfull, has_empty, has_locked);
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                let host = support::engine(failing);
                support::extremes::plain(&host);
                if overfull {
                    support::extremes::overfull(&host);
                }
                if empty {
                    support::extremes::empty(&host);
                }
                let view = cx.new(|cx| SettingsPage::new(host, folder.clone(), window, cx));
                view.update(cx, |view, cx| {
                    view.set_workspace((!empty).then(|| "C:\\work\\piano-roll".into()), cx);
                    if locked {
                        view.set_look_only(Some("Close the other Aurora to change settings here.".into()), cx);
                    }
                    if let Some(page) = page {
                        view.open(page, window, cx);
                    }
                    if let Some(tab) = &tab {
                        if tab == "year" {
                            view.demonstrate_year("Swift 1", cx);
                        } else {
                            view.show_tab(tab, cx);
                        }
                    }
                    if let Some(query) = &query {
                        view.set_query(query, window, cx);
                    }
                    view.demonstrate(failing, scroll, window, cx);
                });
                view
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the settings example did not open: {error:#}");
                }
            })
            .detach();
            if !quiet {
                cx.activate(true);
            }
        });
}

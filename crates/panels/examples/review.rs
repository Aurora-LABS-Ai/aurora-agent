//! The Review tab with a made-up saved chat, in an off-focus window.
//! `--light` and `--narrow` as they say.
use std::sync::Arc;

use aurora_host::FakeHost;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Root;
use gpui_kit::*;
use serde_json::{json, Value};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let (light, narrow) = (has("--light"), has("--narrow"));
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let width = if narrow { theme::RAIL_MAX_WIDTH * 1.3 } else { theme::COLUMN_WIDTH };
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(None, size(width, theme::WINDOW_MIN_HEIGHT), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some("Aurora panels — review example".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let host = Arc::new(FakeHost::new());
            let old = "fn main() {\n    let name = \"made-up\";\n    let count = 1;\n    run(name);\n    done();\n}\n";
            let new = "fn main() {\n    let name = \"a much longer made-up name that has to wrap in its column\";\n    let count = 2;\n    let extra = true;\n    run(name, count);\n}\n";
            host.answer(
                "thread_load",
                json!({"messages": [
                    {"role": "user", "content": "go"},
                    {"role": "assistant", "tool_calls": [{"id": "1", "name": "file_edit",
                        "arguments": json!({"path": "src/main.rs"}).to_string(),
                        "result": json!({"path": "src/main.rs", "oldContent": old, "newContent": new}).to_string()}]},
                ]}),
            )
            .answer("client_prefs_get", json!({"values": {}}))
            .answer("client_prefs_save", Value::Null);
            let dock = cx.new(|cx| {
                Dock::new(host, Registry::default().with_agents("chat"), Surface::Build, cx)
            });
            dock.update(cx, |d, cx| {
                d.open(Tab::panel(Kind::Review), window, cx);
            });
            cx.new(|cx| Root::new(dock, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("Could not open the review example: {error:#}");
                let _ = cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

//! A sent message with its pencil, and being changed, for a picture.
//!
//! `cargo run --example edit`

use aurora_chat_model::{Item, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

fn main() {
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let light = std::env::args().any(|a| a == "--light");
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        // `--his`: Arial with outlines on, the look Alvan uses.
        if std::env::args().any(|a| a == "--his") {
            let mut settings = theme::get(cx).settings.clone();
            settings.ui_font = "Arial".into(); // theme-exempt: his own look, for pictures
            settings.outlines = true;
            theme::apply(cx, &settings);
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(
                    if std::env::args().any(|a| a == "--narrow") {
                        theme::WINDOW_WIDTH * theme::DOCK_MIN_SHARE
                    } else {
                        if std::env::args().any(|a| a == "--wide") {
                            theme::WINDOW_WIDTH * 1.25
                        } else {
                            theme::WINDOW_MIN_WIDTH
                        }
                    },
                    theme::WINDOW_MIN_HEIGHT,
                ),
                cx,
            )),
            focus: std::env::var_os("AURORA_SHOT").is_none(),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            view.update(cx, |view, cx| {
                view.offer_edit(true, cx);
                view.show(
                    Transcript {
                        chat_id: "edit".into(),
                        title: "Edit".into(),
                        items: vec![
                            Item::User {
                                id: "u".into(),
                                text: "How does a turn reach the model?".into(),
                                started_at: Some(1),
                                ended_at: None,
                                pictures: Vec::new(),
                            },
                            Item::Assistant {
                                id: "r".into(),
                                markdown: "Through the engine, which builds the prompt first.".into(),
                            },
                        ],
                    },
                    cx,
                );
                view.retrying(1, 6, "http 503 from the provider", cx);
            });
            view
        });
        cx.spawn(async move |_| {
            if let Err(error) = opened.await {
                eprintln!("the window did not open: {error:#}");
            }
        })
        .detach();
    });
}

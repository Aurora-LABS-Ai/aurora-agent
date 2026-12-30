//! A checklist and a timeline, to see the order of title and caption.
//!
//! `cargo run --example fences -- [--light] [--his]`

use aurora_chat_model::{Item, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

const REPLY: &str = "```aurora-checklist\nReadiness\ndone | Compare All tab | Pill seen\ndoing | Tree folding | This reply\ntodo | Docked chat layout | Narrow the chat\n```\n\n```aurora-timeline\nHow the warnings changed\nBuild 1 | One catch-all warning | Blamed status words for every fault\nFix 1b | Each fault named | Too many fields, unknown status\n```";

fn main() {
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let light = std::env::args().any(|a| a == "--light");
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        if std::env::args().any(|a| a == "--his") {
            let mut settings = theme::get(cx).settings.clone();
            settings.ui_font = "Arial".into(); // theme-exempt: his own look, for pictures
            settings.outlines = true;
            theme::apply(cx, &settings);
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT),
                cx,
            )),
            focus: std::env::var_os("AURORA_SHOT").is_none(),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: "f".into(),
                        title: "Fences".into(),
                        items: vec![Item::Assistant { id: "r".into(), markdown: REPLY.into() }],
                    },
                    cx,
                )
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

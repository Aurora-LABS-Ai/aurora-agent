//! The pinned question, for filming: a question, then a reply that grows the
//! way a reply arrives, with a layout block in it. Made-up data.
//!
//! `cargo run --example pinned -- [--light]`

use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

const GATES: &str = "```aurora-ui\nroot = Page(\"How a turn reaches the model\", [gates])\ngates = Diagram(\"Gates\", [Column(\"Window\", [Node(\"Composer\", \"composer\")]), Column(\"Engine\", [Node(\"turn_build\", \"prompt and tools\", tone: \"warn\")]), Column(\"Provider\", [Node(\"Adapter\", \"SSE\")])])\n```";

fn reply(paragraphs: usize) -> Item {
    let mut parts: Vec<String> = (1..=paragraphs)
        .map(|n| format!("Step {n}. The turn goes through the engine, which builds the prompt and the tool list before the model sees any of it."))
        .collect();
    if paragraphs > 3 {
        parts.insert(3, "| Gate | What it adds | Where |\n|---|---|---|\n| Window | the words and pictures | `composer` |\n| Engine | prompt and tool list | `turn_build` |\n| Provider | the wire format | `adapter` |".to_string());
        parts.insert(4, "```rust\nfn build(turn: &Turn) -> Request {\n    Request::new(turn.prompt(), turn.tools())\n}\n```".to_string());
    }
    if paragraphs > 6 {
        parts.insert(8, GATES.to_string());
    }
    Item::Assistant {
        id: "r".into(),
        markdown: parts.join("\n\n"),
    }
}

fn main() {
    let light = std::env::args().any(|a| a == "--light");
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        // `--his`: Arial with outlines on, the look Alvan uses.
        if std::env::args().any(|a| a == "--his") {
            let mut settings = theme::get(cx).settings.clone();
            settings.ui_font = "Arial".into(); // theme-exempt: his own look, for pictures
            settings.outlines = true;
            theme::apply(cx, &settings);
        }
        let quiet = std::env::var_os("AURORA_SHOT").is_some();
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
            focus: !quiet,
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            let chat = || "pinned".to_string();
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: chat(),
                        title: "Pinned".into(),
                        items: vec![Item::User {
                            id: "u".into(),
                            text: if std::env::args().any(|a| a == "--short") {
                                "@.knowledge\\POINT-ME.md first test is reply layout".into()
                            } else {
                                "How does a turn reach the model, and what does the engine add on the way there?".into()
                            },
                            started_at: Some(1),
                            ended_at: None,
                            pictures: Vec::new(),
                        }],
                    },
                    cx,
                );
                view.apply(
                    &ChatEvent::TurnStarted { chat_id: chat(), turn_id: "t".into(), started_at: 1 },
                    cx,
                );
            });
            let live = view.clone();
            cx.spawn(async move |cx| {
                let executor = cx.background_executor().clone();
                let wait = |ms| executor.timer(Duration::from_millis(ms)); // theme-exempt: the example's pace
                wait(3000).await;
                for paragraphs in 1..=24 {
                    live.update(cx, |view, cx| {
                        view.apply(&ChatEvent::ItemUpsert { chat_id: chat(), item: reply(paragraphs) }, cx)
                    });
                    wait(150).await;
                }
                wait(2500).await;
                live.update(cx, |view, cx| {
                    view.apply(&ChatEvent::TurnFinished { chat_id: chat(), turn_id: "t".into() }, cx)
                });
            })
            .detach();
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

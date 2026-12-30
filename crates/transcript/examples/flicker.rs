//! A running turn, for filming the pinned question: a question, thirty steps one
//! by one, then a thought streamed for a long while. Made-up data.
//!
//! `cargo run --example flicker`; with `AURORA_SHOT` set it takes no focus.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

fn step(n: usize) -> Item {
    Item::Tool {
        id: format!("s{n}"),
        name: "file_read".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: "file_read".into(),
            args: format!("{{\"path\": \"src/module_{n}.rs\"}}").into(),
            args_complete: true,
            result: Some("one line".into()),
            ..ToolCall::default()
        }),
    }
}

fn main() {
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
        // `--compact`: the spacing Alvan uses.
        if std::env::args().any(|a| a == "--compact") {
            let mut settings = theme::get(cx).settings.clone();
            settings.spacing = theme::Density::Compact;
            theme::apply(cx, &settings);
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        let quiet = std::env::var_os("AURORA_SHOT").is_some();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT),
                cx,
            )),
            focus: !quiet,
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            let chat = || "flicker".to_string();
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: chat(),
                        title: "Flicker".into(),
                        items: vec![Item::User {
                            id: "u".into(),
                            text: "Why does the window feel light?".into(),
                            started_at: Some(1),
                            ended_at: None,
                            pictures: Vec::new(),
                        }],
                    },
                    cx,
                );
            });
            let live = view.clone();
            cx.spawn(async move |cx| {
                let executor = cx.background_executor().clone();
                let wait = |ms| executor.timer(Duration::from_millis(ms)); // theme-exempt: the example's pace
                let send = |cx: &mut AsyncApp, event: ChatEvent| {
                    live.update(cx, |view, cx| view.apply(&event, cx));
                };
                wait(2000).await;
                send(cx, ChatEvent::TurnStarted { chat_id: chat(), turn_id: "t".into(), started_at: now });
                // `--long`: a reply already longer than the view, so the question
                // is far above and a scroll up brings the pinned copy, not it.
                if std::env::args().any(|a| a == "--long") {
                    let markdown = (0..40)
                        .map(|n| format!("Paragraph {n} of a long answer that goes on for a while."))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    send(cx, ChatEvent::ItemUpsert { chat_id: chat(), item: Item::Assistant { id: "r".into(), markdown } });
                }
                for n in 0..30 {
                    send(cx, ChatEvent::ItemUpsert { chat_id: chat(), item: step(n) });
                    wait(100).await;
                }
                let thought = Item::Thinking {
                    id: "th".into(),
                    text: "Looking".into(),
                    started_at: Some(2),
                    duration_ms: None,
                };
                send(cx, ChatEvent::ItemUpsert { chat_id: chat(), item: thought });
                for _ in 0..350 {
                    let delta = ChatEvent::TextDelta {
                        chat_id: chat(),
                        item_id: "th".into(),
                        text: " and more words about the window".into(),
                    };
                    send(cx, delta);
                    wait(40).await;
                }
                send(cx, ChatEvent::TurnFinished { chat_id: chat(), turn_id: "t".into() });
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

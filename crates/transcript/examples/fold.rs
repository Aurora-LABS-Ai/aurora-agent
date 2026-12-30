//! A turn's card for filming: steps arrive with a short line between them,
//! then the answer, then the turn ends. Made-up data.
//!
//! `cargo run --example fold`

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

const LINES: [&str; 4] = [
    "Reading the entry point.",
    "Searching for callers.",
    "Checking the build output.",
    "Looking at the notes.",
];

fn call(n: usize, status: ToolStatus) -> Item {
    Item::Tool {
        id: format!("c{n}"),
        name: "Read".into(),
        summary: format!("src/part_{n}.rs"),
        status: status.clone(),
        call: Arc::new(ToolCall {
            tool: "file_read".into(),
            args: format!(r#"{{"path":"src/part_{n}.rs"}}"#).into(),
            args_complete: true,
            result: (status == ToolStatus::Done).then(|| "1\n2\n3".into()),
            ..ToolCall::default()
        }),
    }
}

fn main() {
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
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
            let chat = || "fold".to_string();
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: chat(),
                        title: "Fold".into(),
                        items: vec![Item::User {
                            id: "u".into(),
                            text: "long work please".into(),
                            started_at: Some(1),
                            ended_at: None,
                            pictures: Vec::new(),
                        }],
                    },
                    cx,
                );
                view.apply(&ChatEvent::TurnStarted { chat_id: chat(), turn_id: "t".into(), started_at: 1 }, cx);
            });
            let live = view.clone();
            cx.spawn(async move |cx| {
                let executor = cx.background_executor().clone();
                let wait = |ms| executor.timer(Duration::from_millis(ms)); // theme-exempt: the example's pace
                let send = |cx: &mut AsyncApp, event: ChatEvent| {
                    live.update(cx, |view, cx| view.apply(&event, cx));
                };
                let upsert = |item| ChatEvent::ItemUpsert { chat_id: chat(), item };
                wait(3000).await;
                for n in 0..16 {
                    let line = LINES[n % LINES.len()];
                    for cut in [line.len() / 2, line.len()] {
                        send(cx, upsert(Item::Assistant { id: format!("s{n}"), markdown: line[..cut].into() }));
                        wait(90).await;
                    }
                    wait(160).await;
                    send(cx, upsert(call(n, ToolStatus::Running)));
                    wait(220).await;
                    send(cx, upsert(call(n, ToolStatus::Done)));
                    wait(160).await;
                }
                send(cx, upsert(Item::Assistant {
                    id: "answer".into(),
                    markdown: "Done. This is a made-up reply with a short list:\n\n- one\n- two\n\nAnd a last line under it.".into(),
                }));
                wait(1500).await;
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

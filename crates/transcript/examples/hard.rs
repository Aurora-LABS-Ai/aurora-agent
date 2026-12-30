//! The chat's hard cases in Alvan's look: a long unbroken word, a long code
//! line, a wide table, a failed reply. All made up.
//!
//! `cargo run --example hard -- [--light] [--width N]`

use std::sync::Arc;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

const REPLY: &str = "The path is `src-tauri/src/agent_runtime/conversation/context_injection_with_a_very_long_name_that_has_no_break_in_it_at_all.rs` and https://example.test/a/very/long/address/that/goes/on/and/on/and/on/without/any/space/to/break/at?query=abcdefghijklmnopqrstuvwxyz0123456789.\n\nAveryveryveryveryveryveryveryveryveryveryveryveryveryveryveryveryveryveryveryveryverylongwordwithnobreaksatall here.\n\n```rust\nfn inject_reminder(request: &mut Request, turns_since_update: usize, limit: usize) -> Result<Option<Reminder>, InjectionError> { Ok(None) }\n```\n\n| File | What it does | Lines | Last changed | Owner |\n|---|---|---:|---|---|\n| context_injection.rs | What Aurora adds beyond the transcript and where it goes | 412 | yesterday | runtime |\n| compaction.rs | Context accounting and the handoff note | 988 | last week | runtime |";

fn items() -> Vec<Item> {
    vec![
        Item::User {
            id: "u".into(),
            text: "Where is the reminder added, and what is in that folder? Averyveryveryveryveryveryveryveryveryveryveryveryveryveryveryveryveryverylongwordtoo".into(),
            started_at: Some(1),
            ended_at: Some(95_000),
            pictures: Vec::new(),
        },
        Item::Tool {
            id: "c".into(),
            name: "Run".into(),
            summary: String::new(),
            status: ToolStatus::Failed,
            call: Arc::new(ToolCall {
                tool: "shell_execute".into(),
                args: r#"{"command":"cargo test --lib conversation -- --nocapture --test-threads=1 --a-very-long-flag-name=with_a_very_long_value_and_no_spaces"}"#.into(),
                args_complete: true,
                result: Some(r#"{"exitCode":101,"stdout":"","stderr":"error: test failed"}"#.into()),
                ..ToolCall::default()
            }),
        },
        Item::Assistant { id: "r".into(), markdown: REPLY.into() },
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let light = args.iter().any(|a| a == "--light");
    let width = args
        .iter()
        .position(|a| a == "--width")
        .and_then(|at| args.get(at + 1)?.parse().ok())
        .map_or(theme::WINDOW_MIN_WIDTH, px);
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        let mut settings = theme::get(cx).settings.clone();
        settings.ui_font = "Arial".into(); // theme-exempt: Alvan's own look, for pictures
        settings.outlines = true;
        theme::apply(cx, &settings);
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(
                None,
                size(width, theme::WINDOW_MIN_HEIGHT * 1.7),
                cx,
            )),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            view.update(cx, |view, cx| {
                view.offer_retry(true, cx);
                view.show(Transcript { chat_id: "h".into(), title: "Hard".into(), items: items() }, cx);
                view.apply(
                    &ChatEvent::TurnFailed {
                        chat_id: "h".into(),
                        turn_id: "t".into(),
                        error: "The provider refused the request: 400 invalid_request_error, the message at position 3 has a tool result without its call. request_id=req_011CVeryLongIdentifierWithoutAnyBreakAtAll0123456789".into(),
                    },
                    cx,
                );
                view.toggle_newest_card(cx);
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

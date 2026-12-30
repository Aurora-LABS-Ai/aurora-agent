//! The transcript as a sub-agent's tab at the side panel's narrowest width,
//! with long paths, a long code line and a table, to see nothing is cut off.
//!
//! `cargo run --example narrow -- [--light]`

use std::sync::Arc;

use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;
use serde_json::json;

fn call(id: &str, tool: &str, args: serde_json::Value, result: serde_json::Value) -> Item {
    Item::Tool {
        id: id.into(),
        name: tool.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: tool.into(),
            args: args.to_string().into(),
            args_complete: true,
            result: Some(result.to_string().into()),
            ..ToolCall::default()
        }),
    }
}

fn items() -> Vec<Item> {
    vec![
        Item::User {
            id: "u".into(),
            text: "Read src-tauri/src/agent_runtime/conversation/context_injection.rs and report back.".into(),
            started_at: Some(1),
            ended_at: Some(95_000),
            pictures: Vec::new(),
        },
        call("a", "file_read", json!({"path": "src-tauri/src/agent_runtime/conversation/context_injection.rs"}), json!({})),
        call("b", "shell_execute", json!({"command": "cargo test --lib conversation -- --nocapture --test-threads=1"}),
            json!({"exitCode": 0, "stdout": "ok"})),
        call("c", "submit_report", json!({"summary": "Found the reminder"}), json!({"ok": true})),
        Item::Assistant {
            id: "r".into(),
            markdown: "The reminder is added in `context_injection.rs`.\n\n```rust\nif turns_since_update >= REMINDER_AFTER_TURNS { inject_reminder(&mut request); }\n```\n\n| File | Lines |\n|---|---|\n| context_injection.rs | 412 |\n| compaction.rs | 988 |".into(),
        },
    ]
}

fn main() {
    let light = std::env::args().any(|a| a == "--light");
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        let quiet = std::env::var_os("AURORA_SHOT").is_some();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT + theme::WINDOW_MIN_HEIGHT / 2.0),
                cx,
            )),
            focus: !quiet,
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            view.update(cx, |view, cx| {
                view.label_user("Parent agent", cx);
                view.show(Transcript { chat_id: "n".into(), title: "Agent".into(), items: items() }, cx);
                view.toggle_newest_card(cx);
            });
            cx.new(|_| Narrow(view))
        });
        cx.spawn(async move |_| {
            if let Err(error) = opened.await {
                eprintln!("the window did not open: {error:#}");
            }
        })
        .detach();
    });
}

struct Narrow(Entity<TranscriptView>);

impl Render for Narrow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        // The dock's narrowest share of a window as wide as the app's default.
        let narrowest = theme::WINDOW_WIDTH * theme::DOCK_MIN_SHARE;
        div()
            .size_full()
            .flex()
            .bg(t.color.rail)
            .child(div().w(narrowest).h_full().flex().flex_col().child(self.0.clone()))
    }
}

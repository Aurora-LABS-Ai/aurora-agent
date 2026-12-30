//! Each kind of opened result with made-up data, to look at.
//!
//! `cargo run --example result_views -- [--kind shell|long|edit|read|grep|tasks|web|plain|failed|pictures|picture-full|chapters] [--light]`

use std::sync::Arc;

use aurora_chat_model::{ChatEvent, Item, Picture, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;
use serde_json::json;

fn call(kind: &str) -> (&'static str, serde_json::Value, serde_json::Value) {
    match kind {
        // A command that writes a whole script first.
        "long" => {
            let body: String = (1..=110)
                .map(|n| format!("    songs[{n}] = measure(path, kick={n}, bass=True)\n"))
                .collect();
            let command = format!("cat > \"$TEMP/look.py\" <<'EOF'\nimport json, sys\n\ndef song(path):\n{body}EOF\npython \"$TEMP/look.py\"");
            let result = json!({"command": command, "exitCode": 0,
                "stdout": "99 songs 0 failed []\nsongs with kick 99 with bass 92\nreal 0m10.703s"});
            ("shell_execute", json!({"command": command}), result)
        }
        "edit" => (
            "file_edit",
            json!({"edits": [{
                "path": "src/agent_runtime/conversation/mod.rs",
                "old_string": "pub async fn run_turn(&self) {\n    let turn = self.begin().await;\n    while let Some(event) = turn.next().await {\n        self.send(event);\n    }\n}\n",
                "new_string": "pub async fn run_turn(&self) -> Result<TurnId> {\n    let turn = self.begin().await?;\n    while let Some(event) = turn.next().await {\n        self.send(event).await?;\n    }\n    Ok(turn.id)\n}\n",
            }]}),
            json!({"success": true}),
        ),
        "read" => (
            "file_read",
            json!({"path": "src/lib.rs"}),
            json!({"files": [{"path": "src/lib.rs", "lines": 4,
                "content": "//! The transcript.\nmod chat;\nmod view;\npub use view::TranscriptView;\n"}]}),
        ),
        "grep" => (
            "grep",
            json!({"pattern": "run_turn"}),
            json!({"truncated": true, "matches": [
                {"file": "src/conversation/mod.rs", "lineNumber": 412, "content": "pub async fn run_turn("},
                {"file": "src/conversation/mod.rs", "lineNumber": 590, "content": "    self.run_turn(chat).await"},
                {"file": "src/host/engine_turn.rs", "lineNumber": 88, "content": "        .run_turn(request)"},
            ]}),
        ),
        "tasks" => (
            "TaskUpdate",
            json!({}),
            json!({"items": [
                {"content": "Read the turn loop", "status": "completed"},
                {"content": "Keep the order when a tool is slow", "status": "in_progress"},
                {"content": "Run the three tests", "status": "pending"},
                {"content": "Add a setting", "status": "cancelled"},
            ]}),
        ),
        "web" => (
            "auroro_websearch",
            json!({"query": "gpui list follow tail"}),
            json!({"action": "search", "success": true, "search": {
                "query": "gpui list follow tail", "engine": "duckduckgo", "count": 2, "results": [
                {"rank": 1, "title": "List elements in GPUI", "url": "https://example.com/gpui/list",
                 "displayUrl": "example.com/gpui/list",
                 "snippet": "A virtualised list that can follow its end while items grow."},
                {"rank": 2, "title": "Scrolling in Rust interfaces", "url": "https://example.com/scrolling",
                 "snippet": "How a scroll position is kept while content arrives."},
            ]}}),
        ),
        "plain" => (
            "mcp_docs_lookup",
            json!({"name": "ListState"}),
            json!({"name": "ListState", "found": true, "methods": ["scroll_to", "reset"]}),
        ),
        "failed" => (
            "file_edit",
            json!({"edits": [{"path": "a.rs", "old_string": "x", "new_string": "y"}]}),
            json!(null),
        ),
        _ => (
            "shell_execute",
            json!({"command": "cargo test --lib conversation -- --nocapture"}),
            json!({"command": "cargo test --lib conversation -- --nocapture", "exitCode": 101,
                "stdout": "running 3 tests\ntest order::keeps ... \u{1b}[32mok\u{1b}[0m\ntest order::slow_tool ... \u{1b}[31;1mFAILED\u{1b}[0m\n\n\u{1b}[33mwarning\u{1b}[0m: unused variable `turn`",
                "stderr": "error: test failed"}),
        ),
    }
}

/// A message long enough to be cut at six lines.
fn long_message() -> Transcript {
    let text = (1..=14)
        .map(|n| format!("Point {n}: keep the order of the results when a tool is slow."))
        .collect::<Vec<_>>()
        .join("\n");
    Transcript {
        chat_id: "views".into(),
        title: "A turn".into(),
        items: vec![Item::User {
            id: "u".into(),
            text,
            started_at: Some(1),
            ended_at: None,
            pictures: Vec::new(),
        }],
    }
}

/// Two chapters of steps; click a heading to fold it.
fn chapters() -> Transcript {
    let step = |id: &str, tool: &str, args: &str| Item::Tool {
        id: id.into(),
        name: tool.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: tool.into(),
            args: args.into(),
            args_complete: true,
            result: Some("ok".into()),
            ..ToolCall::default()
        }),
    };
    Transcript {
        chat_id: "views".into(),
        title: "Chapters".into(),
        items: vec![
            step("c1", "chapter", r#"{"title":"Reading the turn loop"}"#),
            step("a", "file_read", r#"{"path":"mod.rs"}"#),
            step("b", "grep", r#"{"pattern":"run_turn"}"#),
            step("c2", "chapter", r#"{"title":"Keeping the order"}"#),
            step("d", "file_edit", r#"{"path":"mod.rs"}"#),
        ],
    }
}

/// A message with two pictures, one of them no longer saved.
fn pictures() -> Transcript {
    let icon: Arc<[u8]> = include_bytes!("../../../assets/aurora.png").to_vec().into();
    let picture = |data: Arc<[u8]>, side| Picture {
        media_type: "image/png".into(),
        width: side,
        height: side,
        data,
    };
    Transcript {
        chat_id: "views".into(),
        title: "Pictures".into(),
        items: vec![Item::User {
            id: "u".into(),
            text: "What is different between these two?".into(),
            started_at: Some(1),
            ended_at: Some(2),
            pictures: vec![picture(icon, 256), picture(Arc::from([]), 0)],
        }],
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kind = args
        .iter()
        .position(|a| a == "--kind")
        .and_then(|at| args.get(at + 1))
        .cloned()
        .unwrap_or_default();
    let light = args.iter().any(|a| a == "--light");
    gpui_kit::application()
        .with_assets(aurora_ui::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let appearance = if light {
                theme::Appearance::Light
            } else {
                theme::Appearance::Dark
            };
            theme::init(cx, appearance);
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
            let (tool, input, result) = call(&kind);
            let failed = kind == "failed";
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                let view = cx.new(|cx| TranscriptView::new(window, cx));
                if kind == "turn" {
                    view.update(cx, |view, cx| {
                        view.offer_retry(true, cx);
                        view.show(long_message(), cx);
                        let chat = || "views".to_string();
                        view.apply(&ChatEvent::TurnStarted { chat_id: chat(), turn_id: "t".into(), started_at: 1 }, cx);
                        view.apply(&ChatEvent::TurnFailed { chat_id: chat(), turn_id: "t".into(), error: "529 overloaded_error: the provider is busy, try again in a moment.".into() }, cx);
                    });
                    return view;
                }
                if kind == "picture-full" {
                    view.update(cx, |view, cx| view.show(pictures(), cx));
                    let icon = include_bytes!("../../../assets/aurora.png").to_vec();
                    let picture = Arc::new(Image::from_bytes(ImageFormat::Png, icon));
                    window.defer(cx, move |window, cx| aurora_ui::show_picture(window, cx, picture));
                    return view;
                }
                if kind == "chapters" {
                    view.update(cx, |view, cx| {
                        view.show(chapters(), cx);
                        view.toggle_newest_card(cx);
                    });
                    return view;
                }
                if kind == "pictures" {
                    view.update(cx, |view, cx| view.show(pictures(), cx));
                    return view;
                }
                view.update(cx, |view, cx| {
                    let item = Item::Tool {
                        id: "c".into(),
                        name: tool.into(),
                        summary: String::new(),
                        status: if failed {
                            ToolStatus::Failed
                        } else {
                            ToolStatus::Done
                        },
                        call: Arc::new(ToolCall {
                            tool: tool.into(),
                            args: input.to_string().into(),
                            args_complete: true,
                            result: (!failed).then(|| result.to_string().into()),
                            error: failed.then(|| {
                                "old_string was not found in a.rs. Read the file again.".into()
                            }),
                            ..ToolCall::default()
                        }),
                    };
                    view.show(
                        Transcript {
                            chat_id: "views".into(),
                            title: "Result views".into(),
                            items: if kind == "long" {
                                let said = |id: &str, text: &str, ended_at| Item::User {
                                    id: id.into(),
                                    text: text.into(),
                                    started_at: Some(1),
                                    ended_at,
                                    pictures: Vec::new(),
                                };
                                vec![
                                    said("u", "Measure the kick and the bass of every song.", Some(2)),
                                    item,
                                    said("m", "please complete it soon", None),
                                ]
                            } else {
                                vec![item]
                            },
                        },
                        cx,
                    );
                    view.toggle_newest_card(cx);
                    view.toggle_step_by_id("c", cx);
                });
                view
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the window did not open: {error:#}");
                }
            })
            .detach();
            if !quiet {
                cx.activate(true);
            }
        });
}

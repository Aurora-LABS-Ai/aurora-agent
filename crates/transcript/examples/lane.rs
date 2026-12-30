//! MCP server lanes, a report, a notice and a summary marker inside an opened
//! work card, all made up.
//!
//! `cargo run --example lane -- [--light]`

use std::sync::Arc;

use aurora_chat_model::{EventKind, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::{McpServer, TranscriptView};
use gpui_kit::*;
use serde_json::{json, Value};

fn call(id: &str, tool: &str, args: Value, result: Option<Value>) -> Item {
    Item::Tool {
        id: id.into(),
        name: "MCP".into(),
        summary: String::new(),
        status: if result.is_some() { ToolStatus::Done } else { ToolStatus::Running },
        call: Arc::new(ToolCall {
            tool: tool.into(),
            args: args.to_string().into(),
            args_complete: true,
            result: result.map(|r| r.to_string().into()),
            started_ms: Some(1_000),
            ended_ms: Some(1_900),
            ..ToolCall::default()
        }),
    }
}

fn items() -> Vec<Item> {
    vec![
        Item::User {
            id: "u".into(),
            text: "Give the report role read access, then check the server.".into(),
            started_at: Some(1),
            ended_at: Some(95_000),
            pictures: Vec::new(),
        },
        call("a", "mcp_pg_pg_execute_sql", json!({"sql": "grant select on reports to reader"}),
            Some(json!({"ok": true, "command_tag": "GRANT", "execution_time_ms": 522}))),
        call("b", "mcp_pg_pg_list_tables", json!({"schema": "public"}), Some(json!(["reports", "users"]))),
        call("c", "mcp_box_ssh_execute", json!({"command": "systemctl is-active postgres"}),
            Some(json!({"exit_code": 0, "stdout": "active"}))),
        call("d", "mcp_gone_tool_do_thing", json!({}), Some(json!({"ok": true}))),
        call("t", "workspace_tree", json!({}), Some(json!({"tree": [{"name": "src", "type": "directory", "children": [
            {"name": "main.rs", "type": "file", "lineCount": 812},
            {"name": "auth", "type": "directory", "children": [{"name": "login.rs", "type": "file", "lineCount": 96}]},
            {"name": "target", "type": "directory", "artifact": true}]}], "note": "Build folders are named only."}))),
        event("r", EventKind::AgentReport, "scout", "<subagent_report agent=\"scout (agent_1)\" type=\"explore\" status=\"completed\" outcome=\"partial\">\nSub-agent \"Find the role\" completed after 1m 31s \u{00b7} 12 tool calls \u{00b7} 8421 tokens.\nOutcome: partial\nSummary: The reader role exists and has no grants on `reports`.\n\nReport:\nChecked the grants of every role.\nThe migration that should have added them was never run.\nNothing was changed.\n</subagent_report>"),
        event("n", EventKind::Notice, "The reply was cut off", "The reply was cut off at the model's output limit. Ask it to continue."),
        event("k", EventKind::Compaction, "Context summarised", "198k \u{2192} 64k tokens"),
    ]
}

fn event(id: &str, kind: EventKind, title: &str, text: &str) -> Item {
    Item::Event { id: id.into(), kind, title: title.into(), text: text.into() }
}

fn main() {
    let light = std::env::args().any(|a| a == "--light");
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
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT * 1.7),
                cx,
            )),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            view.update(cx, |view, cx| {
                let server = |id: &str, name: &str, remote: bool, tools: &[&str]| McpServer {
                    id: id.into(),
                    name: name.into(),
                    remote,
                    auto_approve: true,
                    tools: tools.iter().map(|t| t.to_string()).collect(),
                };
                view.set_mcp_servers(
                    vec![
                        server("pg", "postgres", false, &["pg_execute_sql", "pg_list_tables"]),
                        server("box", "build box", true, &["ssh_execute"]),
                    ],
                    cx,
                );
                view.show(Transcript { chat_id: "l".into(), title: "Lanes".into(), items: items() }, cx);
                view.toggle_newest_card(cx);
                if std::env::args().any(|a| a == "--tree") {
                    view.toggle_step_by_id("t", cx);
                }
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

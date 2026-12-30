//! A follow-up after a finished answer, for filming what the page does: the
//! message is sent, the engine takes it, a reply is written, a command runs, is
//! sent to the background, and one step is opened and closed. Made-up data.
//!
//! `cargo run --example follow_up [--cards] [--icons vernier|isometric]`; with
//! `AURORA_SHOT` set it takes no focus.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::{tell_runs, Options, RunState, TextPace, TranscriptView};
use gpui_kit::*;

const CHAT: &str = "follow";

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

fn user(id: &str, text: &str, ended: bool) -> Item {
    Item::User {
        id: id.into(),
        text: text.into(),
        started_at: Some(1),
        ended_at: ended.then_some(48_000),
        pictures: Vec::new(),
    }
}

fn words(id: &str, markdown: String) -> Item {
    Item::Assistant { id: id.into(), markdown }
}

fn answer() -> String {
    let mut text = String::from("The window draws every frame itself, so nothing waits for a web page.\n\n");
    for part in ["Layout", "Text", "Scrolling", "Colour", "Memory", "Start"] {
        text.push_str(&format!(
            "### {part}\n\nThis part keeps its own state and is laid out again only when it changes. \
             The rest of the window stays as it is.\n\n- one owner for each thing that moves\n- no work while nothing changes\n\n"
        ));
    }
    text
}

fn call(id: &str, tool: &str, args: &str, status: ToolStatus, result: Option<&str>, times: (i64, Option<i64>)) -> Item {
    Item::Tool {
        id: id.into(),
        name: tool.into(),
        summary: String::new(),
        status,
        call: Arc::new(ToolCall {
            tool: tool.into(),
            args: args.into(),
            args_complete: true,
            result: result.map(Into::into),
            started_ms: Some(times.0),
            ended_ms: times.1,
            ..ToolCall::default()
        }),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cards = args.iter().any(|a| a == "--cards");
    let icons = args.iter().position(|a| a == "--icons").and_then(|at| args.get(at + 1)).cloned();
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
        // The build server has Windows' animations switched off, and the theme
        // follows Windows.
        let mut settings = theme::get(cx).settings.clone();
        settings.reduce_motion = theme::ReduceMotion::Off;
        // The spacing Alvan uses.
        if std::env::args().any(|a| a == "--compact") {
            settings.spacing = theme::Density::Compact;
        }
        theme::apply(cx, &settings);
        aurora_ui::set_tool_icons(icons.as_deref().unwrap_or_default(), cx);
        let quiet = std::env::var_os("AURORA_SHOT").is_some();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_HEIGHT),
                cx,
            )),
            focus: !quiet,
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| {
                let mut view = TranscriptView::new(window, cx);
                let options = Options {
                    work_cards: cards,
                    sticky_user: true,
                    smooth_tools: true,
                    text_pace: TextPace::Eased,
                    ..Options::default()
                };
                view.set_options(options, cx);
                view.offer_background(true, cx);
                let items = vec![user("a", "Why does the window feel light?", true), words("ra", answer())];
                view.show(Transcript { chat_id: CHAT.into(), title: "Follow-up".into(), items }, cx);
                view
            });
            let live = view.clone();
            cx.spawn(async move |cx| {
                let executor = cx.background_executor().clone();
                let wait = |ms| executor.timer(Duration::from_millis(ms)); // theme-exempt: the example's pace
                let send = |cx: &mut AsyncApp, event: ChatEvent| {
                    live.update(cx, |view, cx| view.apply(&event, cx));
                };
                let put = |item| ChatEvent::ItemUpsert { chat_id: CHAT.into(), item };
                // Command rows, one of them open, and nothing that moves by itself.
                if std::env::args().any(|a| a == "--commands") {
                    let at = now() - 60_000;
                    let lines: String = (1..=40).map(|n| format!("26968f5 2026-12-13 commit number {n}\\n")).collect();
                    let result = format!(r#"{{"command":"git log -40 --date=short","stdout":"{lines}","exitCode":0,"shell":"bash"}}"#);
                    let run = |id: &str, command: &str, result: &str| {
                        let args = format!(r#"{{"command":"{command}","shell":"bash"}}"#);
                        call(id, "shell_execute", &args, ToolStatus::Done, Some(result), (at, Some(at + 2_000)))
                    };
                    // Edits of several files: the row names them.
                    let edit = |id: &str, paths: &[&str]| {
                        let files: Vec<String> = paths
                            .iter()
                            .map(|path| format!(r#"{{"path":"{path}","linesAdded":53,"linesRemoved":6}}"#))
                            .collect();
                        let result = format!(r#"{{"success":true,"files":[{}],"linesAdded":106,"linesRemoved":13}}"#, files.join(","));
                        call(id, "file_edit", r#"{"edits":[]}"#, ToolStatus::Done, Some(&result), (at, Some(at + 25_000)))
                    };
                    let items = vec![
                        user("a", "What did we do last?", true),
                        edit("e1", &["src/app/MainWindowBrowser.cpp", "src/ui/BrowserFilePress.h"]),
                        edit("e2", &["app/mod.rs", "ui/mod.rs", "src/main.tsx", "README.md", "a.py"]),
                        edit("e3", &["src/A_component_with_quite_a_long_name.tsx", "src/Another_component_with_a_long_name.tsx", "src/styles/the_whole_theme_of_it.css"]),
                        run("c1", "ls -la docs/tasks docs/app-screen", r#"{"command":"ls","stdout":"","exitCode":0}"#),
                        run("c2", "git log -40 --format='%h %ad %s' --date=short -- apps/quantumhub-web packages/shared docs/architecture", &result),
                        run("c3", "tail -n 150 .knowledge/knowledge.md", &result),
                        words("ra", "That is the history.".into()),
                    ];
                    let shown = Transcript { chat_id: CHAT.into(), title: "Commands".into(), items };
                    live.update(cx, |view, cx| view.show(shown, cx));
                    wait(1_000).await;
                    live.update(cx, |view, cx| view.toggle_step_by_id("c2", cx));
                    return;
                }
                let ask = "And what happens when I send a second message?";
                wait(1500).await;
                live.update(cx, |view, cx| view.ask(CHAT, ask.into(), Vec::new(), Vec::new(), cx));
                wait(700).await;
                send(cx, ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: "t".into(), started_at: now() });
                send(cx, put(user("b", ask, false)));
                wait(500).await;
                // In bursts, as a model sends it.
                let mut text = String::new();
                for (n, word) in "It goes to the top, and the answer is written into the room under it. The page stays \
                    still while you read. Only when the answer has filled the view does the page go on with it, line by \
                    line and without a step."
                    .split_inclusive(' ')
                    .enumerate()
                {
                    text.push_str(word);
                    if n % 4 == 3 {
                        send(cx, put(words("rb", text.clone())));
                        wait(90).await;
                    }
                }
                send(cx, put(words("rb", text)));
                wait(300).await;
                let read = now();
                let lines: String = (1..=40).map(|n| format!("line {n} of the file\n")).collect();
                let path = r#"{"path":"src/window/frame.rs"}"#;
                send(cx, put(call("f", "file_read", path, ToolStatus::Done, Some(&lines), (read - 1_400, Some(read)))));
                let command = r#"{"command":"pnpm dev"}"#;
                let began = now() - 12_000;
                send(cx, put(call("k", "shell_execute", command, ToolStatus::Running, None, (began, None))));
                wait(900).await;
                let moved = r#"{"success":true,"detached":true,"processId":"k","stdout":"ready on 5173"}"#;
                cx.update(|cx| tell_runs(HashMap::from([("k".to_string(), RunState::Running)]), cx));
                send(cx, put(call("k", "shell_execute", command, ToolStatus::Done, Some(moved), (began, Some(now())))));
                wait(700).await;
                live.update(cx, |view, cx| view.toggle_step_by_id("f", cx));
                wait(900).await;
                live.update(cx, |view, cx| view.toggle_step_by_id("f", cx));
                wait(700).await;
                let mut text = String::new();
                for n in 0..60 {
                    text.push_str(&format!("Line {n} of the rest of the answer, which goes on past the view.\n\n"));
                    send(cx, put(words("rc", text.clone())));
                    wait(70).await;
                }
                send(cx, put(user("b", ask, true)));
                send(cx, ChatEvent::TurnFinished { chat_id: CHAT.into(), turn_id: "t".into() });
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

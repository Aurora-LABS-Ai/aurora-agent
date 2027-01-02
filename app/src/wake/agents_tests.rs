//! The window's half of waking a chat with a sub-agent's report: which chat,
//! and when. The real window over the real engine, an empty Aurora, and a
//! made-up model that is a small server inside this test.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aurora_engine_link::EngineLink;
use aurora_host::Host as _;
use aurora_models::sample;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use crate::{command, options::Options, shell::Shell};

pub(crate) const MODEL: &str = "fake:fake-a";

fn reply(stream: &mut TcpStream, delta: Value, finish: &str) {
    let chunk = |delta: Value, finish: Value| {
        json!({
            "id": "x", "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
        })
    };
    let body = format!(
        "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        chunk(delta, Value::Null),
        chunk(json!({}), json!(finish))
    );
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn words(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        // With a picture the engine's own words are a part of their own.
        Value::Array(parts) => {
            parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

/// The parent asked to `spawn tag T` starts one agent; the agent answers after
/// a second and a half with `REPORT-T`.
fn answer(stream: &mut TcpStream, heard: &Heard) {
    let mut reader = BufReader::new(stream.try_clone().expect("stream"));
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("body");
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let said = |text: &str| json!({"role": "assistant", "content": text});
    let call = |name: &str, args: Value, id: &str| {
        json!({"role": "assistant", "tool_calls": [{"index": 0, "id": id, "type": "function",
            "function": {"name": name, "arguments": args.to_string()}}]})
    };
    let first = messages.iter().find(|m| m["role"] == "user").map(words).unwrap_or_default();
    let last = messages.iter().rposition(|m| m["role"] == "user" && !words(m).is_empty());
    let order = last.map(|at| words(&messages[at])).unwrap_or_default();
    let answered = last.is_some_and(|at| messages[at + 1..].iter().any(|m| m["role"] == "tool"));
    let tag = |text: &str| {
        text.split("tag ").nth(1).and_then(|t| t.split_whitespace().next()).unwrap_or("x").to_string()
    };
    if first.contains("child task") {
        if messages.iter().any(|m| m["role"] == "tool") {
            return reply(stream, said("Reported."), "stop");
        }
        std::thread::sleep(Duration::from_millis(1500));
        let report = json!({"outcome": "done", "summary": "Done.",
            "report": format!("REPORT-{}", tag(&first))});
        return reply(stream, call("submit_report", report, "r"), "tool_calls");
    }
    if order.starts_with("spawn ") && !answered {
        let tag = tag(&order);
        let args = json!({"description": "Say hello", "prompt": format!("child task tag {tag}")});
        return reply(stream, call("spawn_agent", args, &format!("s-{tag}")), "tool_calls");
    }
    if order.starts_with("ask me") && !answered {
        let args = json!({"questions": [{"prompt": "Which format?", "options": ["WAV", "MP3"]}]});
        return reply(stream, call("ask_question", args, "asked"), "tool_calls");
    }
    // `job NAME wake yes|no|unsaid`: a background command that ends in two
    // seconds, and what the agent asks about its ending.
    if let Some(rest) = order.strip_prefix("job ") {
        let mut parts = rest.split_whitespace();
        let (name, wake) = (parts.next().unwrap_or("x"), parts.nth(1).unwrap_or("unsaid"));
        let results: Vec<String> = messages[last.unwrap_or_default() + 1..]
            .iter()
            .filter(|m| m["role"] == "tool")
            .map(words)
            .collect();
        if results.is_empty() {
            let args = json!({"command": "Start-Sleep -Seconds 2", "name": name, "shell": "powershell"});
            return reply(stream, call("shell_spawn", args, &format!("j-{name}")), "tool_calls");
        }
        if results.len() == 1 && wake != "unsaid" {
            let id: String = results[0]
                .split("processId")
                .nth(1)
                .unwrap_or_default()
                .chars()
                .skip_while(|c| !c.is_ascii_alphanumeric())
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            let args = json!({"processId": id, "wake": wake == "yes"});
            return reply(stream, call("shell_notify", args, &format!("n-{name}")), "tool_calls");
        }
    }
    if order.contains("The background process") {
        heard.lock().expect("heard").push(order);
    }
    reply(stream, said("All right."), "stop");
}

/// What the model was told of background commands.
pub(crate) type Heard = Arc<Mutex<Vec<String>>>;

fn serve() -> (String, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    let heard = Heard::default();
    let kept = heard.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let heard = kept.clone();
            std::thread::spawn(move || answer(&mut stream, &heard));
        }
    });
    (url, heard)
}

pub(crate) fn told(heard: &Heard, name: &str) -> usize {
    let marker = format!("\"{name}\"");
    heard.lock().expect("heard").iter().filter(|h| h.contains(&marker)).count()
}

/// The engine reads the person's `~/.aurora/mcp.json` whatever data folder it
/// is given, and starts what is both enabled and auto-start.
fn no_server_would_start() {
    let home = std::env::var_os("USERPROFILE").expect("the home folder");
    let file = Path::new(&home).join(".aurora").join("mcp.json");
    let Ok(text) = std::fs::read_to_string(&file) else {
        assert!(!file.exists(), "mcp.json is there and cannot be read: not run");
        return;
    };
    let config: Value = serde_json::from_str(&text)
        .unwrap_or_else(|_| panic!("mcp.json is not readable as JSON: not run"));
    let starting = config["mcpServers"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, server)| server["enabled"] != json!(false) && server["autoStart"] == json!(true))
        .count();
    assert_eq!(starting, 0, "not run: MCP servers would start");
}

/// Let the window and the engine work until `ready` says so.
pub(crate) fn until(
    cx: &mut VisualTestContext,
    what: &str,
    mut ready: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
        cx.executor().advance_clock(Duration::from_millis(200));
    }
}

/// Keep the window working for `time`.
pub(crate) fn a_while(cx: &mut VisualTestContext, time: Duration) {
    let end = Instant::now() + time;
    until(cx, "time passing", |_| Instant::now() >= end);
}

/// The saved reports of `tag` in `chat`.
fn saved(link: &EngineLink, chat: &str, tag: &str) -> usize {
    let chat = pollster::block_on(link.call("thread_load", json!({ "threadId": chat }))).expect("chat");
    let marker = format!("REPORT-{tag}");
    chat["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["timeline"].as_array().into_iter().flatten())
        .filter(|entry| {
            entry["kind"] == "agent_report"
                && entry["detail"].as_str().is_some_and(|d| d.contains(&marker))
        })
        .count()
}

/// Send with `send`, and wait until `chat` has had a whole reply. By its end, not
/// by seeing it run: the made-up model answers in under a tenth of a second,
/// which a busy PC can let pass between two looks.
fn a_reply(cx: &mut VisualTestContext, shell: &Entity<Shell>, chat: &str, send: impl FnOnce(&mut VisualTestContext)) {
    let before = shell.read_with(cx, |s, _| s.wakes.turn_ended.get(chat).copied());
    send(cx);
    until(cx, "the reply ending", |cx| {
        shell.read_with(cx, |s, _| {
            !s.running.contains_key(chat) && s.wakes.turn_ended.get(chat).copied() != before
        })
    });
}

/// Ask `chat`, which is open in the middle, to start an agent, and wait for the
/// reply to end. The agent is still working then.
fn spawn(cx: &mut VisualTestContext, shell: &Entity<Shell>, link: &EngineLink, project: &str, chat: &str, tag: &str) {
    a_reply(cx, shell, chat, |_| {
        pollster::block_on(link.send(project, chat, &format!("spawn tag {tag}"), MODEL)).expect("sent");
    });
}

#[gpui_kit::test]
fn a_report_waits_for_its_chat_to_be_open_and_free(cx: &mut TestAppContext) {
    no_server_would_start();
    let root = std::env::temp_dir().join(format!("aurora-window-wake-ui-{}", std::process::id()));
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    let project = project.to_string_lossy().into_owned();
    let (url, heard) = serve();
    // Two chats with something said, written before the window starts.
    let (first, second) = {
        let (link, events) = EngineLink::start().expect("engine");
        let call = |command: &str, args: Value| {
            pollster::block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
        };
        let mut provider = sample::provider("fake", "Made-up", "not-a-real-key", true);
        provider["baseUrl"] = json!(url);
        call("save_provider", json!({ "provider": provider }));
        let mut model = sample::model("fake", "fake-a", 0);
        model["supportsVision"] = json!(true);
        call("upsert_provider_model", json!({ "model": model }));
        call("set_tool_approval", json!({ "toolName": "shell_spawn", "approvalMode": "auto" }));
        call(
            "save_app_settings_entries",
            json!({ "entries": [["selectedModel", MODEL], ["agentExecutionMode", "agent"],
                ["subagentsEnabled", true]] }),
        );
        let chat = |said: &str| {
            let chat = pollster::block_on(link.new_chat(&project)).expect("chat");
            pollster::block_on(link.send(&project, &chat, said, MODEL)).expect("sent");
            loop {
                match pollster::block_on(events.recv()).expect("the engine") {
                    aurora_chat_model::ChatEvent::TurnFinished { .. } => break,
                    aurora_chat_model::ChatEvent::TurnFailed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
            chat
        };
        (chat("hello one"), chat("hello two"))
    };

    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        command::bind_keys(cx);
        aurora_editor::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let options = Options { project: Some(project.clone()), ..Options::default() };
        let shell = cx.new(|cx| Shell::new(options, Instant::now(), window, cx));
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    let shell = made.expect("made");
    until(cx, "both chats listed", |cx| {
        shell.read_with(cx, |s, _| s.rail.find(&first).is_some() && s.rail.find(&second).is_some())
    });
    let link = shell.read_with(cx, |s, _| s.engine.link()).expect("the engine is up");
    let open = |cx: &mut VisualTestContext, chat: &str| {
        cx.update(|_, cx| shell.update(cx, |s, cx| s.open_chat(chat, cx)));
        until(cx, "the chat open", |cx| {
            shell.read_with(cx, |s, cx| {
                s.selected.as_deref() == Some(chat)
                    && s.pick.is_known()
                    && s.why_not_send(cx).is_none()
                    && s.composer.read(cx).model(cx).contains("fake-a")
            })
        });
    };

    // The report lands while another chat is open: it waits.
    open(cx, &first);
    spawn(cx, &shell, &link, &project, &first, "away");
    open(cx, &second);
    a_while(cx, Duration::from_secs(4));
    assert_eq!(saved(&link, &first, "away"), 0, "a chat that is not open is not woken");
    open(cx, &first);
    until(cx, "the wake on opening", |_| saved(&link, &first, "away") == 1);
    until(cx, "that reply ending", |cx| shell.read_with(cx, |s, _| !s.running.contains_key(&first)));

    // The person is writing: they go first.
    spawn(cx, &shell, &link, &project, &first, "typing");
    cx.update(|window, cx| {
        let composer = shell.read(cx).composer.clone();
        composer.update(cx, |composer, cx| composer.set_text("half a thought", window, cx));
    });
    a_while(cx, Duration::from_secs(5));
    assert_eq!(saved(&link, &first, "typing"), 0, "not while the box holds words");
    cx.update(|window, cx| {
        let composer = shell.read(cx).composer.clone();
        composer.update(cx, |composer, cx| composer.set_text("", window, cx));
    });
    until(cx, "the wake once the box is empty", |_| saved(&link, &first, "typing") == 1);
    until(cx, "that reply ending", |cx| shell.read_with(cx, |s, _| !s.running.contains_key(&first)));

    // The chat is open beside the one in the middle.
    spawn(cx, &shell, &link, &project, &first, "beside");
    open(cx, &second);
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| s.open_in_side_panel(&first, window, cx));
    });
    until(cx, "the wake beside", |_| saved(&link, &first, "beside") == 1);
    assert_eq!(saved(&link, &second, "beside"), 0);
    shell.read_with(cx, |s, _| assert_eq!(s.selected.as_ref(), Some(&second), "the middle stays"));
    until(cx, "that reply ending", |cx| shell.read_with(cx, |s, _| !s.running.contains_key(&first)));
    crate::side_chat::tests::the_message_box_keeps_the_middle(cx, &shell);

    // A background command that ends after the reply, in the chat beside:
    // asked for, unsaid (within five minutes) and refused.
    for (name, wake) in [("asked", "yes"), ("unsaid", "unsaid"), ("quiet", "no")] {
        a_reply(cx, &shell, &first, |_| {
            pollster::block_on(link.send(&project, &first, &format!("job {name} wake {wake}"), MODEL))
                .expect("sent");
        });
        if wake == "no" {
            a_while(cx, Duration::from_secs(6));
            assert_eq!(told(&heard, name), 0, "not to be woken");
        } else {
            until(cx, name, |_| told(&heard, name) == 1);
            until(cx, "that reply ending", |cx| {
                shell.read_with(cx, |s, _| !s.running.contains_key(&first) && !s.sending)
            });
        }
    }

    // His message had a picture, sent from the box: the build it started ended
    // and nobody was told (Alvan, 2026-12-30).
    let png = {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut out, image::ImageFormat::Png)
            .expect("a picture");
        out.into_inner()
    };
    cx.update(|window, cx| {
        let composer = shell.read(cx).composer.clone();
        composer.update(cx, |composer, cx| {
            composer.stage_picture(png, cx);
            composer.set_text("job pictured wake yes", window, cx);
            composer.focus(window, cx);
        });
    });
    cx.run_until_parked();
    a_reply(cx, &shell, &second, |cx| cx.simulate_keystrokes("enter"));
    let with_picture = shell.read_with(cx, |s, cx| s.composer.read(cx).attached().pictures.len());
    assert_eq!(with_picture, 1, "the picture went with it");
    until(cx, "the wake after a picture", |_| told(&heard, "pictured") == 1);
    until(cx, "that reply ending", |cx| {
        shell.read_with(cx, |s, _| !s.running.contains_key(&second) && !s.sending)
    });

    // The same chats, one of them in the small window.
    open(cx, &first);
    let chats = (first.as_str(), second.as_str());
    crate::side_chat::mini_tests::a_chat_in_the_small_window(cx, &shell, &link, &project, chats, &heard);

    // Never twice.
    a_while(cx, Duration::from_secs(3));
    assert_eq!((told(&heard, "asked"), told(&heard, "unsaid")), (1, 1));
    for tag in ["away", "typing", "beside"] {
        assert_eq!(saved(&link, &first, tag), 1, "{tag}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

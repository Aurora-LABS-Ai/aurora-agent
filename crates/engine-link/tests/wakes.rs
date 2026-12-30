//! A sub-agent that finishes after its parent's reply: the report is kept, the
//! chat is woken once and its model hears it. The real engine, an empty
//! Aurora, and a made-up model that is a small server inside this test.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aurora_chat_model::{ChatEvent, Prompt, PromptEvent};
use aurora_engine_link::{EngineLink, Report, Reports, Woken};
use aurora_host::Host;
use aurora_models::sample;
use pollster::block_on;
use serde_json::{json, Value};

const MODEL: &str = "fake:fake-a";

/// What each parent request ended with, when that was words of a user message.
type Heard = Arc<Mutex<Vec<String>>>;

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
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        _ => String::new(),
    }
}

fn calls(list: Vec<(&str, Value, String)>) -> Value {
    let calls: Vec<Value> = list
        .into_iter()
        .enumerate()
        .map(|(index, (name, arguments, id))| {
            json!({"index": index, "id": id, "type": "function",
                "function": {"name": name, "arguments": arguments.to_string()}})
        })
        .collect();
    json!({"role": "assistant", "tool_calls": calls})
}

/// The word after `key` in `text`.
fn after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.split(key).nth(1)?.split_whitespace().next()
}

/// A child answers `child task delay D tag T` after D ms with `REPORT-T`. The
/// parent obeys its newest instruction: `spawn N delay D tag T`, `busy D`,
/// `look ID`, `stop delay D tag T`; a report it is woken with is answered.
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
    let first = messages.iter().find(|m| m["role"] == "user").map(words).unwrap_or_default();
    let pause = |text: &str| {
        let ms = after(text, "delay ").and_then(|d| d.parse().ok()).unwrap_or(0);
        std::thread::sleep(Duration::from_millis(ms));
    };
    if first.contains("child task") {
        if messages.iter().any(|m| m["role"] == "tool") {
            return reply(stream, said("Reported."), "stop");
        }
        pause(&first);
        let tag = after(&first, "tag ").unwrap_or("none");
        let report = json!({"outcome": "done", "summary": "Done.", "report": format!("REPORT-{tag}")});
        return reply(stream, calls(vec![("submit_report", report, format!("r-{tag}"))]), "tool_calls");
    }

    // The newest instruction, and the tool results after it.
    let orders = ["spawn ", "busy ", "look ", "stop ", "REPORT-"];
    let at = messages.iter().rposition(|m| {
        m["role"] == "user" && orders.iter().any(|order| words(m).contains(order))
    });
    let Some(at) = at else {
        return reply(stream, said("Hello."), "stop");
    };
    let order = words(&messages[at]);
    let answered = messages[at + 1..].iter().filter(|m| m["role"] == "tool").count();
    if answered == 0 {
        heard.lock().expect("heard").push(order.clone());
    }
    let child = |order: &str, n: usize| {
        let tag = after(order, "tag ").unwrap_or("none");
        let delay = after(order, "delay ").unwrap_or("0");
        let prompt = format!("child task delay {delay} tag {tag}{n}");
        ("spawn_agent", json!({"description": "Say hello", "prompt": prompt}), format!("s-{tag}{n}"))
    };
    if order.contains("REPORT-") {
        return reply(stream, said("Heard."), "stop");
    }
    if order.contains("spawn ") && answered == 0 {
        let count: usize = after(&order, "spawn ").and_then(|n| n.parse().ok()).unwrap_or(1);
        return reply(stream, calls((0..count).map(|n| child(&order, n)).collect()), "tool_calls");
    }
    if order.contains("stop ") && answered == 0 {
        return reply(stream, calls(vec![child(&order, 0)]), "tool_calls");
    }
    if order.contains("stop ") && answered == 1 {
        let command = json!({"command": "Start-Sleep -Seconds 30", "shell": "powershell"});
        return reply(stream, calls(vec![("shell_execute", command, "wait".into())]), "tool_calls");
    }
    if order.contains("look ") && answered == 0 {
        let agent = after(&order, "look ").unwrap_or_default();
        let args = json!({"taskId": agent, "waitMs": 0});
        return reply(stream, calls(vec![("get_task_output", args, "look".into())]), "tool_calls");
    }
    if order.contains("busy ") {
        std::thread::sleep(Duration::from_millis(
            after(&order, "busy ").and_then(|d| d.parse().ok()).unwrap_or(0),
        ));
    }
    reply(stream, said("All right."), "stop");
}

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

struct Rig {
    link: EngineLink,
    events: async_channel::Receiver<ChatEvent>,
    prompts: async_channel::Receiver<PromptEvent>,
    subagents: async_channel::Receiver<Value>,
    project: String,
    heard: Heard,
}

impl Rig {
    fn chat(&self) -> String {
        block_on(self.link.new_chat(&self.project)).expect("chat")
    }

    /// Wait for the turn of `chat` to end, allowing what it asks. `allowed`
    /// is told after each approval.
    fn finish(&self, chat: &str, allowed: impl Fn()) {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            assert!(Instant::now() < end, "the turn did not end");
            if let Ok(PromptEvent::Open { prompt: Prompt::Approval { tool_use_id, .. }, .. }) =
                self.prompts.try_recv()
            {
                block_on(self.link.answer_approval(&tool_use_id, true)).expect("answered");
                allowed();
            }
            match self.events.try_recv() {
                Ok(ChatEvent::TurnFinished { chat_id, .. }) if chat_id == chat => return,
                Ok(ChatEvent::TurnFailed { chat_id, error, .. }) if chat_id == chat => {
                    panic!("the turn failed: {error}")
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    fn say(&self, chat: &str, text: &str) {
        block_on(self.link.send(&self.project, chat, text, MODEL)).expect("sent");
        self.finish(chat, || {});
    }

    /// Take in reports until `count` of them are held.
    fn reports(&self, reports: &mut Reports, count: usize) -> Vec<Report> {
        let end = Instant::now() + Duration::from_secs(30);
        let mut seen = Vec::new();
        while seen.len() < count {
            assert!(Instant::now() < end, "{} of {count} reports came", seen.len());
            match self.subagents.try_recv() {
                Ok(event) => {
                    if let Some(report) = Report::of(&event) {
                        reports.take_in(report.clone()).expect("kept");
                        seen.push(report);
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        seen
    }

    /// Wake the chat with its oldest report, as a free window does.
    fn wake(&self, reports: &mut Reports, chat: &str) -> (Report, Woken) {
        let report = reports.take(chat).expect("a report waits");
        assert_eq!(reports.take(chat), None, "one at a time");
        let woken = block_on(self.link.wake_with_report(&self.project, &report, MODEL)).expect("woken");
        if matches!(woken, Woken::Sent(_)) {
            self.finish(chat, || {});
        }
        reports.done(&report).expect("kept");
        (report, woken)
    }

    /// How often the parent's model was given `tag`'s report to answer.
    fn told(&self, tag: &str) -> usize {
        let marker = format!("REPORT-{tag}");
        self.heard.lock().expect("heard").iter().filter(|h| h.contains(&marker)).count()
    }

    /// How often `tag`'s report stands in the saved chat as a report.
    fn saved(&self, chat: &str, tag: &str) -> usize {
        let chat = block_on(self.link.call("thread_load", json!({ "threadId": chat }))).expect("chat");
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

    fn outbox(&self, chat: &str) -> usize {
        block_on(self.link.call("agent_subagent_pending", json!({ "parentThreadId": chat })))
            .expect("the outbox")
            .as_array()
            .map_or(0, Vec::len)
    }
}

fn rig(root: &Path) -> Rig {
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    let (url, heard) = serve();
    let (link, events) = EngineLink::start().expect("engine");
    let call = |command: &str, args: Value| {
        block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let mut provider = sample::provider("fake", "Made-up", "not-a-real-key", true);
    provider["baseUrl"] = json!(url);
    call("save_provider", json!({ "provider": provider }));
    call("upsert_provider_model", json!({ "model": sample::model("fake", "fake-a", 0) }));
    call(
        "save_app_settings_entries",
        json!({ "entries": [["selectedModel", MODEL], ["agentExecutionMode", "agent"],
            ["subagentsEnabled", true]] }),
    );
    let subagents = link.events("agent_subagent");
    let prompts = link.prompts();
    Rig {
        project: project.to_string_lossy().into_owned(),
        link,
        events,
        prompts,
        subagents,
        heard,
    }
}

#[test]
fn a_report_after_the_reply_is_kept_and_wakes_its_chat_once() {
    no_server_would_start();
    let root = std::env::temp_dir().join(format!("aurora-window-wakes-{}", std::process::id()));
    let rig = rig(&root);
    let file = root.join("window").join("waiting.json");
    let load = || {
        let (reports, problem) = Reports::load(Some(file.clone()));
        assert_eq!(problem, None);
        reports
    };
    let mut reports = load();

    // After the parent's reply ended.
    let late = rig.chat();
    rig.say(&late, "spawn 1 delay 1500 tag late");
    rig.reports(&mut reports, 1);
    assert_eq!(rig.saved(&late, "late"), 0, "nothing carried it yet");
    let (report, woken) = rig.wake(&mut reports, &late);
    assert!(matches!(woken, Woken::Sent(_)), "{woken:?}");
    assert_eq!((rig.told("late0"), rig.saved(&late, "late0")), (1, 1));
    assert_eq!(rig.outbox(&late), 0, "claimed");
    assert!(reports.is_empty());
    // Never twice, however it comes back.
    let again = block_on(rig.link.wake_with_report(&rig.project, &report, MODEL)).expect("asked");
    assert_eq!(again, Woken::NotNeeded);
    assert_eq!(rig.told("late0"), 1);

    // Two land together: a turn each.
    let two = rig.chat();
    rig.say(&two, "spawn 2 delay 1500 tag two");
    rig.reports(&mut reports, 2);
    assert_eq!(rig.outbox(&two), 2);
    for _ in 0..2 {
        assert!(matches!(rig.wake(&mut reports, &two).1, Woken::Sent(_)));
    }
    assert_eq!((rig.told("two0"), rig.told("two1")), (1, 1));
    assert_eq!((rig.saved(&two, "two0"), rig.saved(&two, "two1")), (1, 1));
    assert_eq!(rig.outbox(&two), 0);

    // While the parent answers something else.
    let busy = rig.chat();
    rig.say(&busy, "spawn 1 delay 1500 tag busy");
    rig.say(&busy, "busy 3000");
    rig.reports(&mut reports, 1);
    assert!(matches!(rig.wake(&mut reports, &busy).1, Woken::Sent(_)));
    assert_eq!((rig.told("busy0"), rig.saved(&busy, "busy0")), (1, 1));

    // The model asked for the finished agent's output first: no wake.
    let read = rig.chat();
    rig.say(&read, "spawn 1 delay 500 tag read");
    let came = rig.reports(&mut reports, 1);
    let agent = came[0].agent["agentId"].as_str().expect("an id").to_string();
    rig.say(&read, &format!("look {agent}"));
    assert_eq!(rig.wake(&mut reports, &read).1, Woken::NotNeeded);
    assert_eq!(rig.told("read0"), 0, "it was read through the tool");

    // The person stopped the parent; its sub-agent runs on and wakes it.
    let stopped = rig.chat();
    let turn = block_on(rig.link.send(&rig.project, &stopped, "stop delay 2500 tag stop", MODEL))
        .expect("sent");
    let pressed = std::cell::Cell::new(false);
    let began = Instant::now();
    rig.finish(&stopped, || {
        std::thread::sleep(Duration::from_millis(300));
        block_on(rig.link.stop(&turn)).expect("stopped");
        pressed.set(true);
    });
    assert!(pressed.get(), "Stop was pressed while the command ran");
    assert!(began.elapsed() < Duration::from_secs(20), "and it ended the reply");
    rig.reports(&mut reports, 1);
    assert!(matches!(rig.wake(&mut reports, &stopped).1, Woken::Sent(_)));
    assert_eq!((rig.told("stop0"), rig.saved(&stopped, "stop0")), (1, 1));

    // The window closes before it could wake, and is opened again.
    let closed = rig.chat();
    rig.say(&closed, "spawn 1 delay 500 tag closed");
    rig.reports(&mut reports, 1);
    drop(reports);
    let mut reports = load();
    assert_eq!(reports.chats(), [closed.clone()], "kept on disk");
    assert!(matches!(rig.wake(&mut reports, &closed).1, Woken::Sent(_)));
    assert_eq!((rig.told("closed0"), rig.saved(&closed, "closed0")), (1, 1));
    assert!(load().is_empty(), "and then gone from disk");

    let _ = std::fs::remove_dir_all(&root);
}

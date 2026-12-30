//! Retry straight after a reply that used sub-agents (R1 in `editor/FAULTS.md`):
//! the first press must work. An empty Aurora and a made-up provider that is a
//! small server inside this test; no request leaves this PC.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use aurora_chat_model::{ChatEvent, Item};
use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::sample;
use pollster::block_on;
use serde_json::{json, Value};

const MODEL: &str = "fake:fake-a";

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

fn call(name: &str, arguments: Value, id: &str) -> Value {
    json!({"role": "assistant", "tool_calls": [{"index": 0, "id": id, "type": "function",
        "function": {"name": name, "arguments": arguments.to_string()}}]})
}

/// The parent's `spawn late` starts a child that answers after the parent has
/// ended; `spawn early` one that answers while the parent's command still runs,
/// so its report rides in on that command's result.
fn answer(stream: &mut TcpStream) {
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
    let asked: Vec<String> = messages
        .iter()
        .filter(|m| m["role"] == "user")
        .map(words)
        .collect();
    let said = |text: &str| json!({"role": "assistant", "content": text});
    let tools_answered = messages.iter().filter(|m| m["role"] == "tool").count();

    if let Some(task) = asked.iter().find(|text| text.contains("child task")) {
        if tools_answered > 0 {
            return reply(stream, said("Reported."), "stop");
        }
        let pause = if task.contains("late") { 2000 } else { 100 };
        std::thread::sleep(Duration::from_millis(pause));
        let report = json!({"outcome": "done", "summary": "The child is done.", "report": "All of it."});
        return reply(stream, call("submit_report", report, "child-report"), "tool_calls");
    }

    // What runs beside a sub-agent is told to the model after its tool result,
    // so the last message is not always the tool's: count the results instead.
    let early = asked.iter().any(|text| text.contains("spawn early"));
    if !early && !asked.iter().any(|text| text.contains("spawn late")) {
        return reply(stream, said("Hello."), "stop");
    }
    if tools_answered == 0 {
        let task = if early { "child task early" } else { "child task late" };
        let args = json!({"description": "Say hello", "prompt": task});
        return reply(stream, call("spawn_agent", args, "parent-spawn"), "tool_calls");
    }
    if early && tools_answered == 1 {
        let command = json!({"command": "Start-Sleep -Seconds 3; echo waited", "shell": "powershell"});
        return reply(stream, call("shell_execute", command, "parent-wait"), "tool_calls");
    }
    reply(stream, said("Started."), "stop");
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(&mut stream));
        }
    });
    url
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

fn item_id(item: &Item) -> &str {
    match item {
        Item::User { id, .. }
        | Item::Assistant { id, .. }
        | Item::Thinking { id, .. }
        | Item::Tool { id, .. }
        | Item::Event { id, .. }
        | Item::Request { id, .. } => id,
    }
}

/// Send, and keep the ids the window would have on screen: what was read, then
/// every item of the live events.
fn turn(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    project: &str,
    chat: &str,
    text: &str,
    shown: &mut Vec<String>,
) {
    let prompts = link.prompts();
    block_on(link.send(project, chat, text, MODEL)).expect("sent");
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < end, "the turn did not end: {text}");
        if let Ok(aurora_chat_model::PromptEvent::Open {
            prompt: aurora_chat_model::Prompt::Approval { tool_use_id, .. },
            ..
        }) = prompts.try_recv()
        {
            block_on(link.answer_approval(&tool_use_id, true)).expect("answered");
        }
        match events.try_recv() {
            Ok(ChatEvent::TurnFinished { chat_id, .. }) if chat_id == chat => return,
            Ok(ChatEvent::TurnFailed { chat_id, error, .. }) if chat_id == chat => {
                panic!("the turn failed: {error}")
            }
            Ok(ChatEvent::ItemUpsert { chat_id, item }) if chat_id == chat => {
                let id = item_id(&item).to_string();
                if !shown.contains(&id) {
                    shown.push(id);
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[test]
fn retry_works_at_the_first_press_after_a_reply_with_sub_agents() {
    no_server_would_start();
    let root = std::env::temp_dir().join(format!("aurora-window-agents-{}", std::process::id()));
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    let project = project.to_string_lossy().into_owned();
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    let url = serve();
    let (link, events) = EngineLink::start().expect("engine");
    let configure = |command: &str, args: Value| {
        block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let mut provider = sample::provider("fake", "Made-up", "not-a-real-key", true);
    provider["baseUrl"] = json!(url);
    configure("save_provider", json!({ "provider": provider }));
    configure("upsert_provider_model", json!({ "model": sample::model("fake", "fake-a", 0) }));
    configure(
        "save_app_settings_entries",
        json!({ "entries": [["selectedModel", MODEL], ["agentExecutionMode", "agent"],
            ["subagentsEnabled", true]] }),
    );

    for case in ["spawn early", "spawn late"] {
        let chat = block_on(link.new_chat(&project)).expect("chat");
        let mut shown = Vec::new();
        turn(&link, &events, &project, &chat, case, &mut shown);
        // The child that ends after the turn does so now.
        std::thread::sleep(Duration::from_secs(4));
        let question = "t0-user".to_string();
        // The sub-agent really ran: otherwise this proves nothing.
        let before = block_on(link.open_chat(&project, &chat)).expect("open").items;
        assert!(
            before.iter().any(|item| matches!(item,
                Item::Tool { call, status, .. }
                    if call.tool == "spawn_agent" && *status == aurora_chat_model::ToolStatus::Done)),
            "{case}: the sub-agent did not start: {before:?}"
        );
        let on_disk: Vec<&str> = before.iter().map(item_id).collect();
        let only_on_screen: Vec<&String> =
            shown.iter().filter(|id| !on_disk.contains(&id.as_str())).collect();
        let reports = before
            .iter()
            .filter(|item| matches!(item, Item::Event { kind: aurora_chat_model::EventKind::AgentReport, .. }))
            .count();
        println!("{case}: reports saved {reports}, on screen only {only_on_screen:?}, saved {on_disk:?}");
        if case == "spawn early" {
            assert_eq!(reports, 1, "{case}: the report did not arrive during the reply: {on_disk:?}");
        }
        let retried = block_on(link.retry(&project, &chat, &question, case, MODEL, Vec::new(), shown.clone()));
        let saved: Vec<String> = block_on(link.open_chat(&project, &chat))
            .expect("open")
            .items
            .iter()
            .map(|item| item_id(item).to_string())
            .collect();
        retried.unwrap_or_else(|e| panic!("{case}: {e}\non screen: {shown:?}\nsaved: {saved:?}"));
    }
}

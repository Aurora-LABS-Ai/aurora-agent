//! Whole turns through the engine link, as the window runs them, with no real
//! account and no paid model: an empty Aurora (`AURORA_DATA_ROOT`) and one
//! made-up provider that is a small server inside this test.
//!
//! `AURORA_FAKE_HOLD=<seconds>` keeps the server up afterwards and prints the
//! data folder, so the window itself can be tried against it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, Prompt, PromptEvent, QuestionAnswer, ToolStatus};
use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::{sample, Models};
use pollster::block_on;
use serde_json::{json, Value};

/// One server-sent reply of the OpenAI chat format.
fn reply(stream: &mut TcpStream, delta: Value, finish: &str) {
    let chunk = |delta: Value, finish: Value| {
        json!({
            "id": "x", "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
            "usage": {
                "prompt_tokens": TOKENS.load(std::sync::atomic::Ordering::SeqCst),
                "completion_tokens": 5,
                "total_tokens": TOKENS.load(std::sync::atomic::Ordering::SeqCst) + 5
            }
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

#[path = "engine_retry/mod.rs"]
mod retry;

/// The size of the request, told back as its token count, so that the engine's
/// own summarising can be reached.
static TOKENS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(10);

fn refuse(stream: &mut TcpStream) {
    let body = r#"{"error":{"message":"made-up refusal","type":"invalid_request_error"}}"#;
    let head = format!(
        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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

/// `delete <<path>>` asks to delete it, `ask` asks a question; after a tool's
/// result the reply ends the turn.
fn answer(stream: &mut TcpStream, seen: &Mutex<Vec<Value>>) {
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
    seen.lock().expect("seen").push(body.clone());
    let text = |reply_words: &str| json!({"role": "assistant", "content": reply_words});
    let call = |name: &str, arguments: Value, id: usize| {
        json!({"role": "assistant", "tool_calls": [{"index": 0, "id": format!("call-{id}"), "type": "function",
            "function": {"name": name, "arguments": arguments.to_string()}}]})
    };
    let last = messages.last().cloned().unwrap_or_default();
    if last["role"] == "tool" {
        return reply(stream, text("Done."), "stop");
    }
    let asked = messages
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .map(words)
        .unwrap_or_default();
    let number = messages.len();
    TOKENS.store(length / 4, std::sync::atomic::Ordering::SeqCst);
    if asked.starts_with("fail") {
        return refuse(stream);
    }
    if asked.contains("busy") {
        let _ = stream.write_all(
            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }
    if asked.contains("run quick") {
        let command = json!({"command": "echo quick", "shell": "powershell"});
        return reply(stream, call("shell_execute", command, number), "tool_calls");
    }
    if let Some(path) = asked.split("<<").nth(1).and_then(|rest| rest.split(">>").next()) {
        reply(stream, call("delete_path", json!({"path": path}), number), "tool_calls");
    } else if asked.contains("run slow") {
        let command = json!({"command": "Start-Sleep -Seconds 8; echo finished", "shell": "powershell"});
        reply(stream, call("shell_execute", command, number), "tool_calls");
    } else if asked.contains("ask me") {
        let question = json!({"questions": [{"id": "q", "prompt": "Which one?",
            "options": [{"id": "a", "label": "First"}, {"id": "b", "label": "Second"}]}]});
        reply(stream, call("ask_question", question, number), "tool_calls");
    } else {
        reply(stream, text("Hello."), "stop");
    }
}

fn serve() -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let seen = kept.clone();
            std::thread::spawn(move || answer(&mut stream, &seen));
        }
    });
    (url, seen)
}

fn configure(link: &EngineLink, url: &str) {
    let call = |command: &str, args: Value| {
        block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let mut provider = sample::provider("fake", "Made-up", "not-a-real-key", true);
    provider["baseUrl"] = json!(url);
    call("save_provider", json!({ "provider": provider }));
    for (order, key) in ["fake-a", "fake-b"].into_iter().enumerate() {
        call("upsert_provider_model", json!({ "model": sample::model("fake", key, order as i32) }));
    }
    call(
        "save_app_settings_entries",
        json!({ "entries": [["selectedModel", "fake:fake-a"], ["agentExecutionMode", "agent"]] }),
    );
}

/// Read events until this chat's turn ends; `on_prompt` answers what is asked.
fn run_turn(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    prompts: &async_channel::Receiver<PromptEvent>,
    project: &str,
    chat: &str,
    text: &str,
    model: &str,
    on_prompt: impl Fn(&Prompt),
) {
    block_on(link.send(project, chat, text, model)).expect("sent");
    let end = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        assert!(std::time::Instant::now() < end, "the turn did not end");
        if let Ok(PromptEvent::Open { prompt, .. }) = prompts.try_recv() {
            on_prompt(&prompt);
        }
        match events.try_recv() {
            Ok(ChatEvent::TurnFinished { chat_id, .. }) if chat_id == chat => return,
            Ok(ChatEvent::TurnFailed { chat_id, error, .. }) if chat_id == chat => {
                panic!("the turn failed: {error}")
            }
            Ok(ChatEvent::ItemUpsert { item: Item::Tool { call, status, .. }, .. }) => {
                if call.tool == "ask_question" {
                    *ASKED.lock().expect("asked") = Some(status);
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// How the question's row last read.
static ASKED: Mutex<Option<ToolStatus>> = Mutex::new(None);

/// The tool results the server was last shown.
fn last_tool_result(seen: &Mutex<Vec<Value>>) -> String {
    let seen = seen.lock().expect("seen");
    seen.iter()
        .rev()
        .flat_map(|body| body["messages"].as_array().into_iter().flatten().rev())
        .find(|m| m["role"] == "tool")
        .map(words)
        .unwrap_or_default()
}

fn saved_model(link: &EngineLink, chat: &str) -> Option<String> {
    let saved = block_on(link.call("thread_load", json!({ "threadId": chat }))).expect("chat");
    saved["model"].as_str().map(str::to_string)
}

/// The engine reads the person's `~/.aurora/mcp.json` whatever data folder it
/// is given, and starts what is both enabled and auto-start. Refuses to go on
/// if anything would start; says names only, never values.
fn no_server_would_start() {
    let home = std::env::var_os("USERPROFILE").expect("the home folder");
    let file = Path::new(&home).join(".aurora").join("mcp.json");
    let Ok(text) = std::fs::read_to_string(&file) else {
        assert!(!file.exists(), "mcp.json is there and cannot be read: not run");
        return;
    };
    let config: Value = serde_json::from_str(&text)
        .unwrap_or_else(|_| panic!("mcp.json is not readable as JSON: not run"));
    let starting: Vec<&String> = config["mcpServers"]
        .as_object()
        .into_iter()
        .flatten()
        // As the engine reads them: enabled unless said otherwise.
        .filter(|(_, server)| server["enabled"] != json!(false) && server["autoStart"] == json!(true))
        .map(|(name, _)| name)
        .collect();
    assert!(starting.is_empty(), "not run: these MCP servers would start: {starting:?}");
}

#[test]
fn approvals_questions_and_models_through_the_engine() {
    no_server_would_start();
    let root = std::env::temp_dir().join(format!("aurora-window-turns-{}", std::process::id()));
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    // Before the engine starts: it works only in this folder.
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    let project = project.to_string_lossy().into_owned();
    // Nothing here may reach the internet; only the made-up provider is local.
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    let (url, seen) = serve();

    let (link, events) = EngineLink::start().expect("engine");
    // Neither the MCP list nor the skills may be the person's own.
    let own = root.join("data").to_string_lossy().replace('\\', "/");
    for command in ["mcp_get_config_path", "get_global_skills_path"] {
        let path = block_on(aurora_host::Host::call(&link, command, serde_json::Value::Null)).expect(command);
        let path = path.as_str().expect("a path").replace('\\', "/");
        assert!(path.starts_with(&own), "{command} reads {path}");
    }
    let prompts = link.prompts();
    configure(&link, &url);

    // No model the person did not set up gets as far as the engine.
    for (id, key, enabled) in [("bare", "", true), ("off", "not-a-real-key", false)] {
        let mut row = sample::provider(id, id, key, true);
        // Not a local address: a local provider needs no key.
        row["baseUrl"] = json!("https://nowhere.invalid/v1");
        row["enabled"] = json!(enabled);
        block_on(link.call("save_provider", json!({ "provider": row }))).expect("provider");
        let model = sample::model(id, "m", 0);
        block_on(link.call("upsert_provider_model", json!({ "model": model }))).expect("model");
    }
    let refused = block_on(link.new_chat(&project)).expect("chat");
    for pick in [
        "bare:m",
        "off:m",
        "",
        "Select model",
        "fireworks:accounts/fireworks/routers/kimi-k2p6-turbo",
        "fake:gone",
        "nobody:fake-a",
    ] {
        let sent = block_on(link.send(&project, &refused, "hi", pick));
        assert!(sent.is_err(), "`{pick}` was sent");
    }
    assert!(seen.lock().expect("seen").is_empty(), "nothing reached a provider");

    // A tool that asks first: refused, then allowed.
    let doomed = Path::new(&project).join("doomed.txt");
    let ask = format!("delete <<{}>>", doomed.to_string_lossy().replace('\\', "/"));
    let chat_a = block_on(link.new_chat(&project)).expect("chat");
    for allow in [false, true] {
        std::fs::write(&doomed, "x").expect("file");
        let asked = std::cell::Cell::new(0);
        run_turn(&link, &events, &prompts, &project, &chat_a, &ask, "fake:fake-a", |prompt| {
            let Prompt::Approval { tool_use_id, .. } = prompt else {
                panic!("expected an approval, got {prompt:?}");
            };
            asked.set(asked.get() + 1);
            block_on(link.answer_approval(tool_use_id, allow)).expect("answered");
        });
        assert_eq!(asked.get(), 1, "asked once: {}", last_tool_result(&seen));
        assert_eq!(doomed.exists(), !allow, "allow={allow}: {}", last_tool_result(&seen));
    }

    // A question card: the answer reaches the model.
    run_turn(&link, &events, &prompts, &project, &chat_a, "ask me", "fake:fake-a", |prompt| {
        let Prompt::Questions { tool_use_id, questions, .. } = prompt else {
            panic!("expected a question, got {prompt:?}");
        };
        assert_eq!(questions.len(), 1);
        let answer = QuestionAnswer {
            question_id: "q".into(),
            selected: vec!["b".into()],
            text: "the second one".into(),
        };
        block_on(link.answer_questions(tool_use_id, Some(vec![answer]))).expect("answered");
    });
    let told = last_tool_result(&seen);
    assert!(told.contains("the second one") || told.contains("Second"), "{told}");
    assert_eq!(*ASKED.lock().expect("asked"), Some(ToolStatus::Done), "no red cross");

    // A provider that keeps failing: each new try is told to the window.
    let tries = link.events("native_retrying");
    let chat_c = block_on(link.new_chat(&project)).expect("chat");
    block_on(link.send(&project, &chat_c, "busy", "fake:fake-a")).expect("sent");
    let end = std::time::Instant::now() + Duration::from_secs(90);
    loop {
        assert!(std::time::Instant::now() < end, "the failing turn did not end");
        match events.try_recv() {
            Ok(ChatEvent::TurnFailed { chat_id, .. }) if chat_id == chat_c => break,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let told = tries.try_recv().expect("a retry was told");
    assert_eq!(told["chatId"], json!(chat_c));
    assert!(told["attempt"].as_u64() >= Some(1) && told["maxAttempts"].as_u64() > Some(1), "{told}");

    // "Run in background": the command's id is the tool call's id, and the
    // model gets its result at once.
    let started = std::time::Instant::now();
    run_turn(&link, &events, &prompts, &project, &chat_a, "run slow", "fake:fake-a", |prompt| {
        let Prompt::Approval { tool_use_id, .. } = prompt else {
            panic!("expected an approval, got {prompt:?}");
        };
        // The chat can be read again while its turn waits (switching away
        // and back): waiting for the turn to end here would never return.
        let (done, read) = std::sync::mpsc::channel();
        let (reader, at, chat) = (link.clone(), project.clone(), chat_a.clone());
        std::thread::spawn(move || {
            let _ = done.send(block_on(reader.open_chat(&at, &chat)).is_ok());
        });
        assert_eq!(read.recv_timeout(Duration::from_secs(10)), Ok(true), "opened while waiting");
        block_on(link.answer_approval(tool_use_id, true)).expect("answered");
        let (link, id) = (link.clone(), tool_use_id.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            block_on(link.run_in_background(&id)).expect("moved to the background");
        });
    });
    let told = last_tool_result(&seen);
    assert!(told.contains("manually moved to the background"), "{told}");
    assert!(started.elapsed() < Duration::from_secs(7), "the turn did not wait for the command");

    // Switched off for people; tested all the same.
    std::env::set_var("AURORA_TEST_RETRY", "1");
    retry::retry_cuts_only_after_the_message(&link, &events, &root, &project);

    // Two chats, two models.
    let chat_b = block_on(link.new_chat(&project)).expect("chat");
    run_turn(&link, &events, &prompts, &project, &chat_b, "hello", "fake:fake-b", |_| {});
    let asked_model = |seen: &Mutex<Vec<Value>>| {
        seen.lock().expect("seen").last().map(|b| b["model"].clone()).unwrap_or_default()
    };
    assert_eq!(asked_model(&seen), "fake-b");
    assert_eq!(saved_model(&link, &chat_a).as_deref(), Some("fake:fake-a"));
    assert_eq!(saved_model(&link, &chat_b).as_deref(), Some("fake:fake-b"));

    // Restart the engine: each chat still has its model, whatever is selected.
    drop(events);
    drop(prompts);
    drop(link);
    let (link, events) = EngineLink::start().expect("engine again");
    let prompts = link.prompts();
    let host: Arc<dyn Host> = Arc::new(link.clone());
    let models = Models::new(host);
    block_on(models.load()).expect("models");
    block_on(models.set_selected_model("fake:fake-b")).expect("selected");
    for (chat, model) in [(&chat_a, "fake:fake-a"), (&chat_b, "fake:fake-b"), (&chat_a, "fake:fake-a")] {
        let pinned = saved_model(&link, chat);
        assert_eq!(
            models.read(|s| s.chat_model(pinned.as_deref(), false)),
            model,
            "the button's words after switching to this chat"
        );
    }
    // And the next message of the older chat goes to its own model.
    run_turn(&link, &events, &prompts, &project, &chat_a, "hello", "fake:fake-a", |_| {});
    assert_eq!(asked_model(&seen), "fake-a");

    match std::env::var("AURORA_FAKE_HOLD").ok().and_then(|s| s.parse().ok()) {
        Some(seconds) => {
            drop(link);
            println!("HOLD {}", root.display());
            std::thread::sleep(Duration::from_secs(seconds));
        }
        None => {
            drop(link);
            let _ = std::fs::remove_dir_all(&root);
        }
    }
}

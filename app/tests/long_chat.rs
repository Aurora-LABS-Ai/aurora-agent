//! A long saved chat keeps every turn: what is read, what is sent to the model
//! and what stays in the file.
//!
//! Run on a COPY of the made-up data of `overfull.rs`:
//! `AURORA_LONG_DATA=<copy> cargo test --test long_chat -- --ignored --nocapture`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aurora_chat_model::{ChatEvent, Item};
use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::sample;
use pollster::block_on;
use serde_json::{json, Value};

/// A provider that answers "Hello." and keeps what it was asked.
fn serve() -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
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
            kept.lock()
                .expect("seen")
                .push(serde_json::from_slice(&body).unwrap_or_default());
            let chunk = |delta: Value, finish: Value| {
                json!({"id": "x", "object": "chat.completion.chunk",
                    "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}})
            };
            let body = format!(
                "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                chunk(json!({"role": "assistant", "content": "Hello."}), Value::Null),
                chunk(json!({}), json!("stop"))
            );
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
    (url, seen)
}

fn words(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        _ => String::new(),
    }
}

const CHAT: &str = "00000000-0000-4000-8000-000000000000";

/// The long chat's folder inside the data folder.
fn folder(data: &std::path::Path) -> PathBuf {
    std::fs::read_dir(data.join("projects"))
        .expect("projects")
        .flatten()
        .map(|project| project.path().join(CHAT))
        .find(|chat| chat.join("conversation.jsonl").exists())
        .expect("the long chat")
}

#[test]
#[ignore = "needs a copy of the made-up data: AURORA_LONG_DATA"]
fn a_400_turn_chat_is_read_sent_and_kept_whole() {
    let root = PathBuf::from(std::env::var_os("AURORA_LONG_DATA").expect("AURORA_LONG_DATA"));
    let data = root.join("data");
    let chat = folder(&data);
    let project: Value = serde_json::from_slice(
        &std::fs::read(chat.parent().expect("project").join("project.json")).expect("project.json"),
    )
    .expect("project.json");
    let project = project["workspaceRoot"].as_str().expect("root").to_string();
    let file = chat.join("conversation.jsonl");
    let before = std::fs::read(&file).expect("the chat");
    let lines = before.iter().filter(|byte| **byte == b'\n').count();
    println!("STEP file: {lines} lines, {} bytes", before.len());

    std::env::set_var("AURORA_DATA_ROOT", &data);
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    let (url, seen) = serve();
    let (link, events) = EngineLink::start().expect("engine");
    let call = |command: &str, args: Value| {
        block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };

    let saved = call("thread_load", json!({ "threadId": CHAT }));
    println!(
        "STEP thread_load: {} messages",
        saved["messages"].as_array().map_or(0, Vec::len)
    );
    let transcript = block_on(link.open_chat(&project, CHAT)).expect("opened");
    let said = |items: &[Item], start: &str| {
        items.iter().any(|item| match item {
            Item::User { text, .. } => text.starts_with(start),
            Item::Assistant { markdown, .. } => markdown.starts_with(start),
            _ => false,
        })
    };
    let items = &transcript.items;
    println!(
        "STEP items: {} (Question 399: {}, Answer 399: {}, Question 1: {})",
        items.len(),
        said(items, "Question 399"),
        said(items, "Answer 399"),
        said(items, "Question 1:")
    );

    let mut provider = sample::provider("fake", "Made-up", "not-a-real-key", true);
    provider["baseUrl"] = json!(url);
    call("save_provider", json!({ "provider": provider }));
    let model = sample::model("fake", "fake-a", 0);
    call("upsert_provider_model", json!({ "model": model }));
    block_on(link.send(&project, CHAT, "hello after the long chat", "fake:fake-a")).expect("sent");
    let end = Instant::now() + Duration::from_secs(90);
    loop {
        assert!(Instant::now() < end, "the turn did not end");
        match events.try_recv() {
            Ok(ChatEvent::TurnFinished { chat_id, .. }) if chat_id == CHAT => break,
            Ok(ChatEvent::TurnFailed { error, .. }) => panic!("the turn failed: {error}"),
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }

    let requests = seen.lock().expect("seen");
    for (at, request) in requests.iter().enumerate() {
        let messages = request["messages"].as_array().cloned().unwrap_or_default();
        let has = |start: &str| messages.iter().any(|m| words(m).contains(start));
        println!(
            "STEP request {at}: {} messages, Question 1: {}, Answer 2: {}, Question 200: {}, Answer 399: {}",
            messages.len(),
            has("Question 1:"),
            has("Answer 2."),
            has("Question 200:"),
            has("Answer 399.")
        );
    }
    let after = std::fs::read(&file).expect("the chat after");
    println!(
        "STEP file after: {} lines; the old bytes are the start of it: {}",
        after.iter().filter(|byte| **byte == b'\n').count(),
        after.starts_with(&before)
    );
    assert!(after.starts_with(&before), "the saved turns were changed");
    let first = requests.first().expect("a request")["messages"].as_array().expect("messages");
    assert!(
        first.iter().any(|m| words(m).contains("Answer 399.")),
        "the last turns are not sent to the model"
    );
}

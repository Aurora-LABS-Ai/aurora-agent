//! The side panel's open files on a message, through the engine link: what the
//! model is sent, for a new message and a retried one, and that Aurora Chat
//! gets none. The "model" is a small server inside this test.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aurora_chat_model::{ChatEvent, Item};
use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::sample;
use serde_json::{json, Value};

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
    seen.lock().expect("seen").push(serde_json::from_slice(&body).unwrap_or_default());
    let chunk = |delta: Value, finish: Value| {
        json!({ "id": "x", "object": "chat.completion.chunk",
                "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] })
    };
    let body = format!(
        "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        chunk(json!({ "role": "assistant", "content": "Hello." }), Value::Null),
        chunk(json!({}), json!("stop"))
    );
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

/// The newest message of the person's in the last request.
fn last_asked(seen: &Mutex<Vec<Value>>) -> String {
    let seen = seen.lock().expect("seen");
    let messages = seen.last().expect("a request")["messages"].as_array().expect("messages");
    let message = messages.iter().rev().find(|m| m["role"] == "user").expect("a message");
    message["content"].to_string()
}

fn wait(events: &async_channel::Receiver<ChatEvent>, chat: &str) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < end, "the turn did not end");
        match events.try_recv() {
            Ok(ChatEvent::TurnFinished { chat_id, .. }) if chat_id == chat => return,
            Ok(ChatEvent::TurnFailed { error, .. }) => panic!("the turn failed: {error}"),
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[test]
fn a_message_carries_the_open_files_and_names_the_one_in_front() {
    let root = std::env::temp_dir().join(format!("aurora-window-open-files-{}", std::process::id()));
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    let project = project.to_string_lossy().into_owned();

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

    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let (link, events) = EngineLink::start().expect("engine");
    let call = |command: &str, args: Value| {
        runtime.block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let own = root.join("data").to_string_lossy().replace('\\', "/");
    let mcp = call("mcp_get_config_path", Value::Null);
    assert!(mcp.as_str().expect("path").replace('\\', "/").starts_with(&own), "{mcp}");
    let mut provider = sample::provider("fake", "Made-up", "not-a-real-key", true);
    provider["baseUrl"] = json!(url);
    call("save_provider", json!({ "provider": provider }));
    call("upsert_provider_model", json!({ "model": sample::model("fake", "fake-a", 0) }));
    call("save_app_settings_entries", json!({ "entries": [["selectedModel", "fake:fake-a"]] }));

    let chat = runtime.block_on(link.new_chat(&project)).expect("chat");
    let send = |chat: &str, text: &str| {
        runtime.block_on(link.send(&project, chat, text, "fake:fake-a")).expect("sent");
        wait(&events, chat);
    };
    let files = vec!["made-up-one.tsx".to_string(), "made-up-two.tsx".to_string()];
    link.set_open_files(&chat, files.clone(), Some(files[1].clone()));
    send(&chat, "what is open?");
    let asked = last_asked(&seen);
    for part in ["<open_files count=\\\"2\\\">", "- made-up-one.tsx\\n", "- made-up-two.tsx  (showing)"] {
        assert!(asked.contains(part), "the request is missing {part}: {asked}");
    }

    // Retried: the files that are open now.
    let state = runtime.block_on(link.open_chat(&project, &chat)).expect("open");
    let shown: Vec<String> = state
        .items
        .iter()
        .map(|item| match item {
            Item::User { id, .. }
            | Item::Assistant { id, .. }
            | Item::Thinking { id, .. }
            | Item::Tool { id, .. }
            | Item::Event { id, .. }
            | Item::Request { id, .. } => id.clone(),
        })
        .collect();
    link.set_open_files(&chat, vec!["made-up-three.tsx".into()], None);
    runtime
        .block_on(link.retry(&project, &chat, "t0-user", "what is open?", "fake:fake-a", Vec::new(), shown))
        .expect("retried");
    wait(&events, &chat);
    let asked = last_asked(&seen);
    assert!(asked.contains("- made-up-three.tsx") && !asked.contains("made-up-one"), "{asked}");
    assert!(!asked.contains("(showing)"), "{asked}");

    // The panel's tabs all closed: nothing.
    link.set_open_files(&chat, Vec::new(), None);
    send(&chat, "and now?");
    assert!(!last_asked(&seen).contains("<open_files"));

    // Aurora Chat has no project, and no files of one.
    let talk = link.new_aurora_chat();
    link.set_open_files(&talk, files, None);
    runtime
        .block_on(link.send_aurora(&talk, "hello", "fake:fake-a", Default::default()))
        .expect("sent");
    wait(&events, &talk);
    assert!(!last_asked(&seen).contains("<open_files"));
    drop(link);
    let _ = std::fs::remove_dir_all(&root);
}

//! A document made by the agent, end to end through the engine link as the
//! native window uses it: it is saved where the Canvas reads it, its call is in
//! the reopened reply, and the agent can read it back. No real account: the
//! provider is a small server inside this test, the data folder is its own,
//! and nothing can reach the internet.
//!
//! `AURORA_DOCUMENT_OUT=<folder>` writes what the Canvas and the reply were
//! given (`bundle.json`, `chat.json`), for pictures of them.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aurora_chat_model::ChatEvent;
use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::sample;
use serde_json::{json, Value};

const DOCUMENT: &str = "## Release notes\n\nThe **side panel** remembers its width.\n\n- Faster start\n- One fix for long chats";

fn words(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        _ => String::new(),
    }
}

/// One reply of the OpenAI chat format: "write it" makes the document, "read it"
/// reads it, and a tool's result ends the turn.
fn answer(stream: &mut TcpStream, results: &Mutex<Vec<String>>) {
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
    let last = messages.last().cloned().unwrap_or_default();
    let asked = messages.iter().rev().find(|m| m["role"] == "user").map(words).unwrap_or_default();

    let call = |name: &str, arguments: Value| {
        json!({"role": "assistant", "tool_calls": [{"index": 0, "id": format!("call-{}", messages.len()),
            "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}]})
    };
    let (delta, finish) = if last["role"] == "tool" {
        results.lock().expect("results").push(words(&last));
        (json!({"role": "assistant", "content": "Done."}), "stop")
    } else if asked.contains("write it") {
        let arguments = json!({"artifactCategory": "report", "artifactId": "notes",
            "artifactKind": "markdown", "artifactTitle": "Release notes", "content": DOCUMENT});
        (call("present_artifact", arguments), "tool_calls")
    } else if asked.contains("read it") {
        (call("read_artifact", json!({"artifactId": "notes"})), "tool_calls")
    } else {
        (json!({"role": "assistant", "content": "Hello."}), "stop")
    };
    let chunk = |delta: Value, finish: Value| {
        json!({"id": "x", "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}})
    };
    let reply = format!(
        "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        chunk(delta, Value::Null),
        chunk(json!({}), json!(finish))
    );
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(reply.as_bytes());
}

#[test]
fn the_agent_makes_a_document_and_reads_it_back() {
    let root = std::env::temp_dir().join(format!("aurora-window-documents-{}", std::process::id()));
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    // Before the engine starts: it works only in this folder, with no road out.
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    let project = project.to_string_lossy().into_owned();

    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    let results = Arc::new(Mutex::new(Vec::new()));
    let kept = results.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let results = kept.clone();
            std::thread::spawn(move || answer(&mut stream, &results));
        }
    });

    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let (link, events) = EngineLink::start().expect("engine");
    let call = |command: &str, args: Value| {
        runtime.block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    // The MCP list must be this test's own (there is none), never the person's.
    let own = root.join("data").to_string_lossy().replace('\\', "/");
    let mcp = call("mcp_get_config_path", Value::Null);
    assert!(mcp.as_str().expect("path").replace('\\', "/").starts_with(&own), "{mcp}");

    let mut provider = sample::provider("fake", "Made-up", "not-a-real-key", true);
    provider["baseUrl"] = json!(url);
    call("save_provider", json!({ "provider": provider }));
    call("upsert_provider_model", json!({ "model": sample::model("fake", "fake-a", 0) }));
    call(
        "save_app_settings_entries",
        json!({ "entries": [["selectedModel", "fake:fake-a"], ["agentExecutionMode", "agent"]] }),
    );

    let chat = runtime.block_on(link.new_chat(&project)).expect("chat");
    for said in ["write it", "read it"] {
        runtime.block_on(link.send(&project, &chat, said, "fake:fake-a")).expect("sent");
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            assert!(Instant::now() < end, "the turn did not end");
            match events.try_recv() {
                Ok(ChatEvent::TurnFinished { chat_id, .. }) if chat_id == chat => break,
                Ok(ChatEvent::TurnFailed { error, .. }) => panic!("the turn failed: {error}"),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    // What the model was told.
    let results = results.lock().expect("results").clone();
    assert!(results[0].contains("Presented Release notes (v1) in Canvas"), "{}", results[0]);
    let read: Value = serde_json::from_str(&results[1]).expect("read_artifact's result");
    assert_eq!(read["content"], DOCUMENT, "read back as written");

    // What the Canvas reads.
    let bundle = call("thread_artifact_list", json!({ "threadId": chat }));
    assert_eq!(bundle["artifacts"][0]["title"], "Release notes");
    assert_eq!(bundle["artifacts"][0]["versions"][0]["content"], DOCUMENT);
    // What the reply is drawn from, once reopened.
    let saved = call("thread_load", json!({ "threadId": chat }));
    let shown = saved.to_string();
    assert!(shown.contains("present_artifact") && shown.contains("read_artifact"), "{shown}");

    if let Some(out) = std::env::var_os("AURORA_DOCUMENT_OUT").map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&out).expect("out");
        std::fs::write(out.join("bundle.json"), bundle.to_string()).expect("bundle");
        std::fs::write(out.join("chat.json"), shown).expect("chat");
    }
    drop(link);
    let _ = std::fs::remove_dir_all(&root);
}

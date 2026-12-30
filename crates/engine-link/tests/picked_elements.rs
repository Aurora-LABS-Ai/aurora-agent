//! A message with a picked page element, through the engine link: what the
//! model is sent and what is saved on the message. The "model" is a small
//! server inside this test; nothing leaves this PC.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aurora_chat_model::ChatEvent;
use aurora_engine_link::{Attachments, EngineLink};
use aurora_host::Host;
use aurora_models::sample;
use serde_json::{json, Value};

fn answer(stream: &mut TcpStream, seen: &Mutex<Vec<String>>) {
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
    seen.lock().expect("seen").push(String::from_utf8_lossy(&body).into_owned());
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

#[test]
fn the_model_reads_the_element_and_the_message_keeps_its_pill() {
    let root = std::env::temp_dir().join(format!("aurora-window-elements-{}", std::process::id()));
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
    call(
        "save_app_settings_entries",
        json!({ "entries": [["selectedModel", "fake:fake-a"], ["agentExecutionMode", "agent"]] }),
    );

    // As the composer hands it over.
    let element = json!({
        "selector": "#save", "tagName": "button", "text": "Save the draft", "url": "http://localhost:1/",
        "path": "main > form", "component": null, "source": "inspector", "label": "", "note": null,
        "boundingRect": { "x": 1.0, "y": 2.0, "width": 120.0, "height": 32.0 },
    });
    let attached = Attachments {
        context: Some(json!({ "mcpServers": [], "imageRequested": false,
                              "pickedElements": [{ "index": 1, "element": element }] })),
        ..Attachments::default()
    };
    let chat = runtime.block_on(link.new_chat(&project)).expect("chat");
    runtime
        .block_on(link.send_with(&project, &chat, "make @element:1 bigger", "fake:fake-a", attached))
        .expect("sent");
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

    let asked = seen.lock().expect("seen").join("\n");
    for part in ["<selected_elements>", "<element index=\\\"1\\\">", "selector: #save", "tag: <button>",
                 "size: 120×32 at x=1, y=2", "make @element:1 bigger"] {
        assert!(asked.contains(part), "the request is missing {part}");
    }
    let saved = call("thread_load", json!({ "threadId": chat }));
    let pills = saved["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find_map(|m| m["attachedSelectedElements"].as_array())
        .expect("the saved message has its pills");
    assert_eq!(pills.len(), 1);
    assert_eq!(pills[0]["index"], 1);
    assert_eq!(pills[0]["selector"], "#save");
    assert_eq!(pills[0]["tagName"], "button");
    assert_eq!(pills[0]["text"], "Save the draft");
    drop(link);
    let _ = std::fs::remove_dir_all(&root);
}

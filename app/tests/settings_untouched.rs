//! Using the window changes no setting it shares with today's Aurora: picking a
//! model, Agent / Plan, Fast, the shortlist, a panel's choice and a chat's pin
//! and name, on the real engine over a made-up data folder, through the host
//! the message box and the panels get. The settings database's tables and the
//! MCP file are the same before and after; the choices are read back.

#[path = "../src/guarded_host/mod.rs"]
mod guarded_host;

/// What `guarded_host` asks of the window.
mod app_log {
    pub fn warn(words: &str) {
        println!("window log: {words}");
    }
}
mod look {
    pub fn folder() -> Option<std::path::PathBuf> {
        std::env::var_os("AURORA_TEST_WINDOW_FOLDER").map(Into::into)
    }
}

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use aurora_chat_model::ChatEvent;
use aurora_engine_link::{Attachments, EngineLink};
use aurora_host::Host;
use aurora_models::{sample, Models};
use guarded_host::Guarded;
use pollster::block_on;
use serde_json::{json, Value};

const MODEL: &str = "fake:fake-a";

fn answer(mut stream: TcpStream) {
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
    let _ = reader.read_exact(&mut body);
    let chunk = |delta: Value, finish: Value| {
        json!({"id": "x", "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})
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

/// The engine reads the person's `~/.aurora/mcp.json` unless the data folder
/// is its own, which this one is: nothing of theirs can start.
fn offline() {
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
}

fn call(host: &dyn Host, command: &str, args: Value) -> Value {
    block_on(host.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
}

/// Every row of the tables that hold settings, providers and tools.
fn settings(data: &Path) -> Vec<String> {
    let db = rusqlite::Connection::open(data.join("data").join("aurora.db")).expect("the database");
    let mut all = Vec::new();
    for table in [
        "app_settings",
        "tool_settings",
        "llm_providers",
        "provider_models",
        "cursor_models",
        "custom_themes",
    ] {
        let mut statement = db.prepare(&format!("SELECT * FROM {table}")).expect(table);
        let columns = statement.column_count();
        let mut rows = statement.query([]).expect(table);
        while let Some(row) = rows.next().expect(table) {
            let cells: Vec<String> = (0..columns)
                .map(|at| format!("{:?}", row.get_ref(at).expect("a cell")))
                .collect();
            all.push(format!("{table}: {}", cells.join(" | ")));
        }
    }
    all.sort();
    all
}

fn wait(events: &async_channel::Receiver<ChatEvent>, chat: &str) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < end, "the turn did not end");
        match events.try_recv() {
            Ok(ChatEvent::TurnFinished { chat_id, .. } | ChatEvent::TurnFailed { chat_id, .. })
                if chat_id == chat => return,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[test]
fn using_the_window_changes_no_shared_setting() {
    offline();
    let root = std::env::temp_dir().join(format!("aurora-window-untouched-{}", std::process::id()));
    let (project, data, window) = (root.join("project"), root.join("data"), root.join("window"));
    std::fs::create_dir_all(&project).expect("project");
    std::env::set_var("AURORA_DATA_ROOT", &data);
    std::env::set_var("AURORA_TEST_WINDOW_FOLDER", &window);
    let project = project.to_string_lossy().into_owned();
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });

    let (link, events) = EngineLink::start().expect("engine");
    // Set up as today's Aurora would have, straight to the engine.
    let mut row = sample::provider("fake", "fake", "not-a-real-key", true);
    row["baseUrl"] = json!(url);
    call(&link, "save_provider", json!({ "provider": row }));
    call(&link, "upsert_provider_model", json!({ "model": sample::model("fake", "fake-a", 0) }));
    call(
        &link,
        "save_app_settings_entries",
        json!({ "entries": [["selectedModel", MODEL], ["agentExecutionMode", "agent"]] }),
    );
    let mcp = block_on(link.call("mcp_get_config_path", Value::Null)).expect("path");
    let mcp = std::path::PathBuf::from(mcp.as_str().expect("a path"));
    assert!(mcp.starts_with(&root), "the MCP file is the made-up one: {mcp:?}");
    let mcp_before = std::fs::read(&mcp).ok();

    let host = Guarded::open(link.clone(), false);
    // The first load of the model list may tidy what it reads.
    let models = Models::new(host.clone());
    block_on(models.load()).expect("the model list");
    let chat = block_on(link.new_chat(&project)).expect("chat");
    block_on(link.send(&project, &chat, "hello", MODEL)).expect("sent");
    wait(&events, &chat);
    // On a first start the engine itself looks for this PC's shells and saves
    // the list when it is done, which may be after the first turn.
    let end = Instant::now() + Duration::from_secs(60);
    while !settings(&data).iter().any(|row| row.contains(&format!("{:?}", b"shell_profiles"))) {
        assert!(Instant::now() < end, "the engine saved no list of shells");
        std::thread::sleep(Duration::from_millis(50));
    }
    let before = settings(&data);
    assert!(before.len() > 3, "the tables are read");

    // Everything a click in the message box, a panel or the chat list saves.
    block_on(models.set_selected_model(MODEL)).expect("model picked");
    block_on(models.record_use(MODEL, 1_798_000_000_000)).expect("use recorded");
    block_on(models.toggle_shortlist(MODEL)).expect("shortlisted");
    assert!(block_on(models.set_fast("fake-fake-a", true)).is_err(), "Fast is not shown as on");
    call(&*host, "save_app_settings_entries", json!({ "entries": [["agentExecutionMode", "plan"]] }));
    call(&*host, "thread_set_execution_mode", json!({ "threadId": chat, "mode": "plan" }));
    call(&*host, "client_prefs_save", json!({ "entries": [["aurora.review.diffMode", "split"]] }));
    call(&*host, "thread_set_pinned", json!({ "threadId": chat, "pinned": true }));
    call(&*host, "thread_update_title", json!({ "threadId": chat, "title": "made up" }));
    // What would change a shared setting is refused.
    let refused = block_on(models.edit_model("fake-fake-a", |m| m.reasoning = None));
    assert!(refused.is_err(), "a model's own settings are not saved");
    for command in ["save_provider", "mcp_toggle_server", "set_tool_approval", "lights_signal"] {
        assert!(block_on(host.call(command, json!({}))).is_err(), "{command}");
    }
    // A new chat picked in Plan starts in Plan though nothing was saved.
    let planned = block_on(link.new_chat(&project)).expect("chat");
    let attached = Attachments {
        plan: Some(true),
        ..Attachments::default()
    };
    block_on(link.send_with(&project, &planned, "plan it", MODEL, attached)).expect("sent");
    wait(&events, &planned);
    let saved = call(&*host, "thread_load", json!({ "threadId": planned }));
    assert_eq!(saved["execution_mode"], "plan", "{saved}");

    drop(events);
    drop(link);
    assert_eq!(settings(&data), before, "no setting, provider, model or preference changed");
    assert_eq!(std::fs::read(&mcp).ok(), mcp_before, "the MCP file");
    // The choices are this window's, and read back over the saved ones.
    let kept = std::fs::read_to_string(window.join("native-prefs.json")).expect("kept here");
    assert!(kept.contains("agentExecutionMode") && kept.contains("aurora.review.diffMode"));
}

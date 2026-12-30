//! Retry must never lose a chat (`engine_resend`, one step). On made-up chats in
//! an empty Aurora, with a made-up provider served here: every refusal leaves the
//! chat byte for byte as it was, and once the chat is replaced (a model that fails
//! or a program killed waiting on it) the old one is beside it, whole.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use aurora_chat_model::{ChatEvent, Item};
use aurora_engine_link::{Attachments, EngineLink};
use aurora_host::Host;
use aurora_models::sample;
use pollster::block_on;
use serde_json::{json, Value};

const MODEL: &str = "fake:fake-a";
const CHILD: &str = "AURORA_RETRY_CHILD";
static HOLD: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);
static STALL: AtomicBool = AtomicBool::new(false);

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
    // A request nobody answers, so that a program can be killed waiting on it.
    if HOLD.load(Ordering::SeqCst) {
        HELD.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(120));
        return;
    }
    let chunk = |delta: Value, finish: Value| {
        json!({"id": "x", "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
            // The size of the request as its token count, so that the engine's
            // own summarising can be reached.
            "usage": {"prompt_tokens": length / 4, "completion_tokens": 5, "total_tokens": length / 4 + 5}})
    };
    // Half an answer, and then nothing: for the reply a person stops.
    if STALL.load(Ordering::SeqCst) {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        let half = chunk(json!({"role": "assistant", "content": "Half an ans"}), Value::Null);
        let _ = stream.write_all(format!("{head}data: {half}\n\n").as_bytes());
        let _ = stream.flush();
        std::thread::sleep(Duration::from_secs(60));
        return;
    }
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

/// The engine reads the person's `~/.aurora/mcp.json`: refuse to run if
/// anything in it would start.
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
        .filter(|(_, server)| server["enabled"] != json!(false) && server["autoStart"] == json!(true))
        .map(|(name, _)| name)
        .collect();
    assert!(starting.is_empty(), "not run: these MCP servers would start: {starting:?}");
}

fn offline() {
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
}

fn call(link: &EngineLink, command: &str, args: Value) -> Value {
    block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn folder(link: &EngineLink, chat: &str) -> PathBuf {
    let folder = call(link, "thread_folder", json!({ "threadId": chat }));
    PathBuf::from(folder.as_str().expect("a folder"))
}

/// Put a chat's files back, for the next case.
fn restore(folder: &Path, was: &BTreeMap<String, Vec<u8>>) {
    for (name, bytes) in was {
        std::fs::write(folder.join(name), bytes).expect("restored");
    }
}

/// Every file of the chat, by name, byte for byte, but the old chats kept
/// beside it.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(folder)
        .expect("the chat's folder")
        .flatten()
        .filter(|e| e.file_name() != "running.lock")
        .filter(|e| !e.file_name().to_string_lossy().starts_with("conversation.before-resend-"))
        .filter(|e| e.path().is_file())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(e.path()).expect("read"))
        })
        .collect()
}

fn send(link: &EngineLink, events: &async_channel::Receiver<ChatEvent>, project: &str, chat: &str, text: &str) {
    block_on(link.send(project, chat, text, MODEL)).expect("sent");
    wait(events, chat);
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

/// Every item id a window shows for the chat.
fn shown(link: &EngineLink, project: &str, chat: &str) -> Vec<String> {
    block_on(link.open_chat(project, chat))
        .expect("open")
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
        .collect()
}

/// The person's messages of a chat: `(item id, text)`.
fn mine(link: &EngineLink, project: &str, chat: &str) -> Vec<(String, String)> {
    block_on(link.open_chat(project, chat))
        .expect("open")
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { id, text, .. } => Some((id.clone(), text.clone())),
            _ => None,
        })
        .collect()
}

/// Every saved message as its role and words, summary markers left out.
fn messages(folder: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(folder.join("conversation.jsonl"))
        .expect("read")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("a line"))
        .filter(|line| line["role"] != "system")
        .map(|line| {
            (
                line["role"].as_str().unwrap_or_default().to_string(),
                line["blocks"].to_string(),
            )
        })
        .collect()
}

/// `/compact`: refused while the chat is elsewhere or changed, nothing lost
/// when the summary fails or the program dies, and every message kept when it
/// works.
fn compaction_loses_nothing(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    project: &str,
    url: &str,
) {
    let chat = block_on(link.new_chat(project)).expect("chat");
    let long = "word ".repeat(5_000);
    for n in 0..10 {
        send(link, events, project, &chat, &format!("part {n} {long}"));
    }
    let dir = folder(link, &chat);
    let before = files(&dir);
    let kept = messages(&dir);
    let compact = |seen: Vec<String>| block_on(link.compact(project, &chat, MODEL, seen));
    let seen = shown(link, project, &chat);

    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("running.lock"))
        .expect("lock");
    lock.lock().expect("held");
    assert!(compact(seen.clone()).is_err(), "running elsewhere");
    drop(lock);
    assert_eq!(files(&dir), before);

    let mut other = seen.clone();
    other.pop();
    assert!(compact(other).is_err(), "changed outside");
    assert_eq!(files(&dir), before);

    // The summary request fails: a provider that is not there.
    let mut row = sample::provider("fake", "fake", "not-a-real-key", true);
    row["baseUrl"] = json!("http://127.0.0.1:9/v1");
    call(link, "save_provider", json!({ "provider": row }));
    let failed = compact(seen.clone());
    assert!(!matches!(failed, Ok(Some(_))), "no summary without a provider: {failed:?}");
    assert_eq!(messages(&dir), kept, "nothing lost when the summary fails");
    row["baseUrl"] = json!(url);
    call(link, "save_provider", json!({ "provider": row }));

    // The program is killed while the summary is being written.
    HOLD.store(true, Ordering::SeqCst);
    let job = json!({"compact": true, "project": project, "chat": chat});
    let mut child = std::process::Command::new(std::env::current_exe().expect("this test"))
        .env(CHILD, job.to_string())
        .spawn()
        .expect("the second program");
    let until = Instant::now() + Duration::from_secs(60);
    while !HELD.load(Ordering::SeqCst) {
        assert!(Instant::now() < until, "the summary was never asked for");
        std::thread::sleep(Duration::from_millis(50));
    }
    child.kill().expect("killed");
    let _ = child.wait();
    HOLD.store(false, Ordering::SeqCst);
    assert_eq!(messages(&dir), kept, "nothing lost when killed");

    let seen = shown(link, project, &chat);
    let summed = compact(seen).expect("summarised");
    assert!(summed.is_some(), "there was something to summarise");
    assert_eq!(messages(&dir), kept, "every message is still there");
}

#[test]
fn retry_never_loses_a_chat() {
    no_server_would_start();
    offline();
    // Switched off for people; tested all the same.
    std::env::set_var("AURORA_TEST_RETRY", "1");
    // The second program of the "died after the cut" case.
    if let Ok(job) = std::env::var(CHILD) {
        let job: Value = serde_json::from_str(&job).expect("a job");
        let word = |key: &str| job[key].as_str().expect("a word").to_string();
        let (link, _events) = EngineLink::start().expect("engine");
        let shown = shown(&link, &word("project"), &word("chat"));
        if job["compact"] == json!(true) {
            let done = block_on(link.compact(&word("project"), &word("chat"), MODEL, shown));
            panic!("it was to be killed waiting: {done:?}");
        }
        let _ = block_on(link.retry(
            &word("project"),
            &word("chat"),
            &word("item"),
            &word("text"),
            MODEL,
            Vec::new(),
            shown,
        ));
        std::thread::sleep(Duration::from_secs(120));
        panic!("it was to be killed");
    }

    let root = std::env::temp_dir().join(format!("aurora-window-retry-{}", std::process::id()));
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    let project = project.to_string_lossy().into_owned();
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });

    let (link, events) = EngineLink::start().expect("engine");
    let provider = |id: &str, base: &str, key: &str, enabled: bool| {
        let mut row = sample::provider(id, id, key, true);
        row["baseUrl"] = json!(base);
        row["enabled"] = json!(enabled);
        call(&link, "save_provider", json!({ "provider": row }));
        let model = sample::model(id, &format!("{id}-a"), 0);
        call(&link, "upsert_provider_model", json!({ "model": model }));
    };
    provider("fake", &url, "not-a-real-key", true);
    // Not local addresses: a local provider needs no key.
    provider("bare", "https://nowhere.invalid/v1", "", true);
    provider("off", "https://nowhere.invalid/v1", "not-a-real-key", false);
    call(&link, "save_app_settings_entries", json!({ "entries": [["selectedModel", MODEL]] }));

    let chat = block_on(link.new_chat(&project)).expect("chat");
    for text in ["first", "second", "third"] {
        send(&link, &events, &project, &chat, text);
    }
    let other = block_on(link.new_chat(&project)).expect("chat");
    send(&link, &events, &project, &other, "elsewhere");
    let dir = folder(&link, &chat);
    let before = files(&dir);
    let said = mine(&link, &project, &chat);
    assert_eq!(said.len(), 3);

    let on_screen = shown(&link, &project, &chat);
    let retry = |link: &EngineLink, at: usize, model: &str| {
        let seen = on_screen.clone();
        block_on(link.retry(&project, &chat, &said[at].0, &said[at].1, model, Vec::new(), seen))
    };

    // Another program wrote a turn this window never showed.
    let file = dir.join("conversation.jsonl");
    let kept = std::fs::read(&file).expect("read");
    let mut grown = kept.clone();
    grown.extend_from_slice(
        b"{\"event_id\":\"x1\",\"role\":\"user\",\"blocks\":[{\"type\":\"text\",\"text\":\"from elsewhere\"}],\"timestamp\":1798019517545}\n",
    );
    std::fs::write(&file, &grown).expect("another program");
    let refused = retry(&link, 0, MODEL).expect_err("not cut");
    assert!(refused.to_string().contains("changed by another Aurora"), "{refused}");
    assert_eq!(std::fs::read(&file).expect("read"), grown, "nothing touched");
    std::fs::write(&file, &kept).expect("as it was");
    mine(&link, &project, &chat);

    // A turn taken away, and a line half written: nothing is cut either.
    let text = String::from_utf8(kept.clone()).expect("utf8");
    let shorter: String = text
        .lines()
        .take(text.lines().count() - 2)
        .map(|line| format!("{line}\n"))
        .collect();
    for (other, why) in [
        (shorter.into_bytes(), "a turn removed"),
        ([kept.clone(), b"{\"role\":\"ass".to_vec()].concat(), "a half-written line"),
    ] {
        std::fs::write(&file, &other).expect("another program");
        assert!(retry(&link, 0, MODEL).is_err(), "{why}");
        assert_eq!(std::fs::read(&file).expect("read"), other, "{why}: nothing touched");
        std::fs::write(&file, &kept).expect("as it was");
        mine(&link, &project, &chat);
    }

    // The model of the chat switched off, unkeyed or deleted after the chat
    // was shown.
    for (at, what) in [(0, "off"), (2, "off"), (0, "no key"), (2, "no key"), (0, "deleted"), (2, "deleted")] {
        match what {
            "off" => provider("fake", &url, "not-a-real-key", false),
            // Not a local address, so a key is needed.
            "no key" => provider("fake", "https://nowhere.invalid/v1", "", true),
            _ => {
                call(&link, "delete_provider_model", json!({ "providerId": "fake", "modelKey": "fake-a" }));
            }
        }
        assert!(retry(&link, at, MODEL).is_err(), "{what} at {at}");
        assert_eq!(files(&dir), before, "{what} at {at}");
        provider("fake", &url, "not-a-real-key", true);
    }
    // The first reply (the whole chat would go) and a later one.
    for at in [0, 2] {
        for (model, why) in [
            ("off:off-a", "provider switched off"),
            ("bare:bare-a", "no key"),
            ("fake:deleted", "model deleted"),
            ("", "no model"),
        ] {
            assert!(retry(&link, at, model).is_err(), "{why} at {at}");
            assert_eq!(files(&dir), before, "{why} at {at}");
        }

        // The save refused: the chat file is read-only.
        let file = dir.join("conversation.jsonl");
        let mut read_only = std::fs::metadata(&file).expect("file").permissions();
        read_only.set_readonly(true);
        std::fs::set_permissions(&file, read_only).expect("read only");
        assert!(retry(&link, at, MODEL).is_err(), "save refused at {at}");
        let mut writable = std::fs::metadata(&file).expect("file").permissions();
        writable.set_readonly(false);
        std::fs::set_permissions(&file, writable).expect("writable");
        assert_eq!(files(&dir), before, "save refused at {at}");

        // The chat running in another program.
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("running.lock"))
            .expect("lock");
        lock.lock().expect("held");
        assert!(retry(&link, at, MODEL).is_err(), "running elsewhere at {at}");
        drop(lock);
        assert_eq!(files(&dir), before, "running elsewhere at {at}");

    }

    // The model cannot be reached: nothing came of the reply, so the chat is
    // as it was.
    for at in [0, 2] {
        let was = files(&dir);
        provider("fake", "http://127.0.0.1:9/v1", "not-a-real-key", true);
        match retry(&link, at, MODEL) {
            Err(e) => assert!(e.to_string().contains("earlier answer is kept"), "{e}"),
            Ok(_) => wait(&events, &chat),
        }
        provider("fake", &url, "not-a-real-key", true);
        assert_eq!(mine(&link, &project, &chat), said, "failed model at {at}");
        assert_eq!(files(&dir)["conversation.jsonl"], was["conversation.jsonl"], "at {at}");
    }

    // The program is killed while the model is being asked.
    for at in [0, 2] {
        let was = files(&dir);
        HOLD.store(true, Ordering::SeqCst);
        HELD.store(false, Ordering::SeqCst);
        let job = json!({"project": project, "chat": chat, "item": said[at].0, "text": said[at].1});
        let mut child = std::process::Command::new(std::env::current_exe().expect("this test"))
            .env(CHILD, job.to_string())
            .spawn()
            .expect("the second program");
        let until = Instant::now() + Duration::from_secs(60);
        while !HELD.load(Ordering::SeqCst) {
            assert!(Instant::now() < until, "the model was never asked");
            std::thread::sleep(Duration::from_millis(50));
        }
        child.kill().expect("killed");
        let _ = child.wait();
        HOLD.store(false, Ordering::SeqCst);
        assert_eq!(mine(&link, &project, &chat), said, "killed at {at}: put back on opening");
        assert_eq!(files(&dir)["conversation.jsonl"], was["conversation.jsonl"], "at {at}");
        restore(&dir, &was);
        assert_eq!(mine(&link, &project, &chat), said);
    }
    let on_screen = shown(&link, &project, &chat);

    // A retry that works, while another chat is being read: only what comes
    // from the asked message on changes, and the other chat not at all.
    let other_dir = folder(&link, &other);
    let other_before = files(&other_dir);
    let lines = |bytes: &[u8]| String::from_utf8_lossy(bytes).lines().map(str::to_string).collect::<Vec<_>>();
    let working = std::thread::spawn({
        let (link, project, chat, item, text) =
            (link.clone(), project.clone(), chat.clone(), said[1].0.clone(), said[1].1.clone());
        let seen = on_screen.clone();
        move || block_on(link.retry(&project, &chat, &item, &text, MODEL, Vec::new(), seen))
    });
    while !working.is_finished() {
        block_on(link.open_chat(&project, &other)).expect("the other chat");
    }
    working.join().expect("thread").expect("retried");
    wait(&events, &chat);
    let (old, new) = (
        lines(&before["conversation.jsonl"]),
        lines(&std::fs::read(dir.join("conversation.jsonl")).expect("read")),
    );
    let kept = old.iter().position(|l| l.contains("\"second\"")).expect("the message");
    assert_eq!(new[..kept], old[..kept], "what was before it is untouched");
    let after = mine(&link, &project, &chat);
    assert_eq!(after.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["first", "second"]);
    assert_eq!(files(&other_dir), other_before);

    // Aurora Chat: a chat of no project is sent, listed and retried the same.
    let talk = link.new_aurora_chat();
    block_on(link.send_aurora(&talk, "hello there", MODEL, Default::default())).expect("sent");
    wait(&events, &talk);
    let listed = block_on(link.aurora_chats()).expect("Aurora Chat's list");
    assert!(listed.iter().any(|c| c.id == talk), "it is in Aurora Chat");
    assert!(
        !block_on(link.chats(&project)).expect("list").iter().any(|c| c.id == talk),
        "and not in the project"
    );
    let said = mine(&link, "", &talk);
    let seen = shown(&link, "", &talk);
    block_on(link.retry("", &talk, &said[0].0, &said[0].1, MODEL, Vec::new(), seen)).expect("retried");
    wait(&events, &talk);
    assert_eq!(mine(&link, "", &talk).len(), 1);

    // A picture goes again with its words.
    let picture_chat = block_on(link.new_chat(&project)).expect("chat");
    let mut png = Vec::new();
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 30, 30]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a picture");
    let with_picture = Attachments {
        pictures: vec![png.clone()],
        ..Attachments::default()
    };
    block_on(link.send_with(&project, &picture_chat, "look", MODEL, with_picture)).expect("sent");
    wait(&events, &picture_chat);
    let said = mine(&link, &project, &picture_chat);
    let seen = shown(&link, &project, &picture_chat);
    block_on(link.retry(&project, &picture_chat, &said[0].0, "look", MODEL, vec![png], seen))
        .expect("retried");
    wait(&events, &picture_chat);
    let dir_p = folder(&link, &picture_chat);
    let saved = std::fs::read_to_string(dir_p.join("conversation.jsonl")).expect("read");
    assert_eq!(saved.matches("aurora_image").count(), 2, "the picture went again, once: <tag>..</tag>");

    // A message with a file or terminal pill: refused, nothing touched.
    for kind in ["file", "terminal"] {
        let pilled = block_on(link.new_chat(&project)).expect("chat");
        let attached = Attachments {
            chips: vec![json!({"kind": kind, "title": "notes", "value": "notes", "path": "notes"})],
            ..Attachments::default()
        };
        block_on(link.send_with(&project, &pilled, "see this", MODEL, attached)).expect("sent");
        wait(&events, &pilled);
        let said = mine(&link, &project, &pilled);
        let seen = shown(&link, &project, &pilled);
        let dir_c = folder(&link, &pilled);
        let kept = files(&dir_c);
        let refused = block_on(link.retry(&project, &pilled, &said[0].0, "see this", MODEL, Vec::new(), seen));
        assert!(refused.expect_err("pills").to_string().contains("attachments"), "{kind}");
        assert_eq!(files(&dir_c), kept, "{kind}");
    }

    // A message with a picked page element: refused too, nothing touched, so it
    // is never sent again without the element.
    let picked = block_on(link.new_chat(&project)).expect("chat");
    let element = json!({"selector": "#save", "tagName": "button", "text": "Save", "url": "http://localhost:1/",
        "path": "main", "component": null, "source": "inspector", "label": "", "note": null,
        "boundingRect": {"x": 1.0, "y": 2.0, "width": 10.0, "height": 10.0}});
    let attached = Attachments {
        context: Some(json!({"mcpServers": [], "imageRequested": false,
            "pickedElements": [{"index": 1, "element": element}]})),
        ..Attachments::default()
    };
    block_on(link.send_with(&project, &picked, "move @element:1", MODEL, attached)).expect("sent");
    wait(&events, &picked);
    assert_eq!(link.chips_of(&picked)["t0-user"][0].marker.as_deref(), Some("@element:1"));
    let said = mine(&link, &project, &picked);
    assert_eq!(link.chips_of(&picked)["t0-user"][0].title, "<button> Save", "after reopening too");
    let seen = shown(&link, &project, &picked);
    let dir_e = folder(&link, &picked);
    let kept = files(&dir_e);
    let refused =
        block_on(link.retry(&project, &picked, &said[0].0, "move @element:1", MODEL, Vec::new(), seen));
    assert!(refused.expect_err("elements").to_string().contains("attachments"));
    assert_eq!(files(&dir_e), kept);

    // A turn a background command's ending started: a line in the chat, no
    // message of the person's, and reopened as it was drawn.
    let jobbed = block_on(link.new_chat(&project)).expect("chat");
    send(&link, &events, &project, &jobbed, "start it");
    let attached = Attachments {
        report: Some("Finished pnpm test · exit 0".into()),
        ..Attachments::default()
    };
    block_on(link.send_with(&project, &jobbed, "The background process has ended.", MODEL, attached))
        .expect("woken");
    wait(&events, &jobbed);
    assert_eq!(mine(&link, &project, &jobbed).len(), 1, "no second message of theirs");
    let reopened = block_on(link.open_chat(&project, &jobbed)).expect("open");
    assert!(reopened.items.iter().any(|item| matches!(item, Item::Event { title, .. } if title.contains("pnpm test"))));
    let said = mine(&link, &project, &jobbed);
    let seen = shown(&link, &project, &jobbed);
    block_on(link.retry(&project, &jobbed, &said[0].0, &said[0].1, MODEL, Vec::new(), seen)).expect("retried");
    wait(&events, &jobbed);
    assert_eq!(mine(&link, &project, &jobbed).len(), 1);

    // Retry under a stopped half answer (fault R2). The window still shows the
    // words that were never saved; they are no reason to refuse.
    let stopped = block_on(link.new_chat(&project)).expect("chat");
    send(&link, &events, &project, &stopped, "first");
    let mut seen = shown(&link, &project, &stopped);
    while events.try_recv().is_ok() {}
    STALL.store(true, Ordering::SeqCst);
    let turn = block_on(link.send(&project, &stopped, "halfway", MODEL)).expect("sent");
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < until, "the half answer never arrived");
        match events.try_recv() {
            Ok(ChatEvent::ItemUpsert { item, .. }) => {
                let half = matches!(item, Item::Assistant { .. });
                if let Item::User { id, .. } | Item::Assistant { id, .. } = item {
                    if !seen.contains(&id) {
                        seen.push(id);
                    }
                }
                if half {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    block_on(link.stop(&turn)).expect("stopped");
    wait(&events, &stopped);
    STALL.store(false, Ordering::SeqCst);
    let said = mine(&link, &project, &stopped);
    let (item, text) = said.last().expect("the stopped message").clone();
    block_on(link.retry(&project, &stopped, &item, &text, MODEL, Vec::new(), seen))
        .expect("retried under a stopped half answer");
    wait(&events, &stopped);
    assert_eq!(mine(&link, &project, &stopped), said, "the same two messages");

    compaction_loses_nothing(&link, &events, &project, &url);

    // A summarised chat: a message above the summary and one below it.
    let mut small = sample::model("fake", "fake-small", 5);
    small["contextWindow"] = json!(60_000);
    small["maxOutputTokens"] = json!(1_000);
    call(&link, "upsert_provider_model", json!({ "model": small }));
    let long_chat = block_on(link.new_chat(&project)).expect("chat");
    let long = "word ".repeat(5_000);
    let model = "fake:fake-small";
    for n in 0..8 {
        block_on(link.send(&project, &long_chat, &format!("long {n} {long}"), model)).expect("sent");
        wait(&events, &long_chat);
    }
    let dir_l = folder(&link, &long_chat);
    let written = std::fs::read_to_string(dir_l.join("conversation.jsonl")).expect("read");
    let summary = written.lines().position(|l| l.contains("\"compaction\"")).expect("summarised");
    let said = mine(&link, &project, &long_chat);
    let line_of = |text: &str, all: &str| {
        all.lines()
            .position(|l| l.contains("\"role\":\"user\"") && l.contains(&text[..12]))
            .expect("the message")
    };
    // Newest first, so that what is below the summary is retried before the
    // chat is cut above it.
    let below = said.iter().rev().find(|(_, t)| line_of(t, &written) > summary).expect("below").clone();
    let above = said.iter().find(|(_, t)| line_of(t, &written) < summary).expect("above").clone();
    for (id, text) in [below, above] {
        let was = std::fs::read_to_string(dir_l.join("conversation.jsonl")).expect("read");
        let at = line_of(&text, &was);
        let seen = shown(&link, &project, &long_chat);
        block_on(link.retry(&project, &long_chat, &id, &text, model, Vec::new(), seen))
            .unwrap_or_else(|e| panic!("{}: {e}", &text[..12]));
        wait(&events, &long_chat);
        let now = std::fs::read_to_string(dir_l.join("conversation.jsonl")).expect("read");
        assert_eq!(
            now.lines().take(at).collect::<Vec<_>>(),
            was.lines().take(at).collect::<Vec<_>>(),
            "what was before it is untouched"
        );
    }
}

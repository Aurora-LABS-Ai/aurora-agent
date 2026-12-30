//! "Retry" proven on the saved file: a chat with failed turns, a message that
//! arrived in the middle of a reply and a compacted stretch is cut back from
//! its last message to its first, and each time the file is read before and
//! after. Only what comes from the asked message on may go.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use aurora_chat_model::{ChatEvent, Item, Prompt, PromptEvent};
use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::sample;
use pollster::block_on;
use serde_json::{json, Value};

const MODEL: &str = "fake:fake-small";

/// The saved conversation, one value per line.
fn saved(root: &Path, chat: &str) -> Vec<Value> {
    let projects = root.join("data").join("projects");
    let file: PathBuf = std::fs::read_dir(&projects)
        .expect("projects")
        .flatten()
        .map(|project| project.path().join(chat).join("conversation.jsonl"))
        .find(|file| file.exists())
        .expect("the chat's file");
    std::fs::read_to_string(file)
        .expect("read")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line"))
        .collect()
}

/// The person's words on a saved line, when it is a message of theirs.
fn said(line: &Value) -> Option<String> {
    (line["role"] == "user").then(|| {
        line["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block["text"].as_str())
            .collect()
    })
}

/// Send, and wait for the turn to end either way. `midway` is queued while the
/// reply's command waits to be allowed.
fn turn(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    prompts: &async_channel::Receiver<PromptEvent>,
    project: &str,
    chat: &str,
    text: &str,
    midway: Option<&str>,
) -> bool {
    block_on(link.send(project, chat, text, MODEL)).expect("sent");
    wait(link, events, prompts, chat, text, midway)
}

/// Wait for a turn already started to end, allowing what it asks.
fn finish(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    prompts: &async_channel::Receiver<PromptEvent>,
    chat: &str,
) {
    wait(link, events, prompts, chat, "retried", None);
}

fn wait(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    prompts: &async_channel::Receiver<PromptEvent>,
    chat: &str,
    text: &str,
    midway: Option<&str>,
) -> bool {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < end, "the turn did not end: {text}");
        if let Ok(PromptEvent::Open { prompt, .. }) = prompts.try_recv() {
            let Prompt::Approval { tool_use_id, .. } = prompt else {
                panic!("expected an approval");
            };
            eprintln!("test: approval {tool_use_id} in {text}");
            if let Some(words) = midway {
                let args = json!({"threadId": chat, "text": words, "displayText": words});
                block_on(link.call("agent_enqueue_message", args)).expect("queued");
            }
            eprintln!("test: queued, answering");
            block_on(link.answer_approval(&tool_use_id, true)).expect("answered");
            eprintln!("test: answered");
        }
        match events.try_recv() {
            Ok(ChatEvent::TurnFinished { chat_id, .. }) if chat_id == chat => return true,
            Ok(ChatEvent::TurnFailed { chat_id, .. }) if chat_id == chat => return false,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Every item id a window shows for the chat.
fn on_screen(link: &EngineLink, project: &str, chat: &str) -> Vec<String> {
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

pub fn retry_cuts_only_after_the_message(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    root: &Path,
    project: &str,
) {
    let prompts = link.prompts();
    // A small window, so the engine summarises on its own part way through.
    let mut model = sample::model("fake", "fake-small", 5);
    // Room for Aurora's own instructions and tools (about 26k tokens) and a
    // few long messages.
    model["contextWindow"] = json!(60_000);
    model["maxOutputTokens"] = json!(1_000);
    block_on(link.call("upsert_provider_model", json!({ "model": model }))).expect("model");

    let chat = block_on(link.new_chat(project)).expect("chat");
    let long = "word ".repeat(5_000);
    let go = |text: &str, midway| turn(link, events, &prompts, project, &chat, text, midway);
    assert!(go("one", None));
    assert!(!go("fail two", None), "the made-up provider refused it");
    assert!(!go("fail three", None));
    assert!(go("run quick four", Some("and midway")));
    for n in 0..6 {
        assert!(go(&format!("long {n} {long}"), None));
    }
    assert!(go("last", None));

    let written = saved(root, &chat);
    assert!(
        written.iter().any(|line| line.to_string().contains("\"compaction\"")),
        "the chat was summarised part way"
    );

    let shown = block_on(link.open_chat(project, &chat)).expect("open");
    let mine: Vec<(String, String)> = shown
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { id, text, .. } => Some((id.clone(), text.clone())),
            _ => None,
        })
        .collect();
    let midway = mine.iter().find(|(_, text)| text == "and midway").expect("the midway message");

    // Nothing is cut for what cannot be found: a message from the middle of a
    // reply, the right id with other words, an id that is not there.
    let (first_id, _) = &mine[0];
    for (id, text) in [
        (midway.0.as_str(), midway.1.as_str()),
        (first_id.as_str(), "other words"),
        ("t99-user", "one"),
    ] {
        let retried = block_on(link.retry(project, &chat, id, text, MODEL, Vec::new(), on_screen(link, project, &chat)));
        assert!(retried.is_err(), "{id} {text}");
        assert_eq!(saved(root, &chat), written, "the file changed for {id}");
    }

    // Every message of the person's that began a turn, newest first.
    let mut cut = 0;
    for (id, text) in mine.iter().rev().filter(|(_, text)| text != "and midway") {
        let before = saved(root, &chat);
        // As the window reads it back: without the spaces at the ends.
        let at = before
            .iter()
            .rposition(|line| said(line).as_deref().map(str::trim) == Some(text.trim()))
            .expect("the saved message");
        let retried = block_on(link.retry(project, &chat, id, text, MODEL, Vec::new(), on_screen(link, project, &chat)));
        // A message the model refuses: the earlier answer stays.
        if text.starts_with("fail") {
            match retried {
                Err(e) => assert!(e.to_string().contains("earlier answer is kept"), "{e}"),
                Ok(_) => finish(link, events, &prompts, &chat),
            }
            assert_eq!(saved(root, &chat), before, "{text}: the earlier chat is back");
            cut += 1;
            continue;
        }
        retried.unwrap_or_else(|e| panic!("{text}: {e}"));
        finish(link, events, &prompts, &chat);
        let after = saved(root, &chat);
        assert_eq!(after[..at], before[..at], "{text}: what stayed changed");
        assert_eq!(
            said(&after[at]).as_deref().map(str::trim),
            Some(text.trim()),
            "the message was not sent again in its place"
        );
        cut += 1;
    }
    assert_eq!(cut, 11, "one, two refused, midway turn, six long, last");
}

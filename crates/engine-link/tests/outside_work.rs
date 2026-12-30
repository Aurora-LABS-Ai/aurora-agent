//! Work sent from outside, run by the real engine as the native window runs it:
//! an empty Aurora in a made-up folder, a made-up model that is a small server
//! inside this test, and a presence name of its own.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aurora_chat_model::{Prompt, PromptEvent};
use aurora_engine_link::{EngineLink, OutsideWindow, OutsideWork, TaskRequest};
use aurora_host::Host;
use aurora_lib::cli_delegate::inbox::Inbox;
use aurora_lib::cli_delegate::ops::{dispatch, question};
use aurora_lib::cli_delegate::task::{Delivery, ResultKind, TaskMode, TaskSender};
use aurora_lib::cli_delegate::{bridge, cancel};
use aurora_models::sample;
use pollster::block_on;
use serde_json::{json, Value};

/// Every request body the model was sent.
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

/// "ask me" asks a question; "take your time" answers after ten seconds; a
/// tool result is repeated back; anything else is "All done."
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
    heard.lock().expect("heard").push(body.to_string());
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let last = messages.last().cloned().unwrap_or_default();
    let said = |text: String| json!({"role": "assistant", "content": text});
    if last["role"] == "tool" {
        return reply(stream, said(format!("You chose: {}", words(&last))), "stop");
    }
    // The sub-agent: it reports a moment after its parent's reply.
    let first = messages.iter().find(|m| m["role"] == "user").map(words).unwrap_or_default();
    if first.contains("child job") {
        std::thread::sleep(Duration::from_secs(3));
        let report = json!({"outcome": "done", "summary": "Done.", "report": "REPORT-HELPER"});
        let call = json!({"index": 0, "id": "call-report", "type": "function",
            "function": {"name": "submit_report", "arguments": report.to_string()}});
        return reply(stream, json!({"role": "assistant", "tool_calls": [call]}), "tool_calls");
    }
    let asked = words(&last);
    if asked.contains("send a helper") {
        let args = json!({"description": "Helper", "prompt": "child job"});
        let call = json!({"index": 0, "id": "call-spawn", "type": "function",
            "function": {"name": "spawn_agent", "arguments": args.to_string()}});
        return reply(stream, json!({"role": "assistant", "tool_calls": [call]}), "tool_calls");
    }
    if asked.contains("ask me") {
        let questions = json!({"questions": [{"id": "colour", "prompt": "Which colour?",
            "options": [{"id": "red", "label": "Red"}, {"id": "teal", "label": "Teal"}]}]});
        let call = json!({"index": 0, "id": "call-ask", "type": "function",
            "function": {"name": "ask_question", "arguments": questions.to_string()}});
        return reply(stream, json!({"role": "assistant", "tool_calls": [call]}), "tool_calls");
    }
    if asked.contains("take your time") {
        std::thread::sleep(Duration::from_secs(10));
    }
    reply(stream, said("All done.".to_string()), "stop")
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

struct Rig {
    link: EngineLink,
    work: OutsideWork,
    tasks: async_channel::Receiver<TaskRequest>,
    prompts: async_channel::Receiver<PromptEvent>,
    inbox: Inbox,
    project: std::path::PathBuf,
    heard: Heard,
    subagents: async_channel::Receiver<Value>,
}

fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(found) = ready() {
            return found;
        }
        assert!(Instant::now() < end, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn nobody_else() -> bool {
    false
}

fn rig(root: &Path) -> Rig {
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project");
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    std::env::set_var("AURORA_PRESENCE_KEY", format!("aurora-test-outside-{}", std::process::id()));
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    let (url, heard) = serve();
    let (link, events) = EngineLink::start().expect("engine");
    // Nothing draws the chat here.
    std::thread::spawn(move || while block_on(events.recv()).is_ok() {});
    let call = |command: &str, args: Value| {
        block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let mut provider = sample::provider("fake", "Made-up", "not-a-real-key", true);
    provider["baseUrl"] = json!(url);
    call("save_provider", json!({ "provider": provider }));
    call("upsert_provider_model", json!({ "model": sample::model("fake", "fake-a", 0) }));
    call(
        "save_app_settings_entries",
        json!({ "entries": [["selectedModel", "fake:fake-a"], ["agentExecutionMode", "agent"],
            ["mcpBridgeEnabled", true], ["subagentsEnabled", true]] }),
    );
    let subagents = link.events("agent_subagent");
    let prompts = link.prompts();
    let inbox = Inbox::open();
    assert!(inbox.dir().starts_with(root), "the inbox must be the made-up one");
    let (work, tasks) = link
        .take_outside_work(OutsideWindow { another_window: nobody_else, name_held: |_| {} })
        .expect("watching");
    Rig { link, work, tasks, prompts, inbox, project, heard, subagents }
}

impl Rig {
    fn send(&self, prompt: &str, thread: Option<&str>, model: Option<(&str, &str)>) -> TaskRequest {
        dispatch::send(
            &self.inbox,
            dispatch::DispatchOrder {
                prompt: prompt.to_string(),
                workspace: self.project.clone(),
                thread_id: thread.map(str::to_string),
                model: model.map(|(p, m)| (p.to_string(), m.to_string())),
                mode: TaskMode::Agent,
                delivery: Delivery::AfterTurn,
                sender: TaskSender { name: Some("made-up-agent".into()), ..TaskSender::default() },
                out_path: None,
            },
        )
        .expect("dispatched")
    }

    /// Take the next task from the watcher and run it, as the window does.
    fn run(&self) -> (TaskRequest, String, Result<(), String>) {
        let task = until("the task", || self.tasks.try_recv().ok());
        let chat = match &task.thread_id {
            Some(chat) => chat.clone(),
            None => block_on(self.link.new_chat(&task.workspace_path)).expect("chat"),
        };
        let model = block_on(self.link.task_model(&task, &chat)).expect("model");
        let sent = block_on(self.link.run_task(&self.work, &task, &chat, &model))
            .map_err(|error| format!("{error:#}"));
        (task, chat, sent)
    }

    fn ending(&self, id: &str) -> ResultKind {
        until("the task to end", || self.inbox.outcome(id))
    }

    fn transcript(&self, id: &str) -> String {
        std::fs::read_to_string(self.inbox.transcript_path(id)).expect("transcript")
    }
}

#[test]
fn outside_work_runs_is_answered_and_stopped() {
    let dir = std::env::temp_dir().join(format!("aurora-window-outside-{}", std::process::id()));
    let rig = rig(&dir);

    // A task becomes a chat of its project and ends in its transcript.
    let sent = rig.send("please tidy the notes", None, None);
    let (task, chat, started) = rig.run();
    assert_eq!((task.id.as_str(), started), (sent.id.as_str(), Ok(())));
    assert_eq!(rig.ending(&task.id), ResultKind::Success);
    let transcript = rig.transcript(&task.id);
    assert!(transcript.contains("\"dispatch\"") && transcript.contains(&chat), "{transcript}");
    assert!(transcript.contains("All done."), "{transcript}");
    let heard = rig.heard.lock().expect("heard").join("\n");
    assert!(
        heard.contains("Sent by another agent (made-up-agent)") && heard.contains(&task.id),
        "the model is told who"
    );
    let saved = block_on(rig.link.open_chat(&rig.project.to_string_lossy(), &chat)).expect("the chat");
    assert!(format!("{:?}", saved.items).contains("please tidy the notes"));

    // What `aurora_agent_status` reads.
    let state = until("the bridge", bridge::read);
    assert!(state.window_open && state.enabled && state.pid == std::process::id());

    // A follow-up goes into the same chat; its question is answered from outside.
    rig.send("now ask me the colour", Some(&chat), None);
    let (task, again, started) = rig.run();
    assert_eq!((again.as_str(), started), (chat.as_str(), Ok(())));
    let card = until("the question card", || match rig.prompts.try_recv() {
        Ok(PromptEvent::Open { prompt: Prompt::Questions { tool_use_id, .. }, .. }) => Some(tool_use_id),
        _ => None,
    });
    let choice = question::AnswerChoice {
        question: None,
        choices: vec!["Teal".into()],
        text: None,
    };
    // Asked until the transcript has the question the card shows.
    until("the answer to be accepted", || {
        question::answer(&rig.inbox, &task.id, std::slice::from_ref(&choice), false, Duration::ZERO).ok()
    });
    until("the card to close", || match rig.prompts.try_recv() {
        Ok(PromptEvent::Closed { tool_use_id, .. }) if tool_use_id == card => Some(()),
        _ => None,
    });
    assert_eq!(rig.ending(&task.id), ResultKind::Success);
    let transcript = rig.transcript(&task.id);
    assert!(transcript.contains("You chose:") && transcript.contains("Teal"), "{transcript}");

    // Stopped from outside while the model is still thinking.
    rig.send("take your time", Some(&chat), None);
    let (task, _, started) = rig.run();
    assert_eq!(started, Ok(()));
    cancel::request(&rig.inbox, &task.id).expect("cancel");
    assert_eq!(rig.ending(&task.id), ResultKind::Cancelled);

    // A sub-agent still running when the task's turn ends: the task is over
    // then, as in today's window, and what the report starts later is not
    // written into its transcript.
    rig.send("send a helper", None, None);
    let (task, parent, started) = rig.run();
    assert_eq!(started, Ok(()));
    assert_eq!(rig.ending(&task.id), ResultKind::Success);
    let ended = rig.transcript(&task.id);
    let report = until("the helper's report", || {
        rig.subagents.try_recv().ok().and_then(|event| aurora_engine_link::Report::of(&event))
    });
    let project = rig.project.to_string_lossy().into_owned();
    block_on(rig.link.wake_with_report(&project, &report, "fake:fake-a")).expect("woken");
    until("the report's turn to end", || {
        let chat = block_on(rig.link.call("thread_load", json!({ "threadId": parent }))).ok()?;
        chat.to_string().contains("All done.").then_some(())
    });
    assert_eq!(rig.transcript(&task.id), ended);
    assert_eq!(ended.matches("\"type\":\"result\"").count(), 1, "{ended}");

    // A model that is not set up: the sender is told, nothing hangs.
    rig.send("hello", None, Some(("nobody", "nothing")));
    let (task, _, started) = rig.run();
    assert!(started.is_err());
    assert_eq!(rig.ending(&task.id), ResultKind::Error);
    assert!(rig.transcript(&task.id).contains("could not start"));

    rig.work.stop();
    assert!(!bridge::read().expect("state").window_open);
    drop(rig);
    let _ = std::fs::remove_dir_all(dir);
}

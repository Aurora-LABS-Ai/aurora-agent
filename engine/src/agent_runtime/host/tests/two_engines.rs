//! Two engines on the same chats: the desktop app and the terminal app each
//! run their own (2026-12-10). Two registries over one folder stand in for
//! the two programs.

use super::*;
use crate::agent_runtime::host::run_lock::{RunLock, BUSY_ELSEWHERE};

fn engine(dir: &std::path::Path, replies: &[&str]) -> Arc<AgentRegistry> {
    let script = replies
        .iter()
        .map(|text| TurnScript::Reply {
            events: vec![],
            result: Ok(turn_usage(assistant_text_msg(text), "end_turn")),
        })
        .collect();
    Arc::new(AgentRegistry::new(
        Arc::new(MockApiFactory::from_api(Arc::new(MockApi::new(script)))),
        dir.to_path_buf(),
    ))
}

fn driver(registry: &Arc<AgentRegistry>) -> TurnDriver<MockEmitter> {
    TurnDriver::new(registry.clone(), Arc::new(MockEmitter::default()))
}

/// What a message says: its text blocks, joined.
fn text_of(message: &ConversationMessage) -> String {
    message
        .blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("")
}

fn texts_on_disk(registry: &AgentRegistry, thread_id: &str) -> Vec<String> {
    let path = registry.require_store_for_thread(thread_id).unwrap().session_path(thread_id);
    Session::load_from_path(thread_id, path)
        .unwrap()
        .messages()
        .iter()
        .map(text_of)
        .collect()
}

/// While one program works on a chat, the other is told so and writes
/// nothing; once the first is done, the same message goes through.
#[tokio::test]
async fn a_chat_running_in_another_aurora_is_refused_until_it_is_free() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = engine(dir.path(), &["from the app"]);
    driver(&app).run_turn(make_request("a1", "shared", "start")).await.expect("the app's turn");

    // The app is in the middle of its next turn: it holds the chat.
    let store = app.require_store_for_thread("shared").unwrap();
    let held = RunLock::acquire(&store, "shared").expect("the app takes it");

    let terminal = engine(dir.path(), &["from the terminal"]);
    let refused = driver(&terminal)
        .run_turn(make_request("t1", "shared", "me too"))
        .await
        .expect_err("the chat is busy in the other program");
    assert!(matches!(refused, RuntimeError::BusyElsewhere(_)), "{refused}");
    assert_eq!(refused.to_string(), BUSY_ELSEWHERE);
    assert_eq!(texts_on_disk(&app, "shared"), ["start", "from the app"], "nothing was written");
    assert!(!terminal.is_turn_active("shared"), "the refused turn left nothing running");

    drop(held);
    driver(&terminal).run_turn(make_request("t2", "shared", "me too")).await.expect("free now");
    assert_eq!(texts_on_disk(&app, "shared"), ["start", "from the app", "me too", "from the terminal"]);
}

/// The app has a chat in memory, the terminal adds a turn to it, the app
/// sends the next message. The app must continue from the file. From its old
/// copy, the model would not be shown the terminal's turn, and the app's
/// end-of-turn save would write that old copy over it.
#[tokio::test]
async fn a_turn_continues_from_what_another_aurora_added() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = engine(dir.path(), &["app one", "app two"]);
    driver(&app).run_turn(make_request("a1", "shared", "first")).await.expect("app turn 1");

    let terminal = engine(dir.path(), &["terminal one"]);
    driver(&terminal).run_turn(make_request("t1", "shared", "second")).await.expect("terminal turn");

    driver(&app).run_turn(make_request("a2", "shared", "third")).await.expect("app turn 2");

    let expected = ["first", "app one", "second", "terminal one", "third", "app two"];
    assert_eq!(texts_on_disk(&app, "shared"), expected);
    let session = app.load_or_create_session("shared").expect("session");
    let in_memory: Vec<String> = session.lock().await.messages().iter().map(text_of).collect();
    assert_eq!(in_memory, expected, "the app's copy holds the terminal's turn too");
}

/// Opening a chat (the window switching to it) shows what the other program
/// added, with no turn sent here.
#[tokio::test]
async fn opening_a_chat_shows_what_another_aurora_added() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = engine(dir.path(), &["app one"]);
    driver(&app).run_turn(make_request("a1", "shared", "first")).await.expect("app turn");

    let terminal = engine(dir.path(), &["terminal one"]);
    driver(&terminal).run_turn(make_request("t1", "shared", "second")).await.expect("terminal turn");

    let shown = crate::host_commands::agent::load_thread(app.clone(), "shared".to_string())
        .await
        .expect("load");
    assert_eq!(shown.len(), 4);
    assert_eq!(text_of(&shown[3]), "terminal one");
}

/// Retry cuts the file. It must not cut it under a turn another program is
/// running on the same chat.
#[tokio::test]
async fn a_rewind_waits_for_the_other_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = engine(dir.path(), &["app one"]);
    driver(&app).run_turn(make_request("a1", "shared", "first")).await.expect("app turn");

    let terminal = engine(dir.path(), &[]);
    let store = terminal.require_store_for_thread("shared").unwrap();
    let held = RunLock::acquire(&store, "shared").expect("the terminal runs it");

    let refused = crate::host_commands::agent::rewind_to_user_message(&app, "shared", 0)
        .expect_err("busy in the other program");
    assert_eq!(refused, BUSY_ELSEWHERE);
    assert_eq!(texts_on_disk(&app, "shared").len(), 2, "nothing was cut");

    drop(held);
    let removed = crate::host_commands::agent::rewind_to_user_message(&app, "shared", 0).expect("free now");
    assert_eq!(removed, 2);
}

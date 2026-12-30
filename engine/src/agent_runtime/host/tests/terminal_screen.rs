//! A turn as the terminal app shows it: scripted model replies run through
//! the real turn driver and the real emitter, into the terminal's own reader
//! (`terminal_app::testing::Watcher`).
//!
//! The terminal's tests feed it events written by hand. These feed it what
//! the engine sends, so the two cannot drift apart unnoticed.

use super::*;
use crate::agent_runtime::host::HostEmitter;
use crate::terminal_app::testing::Watcher;

fn terminal_driver(registry: &Arc<AgentRegistry>, screen: &Watcher) -> TurnDriver<HostEmitter> {
    TurnDriver::new(registry.clone(), Arc::new(HostEmitter::new(screen.events())))
}

/// A thought, a line of narration, a tool call that fails, then the answer:
/// each must land where the chat draws it.
#[tokio::test]
async fn a_turn_reaches_the_terminal_as_a_card_and_an_answer() {
    let api = Arc::new(MockApi::new(vec![
        TurnScript::Reply {
            events: vec![
                AssistantEvent::StreamAttemptStarted,
                AssistantEvent::Thinking { text: "Look at the file first.".into(), signature: None },
                AssistantEvent::TextDelta { delta: "Checking ".into() },
                AssistantEvent::TextDelta { delta: "the file.".into() },
                AssistantEvent::ToolUse { id: "call-x".into(), name: "ghost".into(), input: serde_json::json!({}) },
                AssistantEvent::Usage(TokenUsage {
                    input_tokens: 1_000,
                    output_tokens: 50,
                    cache_creation_input_tokens: None,
                    cache_read_input_tokens: Some(30_000),
                    estimated: None,
                    cost_usd: None,
                }),
            ],
            result: Ok(turn_usage(assistant_tool_use_msg("call-x", "ghost", serde_json::json!({})), "tool_use")),
        },
        TurnScript::Reply {
            events: vec![
                AssistantEvent::StreamAttemptStarted,
                AssistantEvent::TextDelta { delta: "It is **done**.".into() },
                AssistantEvent::Usage(TokenUsage {
                    input_tokens: 1_200,
                    output_tokens: 20,
                    cache_creation_input_tokens: None,
                    cache_read_input_tokens: Some(31_000),
                    estimated: None,
                    cost_usd: None,
                }),
            ],
            result: Ok(turn_usage(assistant_text_msg("It is **done**."), "end_turn")),
        },
    ]));
    let dir = tempfile::tempdir().expect("tempdir");
    let registry = Arc::new(AgentRegistry::new(Arc::new(MockApiFactory::from_api(api)), dir.path().to_path_buf()));
    let screen = Watcher::new();

    terminal_driver(&registry, &screen)
        .run_turn(make_request("t-term", "thread-term", "do it"))
        .await
        .expect("the turn runs");

    let shown = screen.turn("t-term").expect("the terminal saw the turn end");
    assert_eq!(shown.ended, "done");
    assert_eq!(
        shown.rows,
        [
            ("Thought".to_string(), String::new(), false),
            ("Note".to_string(), "Checking the file.".to_string(), false),
            // A tool the screen has no row for: named in words under "Tool".
            ("Tool".to_string(), "ghost".to_string(), true),
        ],
        "the thought, the words before the step, and the step that failed"
    );
    assert_eq!(shown.answer, "It is **done**.", "only the words after the last step are the answer");
    assert_eq!(shown.context_tokens, Some(32_220), "how full the chat is, from the last request");
}

/// A turn the engine refuses before it starts (here: the chat is running in
/// another Aurora) still ends on the terminal's screen, with the reason.
#[tokio::test]
async fn a_refused_turn_ends_on_the_terminal_with_its_reason() {
    use crate::agent_runtime::host::run_lock::{RunLock, BUSY_ELSEWHERE};
    let dir = tempfile::tempdir().expect("tempdir");
    let api = Arc::new(MockApi::new(vec![
        TurnScript::Reply { events: vec![], result: Ok(turn_usage(assistant_text_msg("first"), "end_turn")) },
        TurnScript::Reply { events: vec![], result: Ok(turn_usage(assistant_text_msg("never"), "end_turn")) },
    ]));
    let registry = Arc::new(AgentRegistry::new(Arc::new(MockApiFactory::from_api(api)), dir.path().to_path_buf()));
    let screen = Watcher::new();
    let driver = terminal_driver(&registry, &screen);
    driver.run_turn(make_request("t-1", "shared", "start")).await.expect("the first turn");
    assert_eq!(screen.turn("t-1").map(|shown| shown.ended), Some("done".to_string()));

    let store = registry.require_store_for_thread("shared").unwrap();
    let _held_elsewhere = RunLock::acquire(&store, "shared").expect("another program takes the chat");
    let error = driver.run_turn(make_request("t-2", "shared", "again")).await.expect_err("refused");
    assert_eq!(error.to_string(), BUSY_ELSEWHERE);
    // The terminal's `Link::send` turns this refusal into the turn's end
    // itself; the driver must not also have left the turn half-open with
    // events of its own.
    assert_eq!(screen.turn("t-2"), None, "nothing was streamed for a turn that never started");
}

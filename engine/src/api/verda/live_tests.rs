//! Live checks against Verda Inference. Ignored by default: they need a real
//! inference key and spend a few cents of that account's balance.
//!
//! ```text
//! $env:AURORA_DATA_ROOT = "<an empty temp folder>"   # never the real one
//! $env:VERDA_LIVE_KEY   = "dc_…"                     # a key with DeepSeek on
//! cargo test --lib verda::live_tests -- --ignored --nocapture --test-threads=1
//! ```
//!
//! The account list is written under `AURORA_DATA_ROOT`, so the user's own
//! `verda-accounts.json` is never read or changed. What runs is the real
//! [`VerdaAdapter`] with Aurora's real request builder and stream reader.

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agent_runtime::api_client::{
    ApiError, ApiRequest, ReasoningControl, ReasoningReplayMode, ReasoningRequest,
    ReasoningRequestMode, StreamingApiClient,
};
use crate::agent_runtime::events::AssistantEvent;
use crate::agent_runtime::types::ConversationMessage;
use crate::api::client::ProviderConfigSnapshot;

use super::accounts::{self, AccountInput, AccountSource};
use super::adapter::VerdaAdapter;
use super::failover::Reason;

const DEEPSEEK: &str = "deepseek-4-1-flash-1017";
const KIMI: &str = "kimi-k3-1-pro";

fn guard() -> String {
    let root = std::env::var("AURORA_DATA_ROOT").expect("set AURORA_DATA_ROOT to an empty temp folder");
    let real = dirs::home_dir().map(|d| d.join(".aurora-agent"));
    assert!(
        real.as_deref() != Some(std::path::Path::new(&root)),
        "AURORA_DATA_ROOT must not be the real Aurora folder"
    );
    let _ = std::fs::remove_file(accounts::store_path());
    std::env::var("VERDA_LIVE_KEY").expect("set VERDA_LIVE_KEY")
}

fn config() -> ProviderConfigSnapshot {
    ProviderConfigSnapshot {
        provider_id: "verda".into(),
        provider_type: Some("verda".into()),
        base_url: super::INFERENCE_BASE.into(),
        api_key: String::new(),
        api_keys: None,
        model: DEEPSEEK.into(),
        custom_headers: None,
        custom_params: None,
        default_temperature: None,
        default_max_tokens: None,
        supports_thinking: true,
        reasoning: None,
        supports_vision: true,
        tool_images_in_result: false,
    }
}

async fn ask(model: &str, thinking: bool) -> (Result<(), ApiError>, String, usize) {
    let messages = [ConversationMessage::user_text("Reply with exactly: ok", 0)];
    let request = ApiRequest {
        model,
        system_prompt: Some("You are a test."),
        messages: &messages,
        tools: &[],
        tool_choice: Default::default(),
        temperature: None,
        max_output_tokens: 2_000,
        reasoning: ReasoningRequest {
            enabled: thinking,
            control: ReasoningControl::Effort,
            effort: thinking.then_some("high"),
            budget_tokens: None,
            request_mode: ReasoningRequestMode::Auto,
            replay: ReasoningReplayMode::Auto,
        },
        tool_bridge: None,
        session_key: Some("verda-live-test"),
    };
    let (tx, mut rx) = mpsc::channel(512);
    let adapter = VerdaAdapter::new(config());
    let result = adapter.stream(request, tx, CancellationToken::new()).await;
    let mut text = String::new();
    let mut thinking_chars = 0;
    while let Ok(event) = rx.try_recv() {
        match event {
            AssistantEvent::TextDelta { delta } => text.push_str(&delta),
            AssistantEvent::Thinking { text, .. } => thinking_chars += text.len(),
            _ => {}
        }
    }
    (result.map(|_| ()), text, thinking_chars)
}

#[tokio::test]
#[ignore = "live: spends a few cents on a real Verda account"]
async fn a_dead_key_first_moves_the_chat_to_the_working_account() {
    let key = guard();
    accounts::add(
        AccountInput {
            name: Some("dead".into()),
            inference_key: Some("dc_this_key_does_not_exist_0000000000000000".into()),
            ..AccountInput::default()
        },
        AccountSource::Manual,
    )
    .unwrap();
    accounts::add(
        AccountInput {
            name: Some("working".into()),
            inference_key: Some(key),
            ..AccountInput::default()
        },
        AccountSource::Manual,
    )
    .unwrap();

    // First attempt goes to main ("dead"), is refused, and says who takes over.
    let (first, _, _) = ask(DEEPSEEK, true).await;
    let message = match first {
        Err(ApiError::AccountSwitched { message }) => message,
        other => panic!("expected a switch, got {other:?}"),
    };
    println!("switch line: {message}");
    assert!(message.contains("\u{201c}dead\u{201d}") && message.contains("\u{201c}working\u{201d}"));

    let store = accounts::load();
    let dead = store.accounts.iter().find(|a| a.name == "dead").unwrap();
    assert_eq!(dead.benches[0].reason, Reason::KeyRejected);

    // The retry the turn loop makes lands on "working", with thinking on.
    let (second, text, thought) = ask(DEEPSEEK, true).await;
    second.expect("the working account answers");
    println!("answer: {text:?}, thinking chars: {thought}");
    assert!(!text.trim().is_empty());
    assert!(thought > 0, "reasoning_effort high must make DeepSeek think");

    // Thinking off really is off.
    let (third, _, thought_off) = ask(DEEPSEEK, false).await;
    third.expect("answers with thinking off");
    assert_eq!(thought_off, 0, "reasoning_effort none must not think");
}

/// Kimi defaults to `max` thinking; Aurora's "thinking off" must still mean
/// off. Run with a key whose project has Kimi on. A project without it gets a
/// 403 `subscription_required`, which is reported instead.
#[tokio::test]
#[ignore = "live: spends a few cents on a real Verda account"]
async fn kimi_with_thinking_off_does_not_think() {
    let key = guard();
    accounts::add(
        AccountInput {
            name: Some("only".into()),
            inference_key: Some(key),
            ..AccountInput::default()
        },
        AccountSource::Manual,
    )
    .unwrap();
    let (result, text, thought) = ask(KIMI, false).await;
    match result {
        Ok(()) => {
            println!("kimi answer: {text:?}, thinking chars: {thought}");
            assert_eq!(thought, 0);
        }
        Err(err) => println!("kimi not usable on this key: {err}"),
    }
}

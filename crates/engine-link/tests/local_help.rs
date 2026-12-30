//! Typing help through the real word lists, and quick replies with nothing set
//! up. No model runs and nothing leaves this PC.

use aurora_engine_link::EngineLink;
use aurora_host::Host as _;
use serde_json::{json, Value};

#[test]
fn the_word_lists_fix_and_finish_words_and_no_model_is_asked_unasked() {
    let root = std::env::temp_dir().join(format!("aurora-local-help-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("a folder");
    std::env::set_var("AURORA_DATA_ROOT", root.join("data"));
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let (link, _events) = EngineLink::start().expect("engine");
    let call = |command: &str, args: Value| {
        runtime.block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
    };

    // Before the lists are read there is no help, and no error.
    let early = json!({ "word": "teh", "previous": "" });
    assert_eq!(call("typing_assist_correct", early.clone()), Value::Null);
    assert_eq!(call("typing_assist_ensure_ready", json!({})), json!(true));
    assert_eq!(call("typing_assist_correct", early), json!("the"));
    let found = call(
        "typing_assist_query",
        json!({ "textBeforeCaret": "I want to underst", "wantCompletion": true, "wantNextWord": false }),
    );
    let word = found["word"].as_str().expect("a word");
    assert!(word.starts_with("underst"), "{found}");
    assert_eq!(found["insert"].as_str(), word.strip_prefix("underst"), "{found}");
    call("typing_assist_learn", json!({ "previous": "to", "word": word }));
    call("typing_assist_undo_correct", json!({ "previous": "", "original": "teh" }));
    assert_eq!(call("typing_assist_correct", json!({ "word": "teh", "previous": "" })), Value::Null);
    call("typing_assist_flush", json!({}));

    // No quick reply model and no local one: nothing, never the chat's model.
    assert_eq!(call("native_suggest", json!({ "threadId": "none", "runId": "r" })), json!([]));
    // The folder may still be held by the engine; what is left is in temp.
    let _ = std::fs::remove_dir_all(&root);
}

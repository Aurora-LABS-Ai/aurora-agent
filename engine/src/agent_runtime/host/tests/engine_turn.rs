//! A turn the engine builds from `{thread, message, mode}` (`run_engine_turn`),
//! and the model the engine resolves reaching the API client.

use super::*;

/// A database with one provider (`oa`, key `sk-db`, model `gpt-5`) and
/// Settings pointing at it.
fn database_with_provider() -> Arc<std::sync::Mutex<crate::db::Database>> {
    let db = crate::db::Database::in_memory().expect("in-memory database");
    let provider: crate::db::LLMProvider = serde_json::from_value(serde_json::json!({
        "id": "oa",
        "name": "OpenAI",
        "nickname": null,
        "baseUrl": "https://api.example.com/v1",
        "apiKey": "sk-db",
        "model": "gpt-5",
        "contextWindow": 200000,
        "maxOutputTokens": 32000,
        "supportsToolStream": true,
        "enabled": true,
        "isCustom": true,
        "customHeaders": null,
        "customParams": null,
        "providerType": "openai",
        "defaultTemperature": null,
        "defaultMaxTokens": null,
        "requiresApiKey": true,
        "sortOrder": 0,
        "createdAt": "2026-10-28T00:00:00Z",
        "updatedAt": "2026-10-28T00:00:00Z"
    }))
    .expect("provider row");
    db.settings().save_provider(&provider).expect("save provider");
    let settings = crate::db::AppSettings {
        selected_model: "oa:gpt-5".into(),
        ..crate::db::AppSettings::default()
    };
    db.settings().save_app_settings(&settings).expect("save settings");
    Arc::new(std::sync::Mutex::new(db))
}

/// One engine turn in a project holding the golden rule files and a skill;
/// returns what was saved as the message's context, or why it did not run.
async fn attached_context(
    rules: Vec<String>,
    attach_skill: bool,
    extra_skill: Option<&str>,
    facts: Option<crate::agent_runtime::turn_build::context::MessageContextFacts>,
) -> Result<String, String> {
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = tempfile::tempdir().expect("workspace");
    let aurora = workspace.path().join(".aurora");
    let golden: serde_json::Value = serde_json::from_str(include_str!(
        "../../turn_build/golden/context/cases.json"
    ))
    .expect("cases.json");
    std::fs::create_dir_all(aurora.join("skills/react-perf")).expect("folders");
    for rule in golden["rules"].as_array().expect("rules") {
        let name = rule["filename"].as_str().expect("filename");
        std::fs::write(aurora.join(name), rule["content"].as_str().expect("content")).expect("rule");
    }
    std::fs::write(
        aurora.join("skills/react-perf/SKILL.md"),
        "---\ndescription: Fast renders.\n---\n\n# React\n\nUse memo.\n",
    )
    .expect("skill");
    let ws = workspace.path().to_string_lossy().into_owned();
    let key = crate::agent_runtime::turn_build::skills::load_all_skills(Some(&ws), None)[0]
        .storage_key
        .clone();

    let registry = Arc::new(
        AgentRegistry::new(Arc::new(MockApiFactory::from_api(replies("done"))), dir.path().to_path_buf())
            .with_settings_source(database_with_provider()),
    );
    let driver = TurnDriver::new(registry.clone(), Arc::new(MockEmitter::default()));
    let mut skills: Vec<String> = attach_skill.then_some(key).into_iter().collect();
    skills.extend(extra_skill.map(str::to_string));
    driver
        .run_engine_turn(EngineTurn {
            thread_id: "attached".into(),
            message: "go".into(),
            workspace: Some(ws),
            explicit_skill_keys: skills,
            attached_rule_files: rules,
            context: facts,
            ..Default::default()
        })
        .await
        .map_err(|error| error.to_string())?;
    let store = registry.require_store_for_thread("attached").expect("saved");
    let session = Session::load_from_path("attached", store.session_path("attached")).expect("session");
    Ok(session.messages()[0].aurora_context.clone().unwrap_or_default())
}

/// A rule and a skill attached: the model gets the rules block byte for byte
/// as today's window writes it, and the skill's `<required_skills>`.
#[tokio::test]
async fn an_engine_turn_carries_attached_rules_and_skills_like_the_window() {
    let window = include_str!("../../turn_build/golden/context/rules.txt");
    let context = attached_context(vec!["b-style.md".into(), "a-tests.md".into()], true, None, None)
        .await
        .expect("the turn runs");
    assert!(context.contains(window), "{context}");
    assert!(context.contains("<required_skills count=\"1\">"), "{context}");
    assert!(context.contains("`react-perf` — Fast renders."), "{context}");

    let plain = attached_context(Vec::new(), false, None, None).await.expect("the turn runs");
    assert!(!plain.contains("<project_rules>") && !plain.contains("<required_skills count="), "{plain}");

    // Facts given with nothing in them render nothing: the saved context is
    // the same, byte for byte, as when none were given.
    let empty = attached_context(Vec::new(), false, None, Some(Default::default()))
        .await
        .expect("the turn runs");
    assert_eq!(empty, plain);
}

/// What the client's facts hold reaches the model, as from the window.
#[tokio::test]
async fn an_engine_turn_carries_the_clients_own_facts() {
    let facts = crate::agent_runtime::turn_build::context::MessageContextFacts {
        open_files: vec!["E:/work/app.ts".into()],
        image_requested: true,
        ..Default::default()
    };
    let context = attached_context(Vec::new(), false, None, Some(facts)).await.expect("the turn runs");
    assert!(context.contains("<open_files count=\"1\">"), "{context}");
    assert!(context.contains("E:/work/app.ts"), "{context}");
}

#[tokio::test]
async fn an_attachment_that_cannot_be_read_stops_the_turn_with_its_name() {
    let missing =
        attached_context(vec!["gone.md".into()], false, None, None).await.expect_err("no such rule");
    assert!(missing.contains("gone.md") && missing.contains("nothing was sent"), "{missing}");
    let skill = attached_context(Vec::new(), false, Some("workspace:nothing"), None)
        .await
        .expect_err("no skill");
    assert!(skill.contains("workspace:nothing"), "{skill}");
}

fn replies(text: &str) -> Arc<MockApi> {
    Arc::new(MockApi::new(vec![TurnScript::Reply {
        events: vec![],
        result: Ok(turn_usage(assistant_text_msg(text), "end_turn")),
    }]))
}

/// The model test refuses a pick that is not set up, and tests a set-up one
/// with its own saved address (here a closed port, so nothing is sent out).
#[tokio::test]
async fn testing_a_saved_model_uses_its_own_settings_and_never_another() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = database_with_provider();
    {
        let db = db.lock().expect("database");
        let mut provider = db.settings().get_all_providers().expect("providers").remove(0);
        provider.base_url = "http://127.0.0.1:9/v1".into();
        db.settings().save_provider(&provider).expect("save provider");
    }
    let registry = Arc::new(
        AgentRegistry::new(Arc::new(MockApiFactory::from_api(replies("unused"))), dir.path().to_path_buf())
            .with_settings_source(db),
    );
    for pick in ["oa:not-a-model", "gone:gpt-5", "gpt-5"] {
        let refused = crate::agent_runtime::host::test_saved_model(&registry, pick.into()).await;
        assert!(refused.is_err(), "{pick}");
    }
    let report = crate::agent_runtime::host::test_saved_model(&registry, "oa:gpt-5".into())
        .await
        .expect("a report");
    assert!(!report.ok);
    assert!(report.url.starts_with("http://127.0.0.1:9/"), "{}", report.url);
}

/// `/compact` summarises a long chat with one request, and refuses or does
/// nothing without one when it cannot or need not.
#[tokio::test]
async fn compacting_a_chat_sends_one_request_and_only_when_it_can() {
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = tempfile::tempdir().expect("workspace");
    let api = Arc::new(MockApi::new(vec![
        TurnScript::Reply {
            events: vec![],
            result: Ok(turn_usage(assistant_text_msg("done"), "end_turn")),
        },
        TurnScript::Reply {
            events: vec![],
            result: Ok(turn_usage(assistant_text_msg("A summary of the earlier work."), "end_turn")),
        },
    ]));
    let registry = Arc::new(
        AgentRegistry::new(Arc::new(MockApiFactory::from_api(api.clone())), dir.path().to_path_buf())
            .with_settings_source(database_with_provider()),
    );
    let emitter = Arc::new(MockEmitter::default());
    let ask = |thread: &str, model: Option<&str>| EngineTurn {
        thread_id: thread.into(),
        workspace: Some(workspace.path().to_string_lossy().into_owned()),
        model: model.map(str::to_string),
        ..Default::default()
    };
    let calls = || api.calls.load(std::sync::atomic::Ordering::SeqCst);

    let nothing = crate::agent_runtime::host::engine_compact(registry.clone(), emitter.clone(), ask("never-made", None)).await;
    assert_eq!(nothing, Ok(None));
    assert!(registry.store_for_thread("never-made").expect("lookup").is_none(), "asking makes no chat");

    let mut first = ask("long", None);
    first.message = "go".into();
    TurnDriver::new(registry.clone(), emitter.clone()).run_engine_turn(first).await.expect("turn");
    let store = registry.require_store_for_thread("long").expect("saved");
    let session = registry.load_session_from_store("long", &store).expect("session");
    {
        let mut session = session.lock().await;
        for _ in 0..24 {
            session.append_message(ConversationMessage::user_text("old context ".repeat(6000), 1));
            session.append_message(assistant_text_msg("answer"));
        }
    }
    let refused = crate::agent_runtime::host::engine_compact(registry.clone(), emitter.clone(), ask("long", Some("gone:model"))).await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(calls(), 1, "refused before anything was sent");

    let done = crate::agent_runtime::host::engine_compact(registry.clone(), emitter.clone(), ask("long", Some("oa:gpt-5")))
        .await
        .expect("compacted");
    assert!(done.is_some());
    assert_eq!(calls(), 2);
}

/// `/suggest` asks the chat's model (or the saved quick-reply model) and
/// returns its replies. The model is a small server inside the test.
#[tokio::test]
async fn suggesting_replies_asks_the_named_model_only() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}/v1", listener.local_addr().expect("address"));
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut asked = vec![0u8; 65536];
            let _ = socket.read(&mut asked).await;
            let text = "1. Show me the diff first\n2. Run the tests now";
            let chunk = serde_json::json!({ "id": "x", "object": "chat.completion.chunk",
                "choices": [{ "index": 0, "delta": { "role": "assistant", "content": text }, "finish_reason": null }] });
            let end = serde_json::json!({ "id": "x", "object": "chat.completion.chunk",
                "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] });
            let body = format!("data: {chunk}\n\ndata: {end}\n\ndata: [DONE]\n\n");
            let answer = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    let db = database_with_provider();
    {
        let db = db.lock().expect("database");
        let mut provider = db.settings().get_all_providers().expect("providers").remove(0);
        provider.base_url = url;
        db.settings().save_provider(&provider).expect("save provider");
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = tempfile::tempdir().expect("workspace");
    let registry = Arc::new(
        AgentRegistry::new(Arc::new(MockApiFactory::from_api(replies("done"))), dir.path().to_path_buf())
            .with_settings_source(db),
    );
    TurnDriver::new(registry.clone(), Arc::new(MockEmitter::default()))
        .run_engine_turn(EngineTurn {
            thread_id: "suggest".into(),
            message: "fix the search box".into(),
            workspace: Some(workspace.path().to_string_lossy().into_owned()),
            ..Default::default()
        })
        .await
        .expect("turn");
    let refused = crate::agent_runtime::host::engine_suggest(registry.clone(), "suggest".into(), "gone:m".into(), "r0".into()).await;
    assert!(refused.is_err(), "{refused:?}");
    let replies = crate::agent_runtime::host::engine_suggest(registry, "suggest".into(), "oa:gpt-5".into(), "r1".into())
        .await
        .expect("replies");
    assert_eq!(replies, ["Show me the diff first", "Run the tests now"]);
}

/// The first turn of a new Aurora Chat conversation can stamp it deep
/// research; the stamp is what every later turn reads, so a later "no" (or
/// "yes" on an ordinary chat) changes nothing.
#[tokio::test]
async fn deep_research_is_stamped_on_a_new_chat_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let reply = || TurnScript::Reply {
        events: vec![],
        result: Ok(turn_usage(assistant_text_msg("answer"), "end_turn")),
    };
    let api = Arc::new(MockApi::new(vec![reply(), reply(), reply(), reply()]));
    let registry = Arc::new(
        AgentRegistry::new(Arc::new(MockApiFactory::from_api(api)), dir.path().to_path_buf())
            .with_settings_source(database_with_provider()),
    );
    let driver = TurnDriver::new(registry.clone(), Arc::new(MockEmitter::default()));
    let turn = |thread: &str, deep_research: bool| EngineTurn {
        thread_id: thread.into(),
        message: "look into it".into(),
        mode: Some(AgentExecutionMode::Chat),
        deep_research,
        ..Default::default()
    };
    for (thread, first, second, is_deep) in
        [("deep", true, false, true), ("quick", false, true, false)]
    {
        driver.run_engine_turn(turn(thread, first)).await.expect("first turn");
        driver.run_engine_turn(turn(thread, second)).await.expect("second turn");
        assert_eq!(registry.chat_store().is_deep_research(thread), is_deep, "{thread}");
        let meta = registry.chat_store().load_metadata(thread).expect("saved");
        // Stamping does not take the name the first message gives.
        assert_eq!(meta.title, "look into it", "{thread}");
    }
}

/// A saved chat of three turns, with a summary, a picture and a mid-turn
/// message in it, and the other files a conversation keeps.
struct Saved {
    registry: Arc<AgentRegistry>,
    api: Arc<MockApi>,
    folder: std::path::PathBuf,
    file: std::path::PathBuf,
    before: Vec<u8>,
    workspace: tempfile::TempDir,
    _dir: tempfile::TempDir,
}

async fn saved_chat() -> Saved {
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = tempfile::tempdir().expect("workspace");
    let reply = || TurnScript::Reply {
        events: vec![],
        result: Ok(turn_usage(assistant_text_msg("answer"), "end_turn")),
    };
    let api = Arc::new(MockApi::new(vec![reply(), reply()]));
    let registry = Arc::new(
        AgentRegistry::new(Arc::new(MockApiFactory::from_api(api.clone())), dir.path().to_path_buf())
            .with_settings_source(database_with_provider()),
    );
    TurnDriver::new(registry.clone(), Arc::new(MockEmitter::default()))
        .run_engine_turn(EngineTurn {
            thread_id: "sent".into(),
            message: "first".into(),
            workspace: Some(workspace.path().to_string_lossy().into_owned()),
            ..Default::default()
        })
        .await
        .expect("turn");
    let store = registry.require_store_for_thread("sent").expect("saved");
    let session = registry.load_session_from_store("sent", &store).expect("session");
    {
        let mut session = session.lock().await;
        let mut summary = assistant_text_msg("A summary of what came before.");
        summary.role = MessageRole::System;
        session.append_message(summary);
        session.append_message(ConversationMessage::user_text(
            "<aurora_image media_type=\"image/png\">aGk=</aurora_image> look at this",
            2,
        ));
        session.append_message(assistant_text_msg("working"));
        session.append_message(ConversationMessage::user_text("sent while it worked", 3));
        session.append_message(assistant_text_msg("done"));
        session.resync_journal().expect("saved");
    }
    let file = store.session_path("sent");
    let folder = file.parent().expect("folder").to_path_buf();
    for (name, content) in [("rich.jsonl", "{}\n"), ("todos.json", "[]"), ("prefix-blocks.json", "{}")] {
        if !folder.join(name).exists() {
            std::fs::write(folder.join(name), content).expect("sidecar");
        }
    }
    let before = std::fs::read(&file).expect("chat");
    Saved { registry, api, folder, file, before, workspace, _dir: dir }
}

impl Saved {
    fn turn(&self, words: &str, model: Option<&str>) -> EngineTurn {
        EngineTurn {
            thread_id: "sent".into(),
            message: words.into(),
            workspace: Some(self.workspace.path().to_string_lossy().into_owned()),
            model: model.map(str::to_string),
            ..Default::default()
        }
    }

    async fn stamp(&self) -> crate::agent_runtime::resend::ChatStamp {
        crate::agent_runtime::host::engine_chat_stamp(self.registry.clone(), "sent".into())
            .await
            .expect("stamp")
    }

    async fn resend(
        &self,
        from: usize,
        seen: crate::agent_runtime::resend::ChatStamp,
        model: Option<&str>,
    ) -> Result<(), String> {
        crate::agent_runtime::host::engine_resend(
            self.registry.clone(),
            Arc::new(MockEmitter::default()),
            self.turn("instead", model),
            from,
            seen,
        )
        .await
    }

    fn calls(&self) -> usize {
        self.api.calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The saved chat, byte for byte as it was, and nothing sent.
    fn untouched(&self, why: &str) {
        assert_eq!(std::fs::read(&self.file).expect("chat"), self.before, "{why}");
        assert_eq!(self.calls(), 1, "{why}: nothing was sent");
    }

    fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.file).expect("chat").lines().map(str::to_string).collect()
    }

    fn asides(&self) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(&self.folder)
            .expect("folder")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("conversation.before-resend-"))
            .map(|e| e.path())
            .collect()
    }
}

#[tokio::test]
async fn sending_again_swaps_the_chat_once_and_keeps_the_old_one() {
    let chat = saved_chat().await;
    let sidecars: Vec<Vec<u8>> = ["rich.jsonl", "todos.json", "prefix-blocks.json"]
        .map(|name| std::fs::read(chat.folder.join(name)).expect("sidecar"))
        .into();
    let old = chat.lines();
    // The person's second message: the one with the picture.
    chat.resend(1, chat.stamp().await, None).await.expect("sent again");
    let new = chat.lines();
    let kept = old.iter().position(|l| l.contains("look at this")).expect("the message");
    assert_eq!(new[..kept], old[..kept], "what stays is byte for byte, summary included");
    assert_eq!(new.len(), kept + 2, "the new message and its reply");
    assert!(new[kept].contains("\"instead\""), "{}", new[kept]);
    assert_eq!(chat.asides().len(), 1);
    assert_eq!(std::fs::read(&chat.asides()[0]).expect("aside"), chat.before);
    for (name, was) in ["rich.jsonl", "todos.json", "prefix-blocks.json"].iter().zip(sidecars) {
        assert_eq!(std::fs::read(chat.folder.join(name)).expect("sidecar"), was, "{name}");
    }
}

#[tokio::test]
async fn sending_again_refuses_without_changing_anything() {
    let chat = saved_chat().await;
    let seen = chat.stamp().await;
    let wrong_model = chat.resend(1, seen.clone(), Some("gone:model")).await;
    assert!(wrong_model.is_err(), "{wrong_model:?}");
    chat.untouched("a model that is not set up");
    let no_such = chat.resend(9, seen.clone(), None).await.expect_err("refused");
    assert!(no_such.contains("not in this chat"), "{no_such}");
    chat.untouched("a message that is not there");
    let mut stale = seen.clone();
    stale.messages -= 1;
    stale.sha256 = "0".repeat(64);
    let stale = chat.resend(1, stale, None).await.expect_err("refused");
    assert_eq!(stale, crate::agent_runtime::resend::CHANGED);
    chat.untouched("a chat that is not as it was seen");

    // Something else wrote to the file after it was shown.
    let mut outside = chat.before.clone();
    outside.extend_from_slice(b"{\"role\":\"user\",\"blocks\":[],\"timestamp\":9}\n");
    std::fs::write(&chat.file, &outside).expect("outside");
    assert!(chat.resend(1, seen, None).await.is_err());
    assert_eq!(std::fs::read(&chat.file).expect("chat"), outside, "their lines stay");
    assert!(chat.asides().is_empty());
}

/// The file changes between the first check and the swap: the turn itself
/// refuses, and does not write its own copy over the other one.
#[tokio::test]
async fn a_change_that_lands_after_the_first_check_still_stops_the_swap() {
    let chat = saved_chat().await;
    let seen = chat.stamp().await;
    let mut outside = chat.before.clone();
    outside.extend_from_slice(b"{\"role\":\"user\",\"blocks\":[],\"timestamp\":9}\n");
    std::fs::write(&chat.file, &outside).expect("outside");
    let mut request = make_request("turn-late", "sent", "instead");
    request.workspace_path = Some(chat.workspace.path().to_string_lossy().into_owned());
    let resend = Arc::new(crate::agent_runtime::resend::Resend::new(1, seen));
    let refused = TurnDriver::new(chat.registry.clone(), Arc::new(MockEmitter::default()))
        .run_turn_resending(request, resend.clone())
        .await
        .expect_err("refused");
    assert!(refused.to_string().contains("changed since it was shown"), "{refused}");
    assert!(!resend.happened());
    assert_eq!(std::fs::read(&chat.file).expect("chat"), outside);
    assert_eq!(chat.calls(), 1, "nothing was sent");
}

/// Another Aurora is in the middle of writing a line. The chat loads without
/// it, so the person's view and the stamp can both be from then: refused.
#[tokio::test]
async fn a_half_written_last_line_is_left_to_its_writer() {
    let chat = saved_chat().await;
    let mut half = chat.before.clone();
    half.extend_from_slice(b"{\"role\":\"assistant\",\"blo");
    std::fs::write(&chat.file, &half).expect("half");
    let seen = chat.stamp().await;
    let refused = chat.resend(1, seen.clone(), None).await.expect_err("refused");
    assert_eq!(refused, crate::agent_runtime::resend::HALF_WRITTEN);
    assert_eq!(std::fs::read(&chat.file).expect("chat"), half);

    // The turn itself refuses too, should the early check be passed.
    let resend = Arc::new(crate::agent_runtime::resend::Resend::new(1, seen.clone()));
    let mut request = make_request("turn-half", "sent", "instead");
    request.workspace_path = Some(chat.workspace.path().to_string_lossy().into_owned());
    let refused = TurnDriver::new(chat.registry.clone(), Arc::new(MockEmitter::default()))
        .run_turn_resending(request, resend)
        .await
        .expect_err("refused");
    assert!(refused.to_string().contains("still being written"), "{refused}");
    assert_eq!(std::fs::read(&chat.file).expect("chat"), half);

    // The writer finishes its line after the stamp was taken: a changed chat.
    let mut whole = half.clone();
    whole.extend_from_slice(b"cks\":[],\"timestamp\":9}\n");
    std::fs::write(&chat.file, &whole).expect("finished");
    let refused = chat.resend(1, seen, None).await.expect_err("refused");
    assert_eq!(refused, crate::agent_runtime::resend::CHANGED);
    assert_eq!(std::fs::read(&chat.file).expect("chat"), whole);
    assert!(chat.asides().is_empty());
    assert_eq!(chat.calls(), 1, "nothing was sent");
}

/// Another Aurora holds the chat's lock while it works on it.
#[tokio::test]
async fn a_chat_another_program_is_working_on_is_not_touched() {
    let chat = saved_chat().await;
    let seen = chat.stamp().await;
    let store = chat.registry.require_store_for_thread("sent").expect("saved");
    // Held through its own handle, as another program's would be.
    let held = crate::agent_runtime::host::run_lock::RunLock::acquire(&store, "sent").expect("lock");
    let refused = chat.resend(1, seen, None).await.expect_err("refused");
    assert!(refused.contains("running in another Aurora"), "{refused}");
    chat.untouched("locked by another engine");
    assert!(chat.asides().is_empty());
    drop(held);
}

/// The new reply showed nothing: an error, a refused key, no network, or an
/// empty answer. The old chat is back byte for byte, and one sentence says so.
#[tokio::test]
async fn a_resend_that_gets_no_reply_keeps_the_earlier_answer() {
    for failure in ["refused key", "no network", "empty reply"] {
        let chat = saved_chat().await;
        let seen = chat.stamp().await;
        chat.api.script.lock().expect("script").clear();
        for _ in 0..8 {
            chat.api.script.lock().expect("script").push(TurnScript::Reply {
                events: vec![],
                result: match failure {
                    "refused key" => Err(ApiError::Unauthorized("invalid api key".into())),
                    "no network" => Err(ApiError::Network("no network".into())),
                    _ => Ok(turn_usage(assistant_text_msg(""), "end_turn")),
                },
            });
        }
        let said = chat.resend(1, seen, None).await.expect_err("no reply");
        assert!(said.ends_with(". Your earlier answer is kept."), "{said}");
        assert!(!said.contains("invalid state"), "{said}");
        assert_eq!(std::fs::read(&chat.file).expect("chat"), chat.before, "{said}");
        assert!(!chat.folder.join("conversation.resend-unfinished.json").exists());
    }
}

/// Stop before anything shows: the same.
#[tokio::test]
async fn stopping_a_resend_before_it_shows_keeps_the_earlier_answer() {
    let chat = saved_chat().await;
    let registry = Arc::new(
        AgentRegistry::new(
            Arc::new(MockApiFactory::from_api(Arc::new(MockApi::cancel_blocker()))),
            chat._dir.path().to_path_buf(),
        )
        .with_settings_source(database_with_provider()),
    );
    let seen = chat.stamp().await;
    let mut turn = chat.turn("instead", None);
    turn.turn_id = Some("turn-stop".into());
    let running = tokio::spawn(crate::agent_runtime::host::engine_resend(
        registry.clone(),
        Arc::new(MockEmitter::default()),
        turn,
        1,
        seen,
    ));
    while !chat.folder.join("conversation.resend-unfinished.json").exists() {
        tokio::task::yield_now().await;
    }
    while !registry.cancel("turn-stop") {
        tokio::task::yield_now().await;
    }
    let said = running.await.expect("joined").expect_err("stopped");
    assert_eq!(said, "Stopped before a new reply began. Your earlier answer is kept.");
    assert_eq!(std::fs::read(&chat.file).expect("chat"), chat.before);
}

const KILL_DIR: &str = "AURORA_TEST_RESEND_KILL";

/// The child of the kill test: sends again against a model that never answers,
/// until its process is ended.
#[tokio::test]
#[ignore = "run by a_killed_resend_gives_the_earlier_answer_back"]
async fn resend_child_for_the_kill_test() {
    let Ok(dirs) = std::env::var(KILL_DIR) else { return };
    let (data, workspace) = dirs.split_once('|').expect("two folders");
    let registry = Arc::new(
        AgentRegistry::new(
            Arc::new(MockApiFactory::from_api(Arc::new(MockApi::cancel_blocker()))),
            data.into(),
        )
        .with_settings_source(database_with_provider()),
    );
    let seen = crate::agent_runtime::host::engine_chat_stamp(registry.clone(), "sent".into())
        .await
        .expect("stamp");
    let turn = EngineTurn {
        thread_id: "sent".into(),
        message: "instead".into(),
        workspace: Some(workspace.into()),
        ..Default::default()
    };
    let _ = crate::agent_runtime::host::engine_resend(registry, Arc::new(MockEmitter::default()), turn, 1, seen)
        .await;
}

/// A real end of the process after the new chat is in place and before any
/// reply: the next load gives the earlier answer back, once.
#[tokio::test]
async fn a_killed_resend_gives_the_earlier_answer_back() {
    let chat = saved_chat().await;
    let mark = chat.folder.join("conversation.resend-unfinished.json");
    let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--ignored",
            "--exact",
            "agent_runtime::host::tests::engine_turn::resend_child_for_the_kill_test",
            "--test-threads=1",
        ])
        .env(
            KILL_DIR,
            format!("{}|{}", chat._dir.path().display(), chat.workspace.path().display()),
        )
        .spawn()
        .expect("child");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !mark.exists() || std::fs::read(&chat.file).expect("chat") == chat.before {
        assert!(std::time::Instant::now() < deadline, "the child did not get there");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    child.kill().expect("killed");
    child.wait().expect("ended");
    assert_ne!(std::fs::read(&chat.file).expect("chat"), chat.before, "the kill left the new chat");

    let registry = Arc::new(
        AgentRegistry::new(
            Arc::new(MockApiFactory::from_api(replies("unused"))),
            chat._dir.path().to_path_buf(),
        )
        .with_settings_source(database_with_provider()),
    );
    let load = || crate::agent_runtime::host::engine_recover_resend(registry.clone(), "sent".into());
    assert!(load().await.expect("recovered"));
    assert_eq!(std::fs::read(&chat.file).expect("chat"), chat.before);
    assert!(!load().await.expect("once"), "only once");
}

/// Changed after the kill: nothing is touched, and the copy stays.
#[tokio::test]
async fn a_resend_mark_beside_a_changed_chat_touches_nothing() {
    let chat = saved_chat().await;
    let aside = chat.folder.join("conversation.before-resend-9999999999999.jsonl");
    std::fs::write(&aside, &chat.before).expect("aside");
    let mark = serde_json::json!({ "aside": aside.file_name().unwrap().to_string_lossy(),
        "written": { "messages": 1, "bytes": 1, "sha256": "00" } });
    std::fs::write(chat.folder.join("conversation.resend-unfinished.json"), mark.to_string()).expect("mark");
    let restored = crate::agent_runtime::host::engine_recover_resend(chat.registry.clone(), "sent".into())
        .await
        .expect("checked");
    assert!(!restored);
    assert_eq!(std::fs::read(&chat.file).expect("chat"), chat.before);
    assert!(aside.exists() && !chat.folder.join("conversation.resend-unfinished.json").exists());
}

/// Once a reply has something, it stands, even if the turn then fails.
#[tokio::test]
async fn a_resend_with_a_saved_tool_call_stands() {
    let chat = saved_chat().await;
    let seen = chat.stamp().await;
    let call = ContentBlock::ToolUse { id: "c1".into(), name: "workspace_tree".into(), input: serde_json::json!({}) };
    let mut message = assistant_text_msg("");
    message.blocks = vec![call];
    {
        let mut script = chat.api.script.lock().expect("script");
        script.clear();
        script.push(TurnScript::Reply { events: vec![], result: Ok(turn_usage(message, "tool_use")) });
        for _ in 0..4 {
            script.push(TurnScript::Reply { events: vec![], result: Err(ApiError::Network("gone".into())) });
        }
    }
    let said = chat.resend(1, seen, None).await.expect_err("the second request failed");
    assert!(!said.contains("kept"), "{said}");
    assert!(chat.lines().iter().any(|l| l.contains("workspace_tree")), "the new reply stands");
    assert!(!chat.folder.join("conversation.resend-unfinished.json").exists());
}

/// Disk full while writing the new file: the old chat stays whole.
#[tokio::test]
async fn a_new_chat_that_cannot_be_written_leaves_the_old_one() {
    let chat = saved_chat().await;
    // Nothing can be written where the new file goes.
    std::fs::create_dir(chat.folder.join("conversation.jsonl.tmp")).expect("in the way");
    let refused = chat.resend(1, chat.stamp().await, None).await.expect_err("refused");
    assert!(refused.contains("could not be saved, so nothing was changed"), "{refused}");
    chat.untouched("the new file could not be written");
}

/// Another program holds the chat open and will not let it be replaced.
#[cfg(windows)]
#[tokio::test]
async fn a_locked_chat_is_left_whole() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let chat = saved_chat().await;
    let seen = chat.stamp().await;
    // Others may read it, not write, rename or delete it.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&chat.file).expect("held");
    let refused = chat.resend(1, seen, None).await.expect_err("refused");
    assert!(refused.contains("nothing was changed"), "{refused}");
    drop(held);
    chat.untouched("the chat was locked");
}

/// Killed between writing the new file and putting it in place: the old chat
/// is what loads, and sending again works.
#[tokio::test]
async fn a_half_written_new_file_left_by_a_killed_program_is_ignored() {
    let chat = saved_chat().await;
    std::fs::write(chat.folder.join("conversation.jsonl.tmp"), b"{\"role\":\"us").expect("half");
    std::fs::write(chat.folder.join("conversation.before-resend-1.jsonl"), &chat.before).expect("old copy");
    let store = chat.registry.require_store_for_thread("sent").expect("saved");
    let loaded = store.load("sent").expect("loads").expect("a chat");
    assert_eq!(loaded.session.messages().len(), chat.lines().len());
    chat.untouched("killed before the swap");
    chat.resend(0, chat.stamp().await, None).await.expect("sent again");
    assert!(chat.lines()[0].contains("\"instead\""));
    // The copy from long ago went; this run's stays.
    assert_eq!(chat.asides().len(), 1);
    assert!(!chat.folder.join("conversation.before-resend-1.jsonl").exists());
}

#[tokio::test]
async fn an_engine_turn_runs_from_thread_and_message_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = tempfile::tempdir().expect("workspace");
    let api = replies("done");
    let factory = Arc::new(MockApiFactory::from_api(api.clone()));
    let registry = Arc::new(
        AgentRegistry::new(factory.clone(), dir.path().to_path_buf())
            .with_settings_source(database_with_provider()),
    );
    let emitter = Arc::new(MockEmitter::default());
    let driver = TurnDriver::new(registry.clone(), emitter.clone());

    driver
        .run_engine_turn(EngineTurn {
            thread_id: "engine-1".into(),
            message: "hello".into(),
            mode: None,
            workspace: Some(workspace.path().to_string_lossy().into_owned()),
            client: Some("web".into()),
            turn_id: None,
            model: None,
            process_report: None,
            ..Default::default()
        })
        .await
        .expect("the turn runs");

    let built = factory.built_with_snapshot();
    assert_eq!(built[0].api_key, "sk-db", "the key came from the database row");
    assert_eq!(built[0].model, "gpt-5");
    assert_eq!(api.last_model.lock().unwrap().as_deref(), Some("gpt-5"));
    let system = api.last_system.lock().unwrap().clone().unwrap_or_default();
    assert!(
        system.len() > 1_000,
        "the engine composed the system prompt ({} bytes)",
        system.len()
    );
    assert_eq!(emitter.snapshot_completes().len(), 1);

    // The conversation now exists in its project, pinned to the model.
    let store = registry.require_store_for_thread("engine-1").expect("saved");
    let meta = store.load_metadata("engine-1").expect("meta");
    assert_eq!(meta.model.as_deref(), Some("oa:gpt-5"));
    assert_eq!(meta.execution_mode, Some(AgentExecutionMode::Agent), "Settings' mode, recorded with the model");
}

/// A chat run in Plan from the terminal must open in the desktop app as
/// Plan: with no window to record the switch, the turn records it.
#[tokio::test]
async fn an_engine_turn_records_the_mode_it_ran_in() {
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = tempfile::tempdir().expect("workspace");
    let factory = Arc::new(MockApiFactory::from_api(replies("planned")));
    let registry = Arc::new(
        AgentRegistry::new(factory, dir.path().to_path_buf()).with_settings_source(database_with_provider()),
    );
    TurnDriver::new(registry.clone(), Arc::new(MockEmitter::default()))
        .run_engine_turn(EngineTurn {
            thread_id: "engine-plan".into(),
            message: "plan it".into(),
            mode: Some(AgentExecutionMode::Plan),
            workspace: Some(workspace.path().to_string_lossy().into_owned()),
            client: Some("terminal".into()),
            turn_id: None,
            model: None,
            process_report: None,
            ..Default::default()
        })
        .await
        .expect("the turn runs");
    let meta = registry
        .require_store_for_thread("engine-plan")
        .expect("saved")
        .load_metadata("engine-plan")
        .expect("meta");
    assert_eq!(meta.execution_mode, Some(AgentExecutionMode::Plan));
}

#[tokio::test]
async fn an_engine_turn_with_no_provider_is_refused_before_it_starts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = tempfile::tempdir().expect("workspace");
    let api = replies("never");
    let db = crate::db::Database::in_memory().expect("in-memory database");
    let registry = Arc::new(
        AgentRegistry::new(
            Arc::new(MockApiFactory::from_api(api.clone())),
            dir.path().to_path_buf(),
        )
        .with_settings_source(Arc::new(std::sync::Mutex::new(db))),
    );
    let driver = TurnDriver::new(registry, Arc::new(MockEmitter::default()));

    let error = driver
        .run_engine_turn(EngineTurn {
            thread_id: "engine-2".into(),
            message: "hello".into(),
            mode: None,
            workspace: Some(workspace.path().to_string_lossy().into_owned()),
            client: None,
            turn_id: None,
            model: None,
            process_report: None,
            ..Default::default()
        })
        .await
        .expect_err("nothing to run on");

    assert!(error.to_string().contains("no model to run on"), "{error}");
    assert_eq!(api.call_count(), 0);
}

/// The window's turn with the engine's model APPLIED (not a shadow): the API
/// client must be built from the database row, not from the snapshot the
/// window sent. It was built from the window's first, then the snapshot was
/// replaced, so the request named one provider and went to another.
#[tokio::test]
async fn an_applied_engine_model_reaches_the_api_client() {
    let dir = tempfile::tempdir().expect("tempdir");
    let factory = Arc::new(MockApiFactory::from_api(replies("ok")));
    let registry = Arc::new(
        AgentRegistry::new(factory.clone(), dir.path().to_path_buf())
            .with_settings_source(database_with_provider()),
    );
    let driver = TurnDriver::new(registry, Arc::new(MockEmitter::default()));

    let mut request = make_request("turn-applied", "applied-1", "hello");
    request.execution_mode = AgentExecutionMode::Chat;
    request.model_selection = Some("oa:gpt-5".into());
    request.engine_prompt = Some(crate::agent_runtime::ipc::EnginePromptRequest {
        model: Some(Default::default()),
        shadow: false,
        ..Default::default()
    });
    driver.run_turn(request).await.expect("the turn runs");

    let built = factory.built_with_snapshot();
    assert_eq!(built[0].api_key, "sk-db", "the client's `mock-key` snapshot was replaced first");
    assert_eq!(built[0].model, "gpt-5");
}

/// Alvan's chat on 2026-12-29: today's date stood in the system prompt, so at
/// midnight UTC the whole conversation left the provider's cache, and Claude
/// refused the thoughts written under the old one. A chat continued days later
/// sends the very bytes it began with; the message carries the real date.
#[tokio::test]
async fn a_conversation_continued_on_another_day_keeps_its_system_prompt() {
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = tempfile::tempdir().expect("workspace");
    let ask = |message: &str| EngineTurn {
        thread_id: "days".into(),
        message: message.into(),
        workspace: Some(workspace.path().to_string_lossy().into_owned()),
        ..Default::default()
    };
    let turn = |message: &'static str| {
        let api = replies("done");
        let registry = Arc::new(
            AgentRegistry::new(Arc::new(MockApiFactory::from_api(api.clone())), dir.path().to_path_buf())
                .with_settings_source(database_with_provider()),
        );
        let ask = ask(message);
        async move {
            TurnDriver::new(registry.clone(), Arc::new(MockEmitter::default()))
                .run_engine_turn(ask)
                .await
                .expect("the turn runs");
            let sent = api.last_system.lock().unwrap().clone().expect("a system prompt");
            (sent, registry.require_store_for_thread("days").expect("saved"))
        }
    };

    let (first, store) = turn("go").await;
    let today = chrono::Utc::now().date_naive();
    assert!(first.contains(&format!("Today's date: {today}")), "a new chat begins today");

    // The same chat, begun three days ago.
    let back = chrono::Duration::days(3);
    let log = store.session_path("days");
    let lines: Vec<String> = std::fs::read_to_string(&log)
        .expect("log")
        .lines()
        .map(|line| {
            let mut line: serde_json::Value = serde_json::from_str(line).expect("a message");
            let at = line["timestamp"].as_i64().expect("a time");
            line["timestamp"] = (at - back.num_milliseconds()).into();
            line.to_string() + "\n"
        })
        .collect();
    std::fs::write(&log, lines.concat()).expect("log");

    let began = today - back;
    let (second, _) = turn("and on").await;
    let (third, store) = turn("and on again").await;
    assert_eq!(second, first.replace(&today.to_string(), &began.to_string()), "only the day it began");
    assert_eq!(third, second, "the same bytes on every later message");

    let session = Session::load_from_path("days", store.session_path("days")).expect("session");
    let context = |at: usize| session.messages()[at].aurora_context.clone().unwrap_or_default();
    let now = chrono::Local::now().date_naive();
    assert!(context(2).contains(&format!("<current_date>\nToday is {now}.")), "{}", context(2));
}

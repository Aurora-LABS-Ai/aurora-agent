//! A console check of the engine link against the real Aurora data. Prints
//! counts and times only, never chat contents.
//!
//! `cargo +1.100.0 run --example check` lists and opens. `-- --models` also
//! names the configured DeepSeek Flash models. `-- --send [--on <provider>]`
//! creates a chat in an empty test folder, sends ONE short message to a
//! DeepSeek Flash model (it costs a little) and lets the reply finish, or
//! stops it part way with `--stop`.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use aurora_chat_model::{ChatEvent, Item, Prompt, PromptEvent, QuestionAnswer, ToolStatus};
use aurora_engine_link::{EngineLink, ModelChoice};
use aurora_host::Host;

const PROJECT: &str = r"E:\VOID-EDITOR\Aurora-Agent-IDE";
const WAIT: Duration = Duration::from_secs(120);
/// With `--stop`: how many pieces arrive before the turn is stopped.
const STOP_AFTER: usize = 20;

#[tokio::main]
async fn main() -> Result<()> {
    // Starting the engine starts every MCP server in `~/.aurora/mcp.json`.
    anyhow::ensure!(
        std::env::var_os("AURORA_ALLOW_REAL_ENGINE").is_some(),
        "not run: this starts the real engine and the person's MCP servers; \
         set AURORA_ALLOW_REAL_ENGINE=1 only with his yes"
    );
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    println!("pid {}", std::process::id());

    let t = Instant::now();
    let (link, events) = EngineLink::start()?;
    println!("engine started in {:?}", t.elapsed());

    for pass in ["first", "second"] {
        let t = Instant::now();
        let chats = link.chats(PROJECT).await?;
        println!("{pass} listing: {} chats in {:?}", chats.len(), t.elapsed());
    }

    let counts = link.message_counts(PROJECT).await?;
    let (longest, messages) = counts.iter().max_by_key(|c| c.1).context("the project has no chats")?;
    let t = Instant::now();
    let transcript = link.open_chat(PROJECT, longest).await?;
    let elapsed = t.elapsed();
    let count = |pick: fn(&Item) -> bool| transcript.items.iter().filter(|i| pick(i)).count();
    println!(
        "longest chat ({messages} messages): {} items in {elapsed:?} (user {}, reply {}, thinking {}, tool {})",
        transcript.items.len(),
        count(|i| matches!(i, Item::User { .. })),
        count(|i| matches!(i, Item::Assistant { .. })),
        count(|i| matches!(i, Item::Thinking { .. })),
        count(|i| matches!(i, Item::Tool { .. })),
    );

    let flash: Vec<ModelChoice> = link
        .models()
        .await?
        .into_iter()
        .filter(|m| {
            let name = format!("{} {}", m.selection, m.name).to_lowercase();
            name.contains("deepseek") && name.contains("flash")
        })
        .collect();
    if has("--models") {
        for m in &flash {
            println!("flash model: {} on {}", m.name, m.provider);
        }
    }
    if has("--send") {
        let on = args.iter().position(|a| a == "--on").and_then(|i| args.get(i + 1));
        let model = flash
            .iter()
            .find(|m| on.is_none_or(|p| m.provider.eq_ignore_ascii_case(p)))
            .context("no DeepSeek Flash model is configured there")?;
        send_one(&link, &events, model, has("--stop")).await?;
    }

    if has("--ask") {
        let on = args.iter().position(|a| a == "--on").and_then(|i| args.get(i + 1));
        let model = flash
            .iter()
            .find(|m| on.is_none_or(|p| m.provider.eq_ignore_ascii_case(p)))
            .context("no DeepSeek Flash model is configured there")?;
        ask_one(&link, &events, model).await?;
    }

    if has("--approve") {
        let on = args.iter().position(|a| a == "--on").and_then(|i| args.get(i + 1));
        let model = flash
            .iter()
            .find(|m| on.is_none_or(|p| m.provider.eq_ignore_ascii_case(p)))
            .context("no DeepSeek Flash model is configured there")?;
        let prompts = link.prompts();
        for allow in [false, true] {
            delete_one(&link, &events, &prompts, model, allow).await?;
        }
    }

    // What `@` lists for this project: how long the read takes, and the paths
    // written to the file named after the flag (for the composer's timing test).
    if let Some(at) = std::env::args().position(|a| a == "--files") {
        let t = Instant::now();
        let list = Host::call(&link, "explorer_list_files", serde_json::json!({ "root": PROJECT }))
            .await
            .map_err(anyhow::Error::msg)?;
        let paths: Vec<&str> = list["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).collect();
        println!("explorer_list_files: {} files, truncated {}, {} ms", paths.len(), list["truncated"], t.elapsed().as_millis());
        if let Some(out) = std::env::args().nth(at + 1) {
            std::fs::write(out, paths.join("\n"))?;
        }
    }

    if has("--host") {
        // Read-only commands; only counts and error texts are printed.
        for (command, args) in [
            ("get_app_settings", serde_json::json!({})),
            ("list_recent_workspaces", serde_json::json!({ "limit": 1 })),
            ("thread_list_summaries", serde_json::json!({ "workspaceRoot": PROJECT })),
            ("no_such_command", serde_json::json!({})),
        ] {
            let outcome = match Host::call(&link, command, args).await {
                Ok(serde_json::Value::Array(rows)) => format!("{} rows", rows.len()),
                Ok(serde_json::Value::Object(fields)) => format!("{} fields", fields.len()),
                Ok(_) => "a value".to_string(),
                Err(error) => format!("error: {error}"),
            };
            println!("host {command}: {outcome}");
        }
    }

    // Let the MCP servers that auto-start come up, so closing has something to close.
    tokio::time::sleep(Duration::from_secs(8)).await;
    println!("child processes before closing: {}", children()?);
    let t = Instant::now();
    drop(link);
    println!("closed in {:?}", t.elapsed());
    tokio::time::sleep(Duration::from_secs(1)).await;
    println!("child processes after closing: {}", children()?);
    Ok(())
}

async fn send_one(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    model: &ModelChoice,
    stop: bool,
) -> Result<()> {
    println!("model: {} on {}", model.name, model.provider);
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(r"target\check-project");
    std::fs::create_dir_all(&folder)?;
    let folder = folder.to_string_lossy().into_owned();
    let chat = link.new_chat(&folder).await?;

    let words = if stop {
        "Write the numbers 1 to 2000, one per line. Use no tools."
    } else {
        "Write the numbers 1 to 30, one per line. Use no tools."
    };
    let sent = Instant::now();
    let turn = link.send(&folder, &chat, words, &model.selection).await?;

    let (mut pieces, mut bytes, mut stopped) = (0usize, 0usize, None);
    loop {
        let event = tokio::time::timeout(WAIT, events.recv()).await.context("no event for two minutes")??;
        let text = match &event {
            ChatEvent::TextDelta { text, .. } => Some(text),
            ChatEvent::ItemUpsert { item: Item::Assistant { markdown: text, .. } | Item::Thinking { text, .. }, .. } => Some(text),
            _ => None,
        };
        if let Some(text) = text {
            if pieces == 0 {
                println!("first piece after {:?}", sent.elapsed());
            }
            pieces += 1;
            bytes += text.len();
            if stop && pieces == STOP_AFTER {
                stopped = Some(Instant::now());
                link.stop(&turn).await?;
            }
        }
        match event {
            ChatEvent::TurnFinished { turn_id, .. } if turn_id == turn => break,
            ChatEvent::TurnFailed { turn_id, error, .. } if turn_id == turn => {
                anyhow::bail!("the turn failed: {error}");
            }
            _ => {}
        }
    }
    println!("ended after {:?}: {pieces} pieces, {bytes} bytes", sent.elapsed());
    if let Some(at) = stopped {
        println!("stop to end: {:?}", at.elapsed());
    }
    let saved = link.open_chat(&folder, &chat).await?;
    println!("the test chat reopened: {} items", saved.items.len());
    Ok(())
}

/// Ask the model to delete a file this check made, in its own test folder,
/// and allow or refuse. Whether it asks at all is the person's tool setting.
async fn delete_one(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    prompts: &async_channel::Receiver<PromptEvent>,
    model: &ModelChoice,
    allow: bool,
) -> Result<()> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(r"target\check-project");
    std::fs::create_dir_all(&folder)?;
    let name = if allow { "allowed.txt" } else { "refused.txt" };
    std::fs::write(folder.join(name), "made by the engine check")?;
    let root = folder.to_string_lossy().into_owned();
    let chat = link.new_chat(&root).await?;
    let words = format!("Delete the file {name} with the delete_path tool. Do nothing else, and do not retry.");
    let turn = link.send(&root, &chat, &words, &model.selection).await?;
    let mut asked = false;
    loop {
        tokio::select! {
            prompt = prompts.recv() => {
                if let PromptEvent::Open { prompt: Prompt::Approval { tool_use_id, tool, .. }, .. } = prompt? {
                    asked = true;
                    println!("asked to allow: {tool}; answering {}", if allow { "allow" } else { "refuse" });
                    link.answer_approval(&tool_use_id, allow).await?;
                }
            }
            event = tokio::time::timeout(WAIT, events.recv()) => match event.context("no event for two minutes")?? {
                ChatEvent::TurnFinished { turn_id, .. } if turn_id == turn => break,
                ChatEvent::TurnFailed { turn_id, error, .. } if turn_id == turn => {
                    anyhow::bail!("the turn failed: {error}");
                }
                _ => {}
            }
        }
    }
    println!("asked: {asked}; {name} is still there: {}", folder.join(name).exists());
    Ok(())
}

/// An item's kind and id; no contents.
fn key(item: &Item) -> String {
    match item {
        Item::User { id, .. } => format!("user:{id}"),
        Item::Assistant { id, .. } => format!("reply:{id}"),
        Item::Thinking { id, .. } => format!("thought:{id}"),
        Item::Tool { id, name, .. } => format!("tool:{name}:{}", &id[id.len().saturating_sub(4)..]),
        Item::Event { id, .. } => format!("event:{id}"),
        Item::Request { id, events, .. } => format!("request:{id}/{events}"),
    }
}

/// A turn that must ask a question: it is shown here and answered with the
/// first option.
async fn ask_one(
    link: &EngineLink,
    events: &async_channel::Receiver<ChatEvent>,
    model: &ModelChoice,
) -> Result<()> {
    println!("model: {} on {}", model.name, model.provider);
    let prompts = link.prompts();
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(r"target\check-project");
    std::fs::create_dir_all(&folder)?;
    let folder = folder.to_string_lossy().into_owned();
    let chat = link.new_chat(&folder).await?;
    let words = "Call the ask_question tool once to ask me to pick Red or Blue. \
                 After my answer, reply with only the colour. Use no other tool.";
    let turn = link.send(&folder, &chat, words, &model.selection).await?;

    let open = tokio::time::timeout(WAIT, prompts.recv()).await.context("no question arrived")??;
    let PromptEvent::Open { prompt: Prompt::Questions { tool_use_id, questions, .. }, .. } = open else {
        anyhow::bail!("expected a question, got something else");
    };
    let first = questions.first().context("a question")?;
    let option = first.options.first().context("an option")?;
    println!("question card: {} question(s), {} option(s)", questions.len(), first.options.len());
    let answer = QuestionAnswer {
        question_id: first.id.clone(),
        selected: vec![option.id.clone()],
        text: String::new(),
    };
    link.answer_questions(&tool_use_id, Some(vec![answer])).await?;
    println!("answered");
    println!("card closed: {}", matches!(prompts.recv().await?, PromptEvent::Closed { .. }));

    // The live items' ids and kinds, to compare with the reopened chat's.
    let mut live: Vec<String> = Vec::new();
    loop {
        match tokio::time::timeout(WAIT, events.recv()).await.context("no event for two minutes")?? {
            ChatEvent::ItemUpsert { item, .. } => {
                let key = key(&item);
                if !live.contains(&key) {
                    live.push(key);
                }
            }
            ChatEvent::TurnFinished { turn_id, .. } if turn_id == turn => break,
            ChatEvent::TurnFailed { turn_id, error, .. } if turn_id == turn => {
                anyhow::bail!("the turn failed: {error}");
            }
            _ => {}
        }
    }
    let saved = link.open_chat(&folder, &chat).await?;
    let reopened: Vec<String> = saved.items.iter().map(key).collect();
    println!("live items:     {}", live.join(" "));
    println!("reopened items: {}", reopened.join(" "));
    let ran = saved.items.iter().any(|i| matches!(i, Item::Tool { status: ToolStatus::Done, .. }));
    let replied = saved.items.iter().any(|i| matches!(i, Item::Assistant { markdown, .. } if markdown.contains(&option.label)));
    println!("turn finished; the call is saved as done: {ran}; the reply names the answer: {replied}");
    Ok(())
}

/// Processes whose parent is this one, not counting the counter itself.
fn children() -> Result<String> {
    let script = format!(
        "$c = @(Get-CimInstance Win32_Process -Filter 'ParentProcessId={}' | Where-Object {{ $_.ProcessId -ne $PID -and $_.Name -ne 'conhost.exe' }}); \"$($c.Count) $(($c.Name) -join ', ')\"",
        std::process::id()
    );
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output()?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

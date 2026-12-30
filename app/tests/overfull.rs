//! Makes the two data folders of `DOCS/native-window/sweep.md`: `overfull`
//! (more, and longer, than anyone has) and `empty`. Through the real engine,
//! into the folder named by `AURORA_OVERFULL`; nothing of the person's is read
//! or written, no server in it is switched on, and its one provider address
//! answers nothing. Run the window on it with `--data <folder>`.
//!
//! `AURORA_OVERFULL=<folder> cargo +1.100.0 test --test overfull -- --ignored --nocapture`

use std::path::{Path, PathBuf};

use aurora_engine_link::EngineLink;
use aurora_host::Host;
use aurora_models::sample;
use pollster::block_on;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const SHORT: &str = "Short";

/// Five letters, a hundred and twenty, and one unbroken word of two hundred.
fn name(kind: &str, n: usize) -> String {
    match n % 4 {
        0 => format!("{kind} {n:02} with a long name that goes on and on past what any row was made to hold, and then keeps going a little further still"),
        1 => format!("{SHORT} {n}"),
        2 => format!("{kind}-{n:02}-{}", "unbrokenword".repeat(17)),
        _ => format!("{kind} number {n:02} of the made-up set"),
    }
}

fn call(link: &EngineLink, command: &str, args: Value) -> Value {
    block_on(link.call(command, args)).unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn write(path: &Path, words: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
    std::fs::write(path, words).expect("written");
}

/// The engine's own name for a project's folder of chats
/// (`agent_runtime/project_dir.rs`): the same, or the engine does not find
/// them when it is asked for one project.
fn slug(root: &str) -> String {
    let normalized = root.replace('\\', "/").to_lowercase();
    let mut name: String = normalized
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if name.len() > 120 {
        name.truncate(111);
        name.push('-');
        for byte in &Sha256::digest(normalized.as_bytes())[..4] {
            name.push_str(&format!("{byte:02x}"));
        }
    }
    name
}

fn message(role: &str, at: i64, text: &str, n: usize) -> String {
    json!({"event_id": format!("e{n}-{at}"), "role": role,
        "blocks": [{"type": "text", "text": text}], "timestamp": at})
    .to_string()
}

fn chat(data: &Path, root: &str, id: &str, title: &str, turns: usize, at: i64) {
    let table = {
        let head: String = (1..=14).map(|c| format!("| Column {c} ")).collect();
        let rule = "|---".repeat(14);
        let row: String = (1..=14).map(|c| format!("| value {c} of this row ")).collect();
        format!("{head}|\n{rule}|\n{row}|\n{row}|\n")
    };
    let long = "A made-up sentence that fills the line and wraps to the next one. ".repeat(12);
    let lines: Vec<String> = (0..turns)
        .flat_map(|turn| {
            let at = at + turn as i64 * 1_000;
            let asked = if turn == 0 {
                title.to_string()
            } else if turn % 7 == 3 {
                format!("Question {turn}: {}", "unbrokenword".repeat(17))
            } else {
                format!("Question {turn}: {long}")
            };
            let said = if turn % 5 == 0 {
                format!("Here is a wide table.\n\n{table}\nAnd a path: `src/{}file.rs`.", "deeper/".repeat(12))
            } else {
                format!("Answer {turn}.\n\n- {long}\n- {long}")
            };
            [
                message("user", at, &asked, turn * 2),
                message("assistant", at + 500, &said, turn * 2 + 1),
            ]
        })
        .collect();
    let project = data.join("projects").join(slug(root));
    write(
        &project.join("project.json"),
        &json!({"workspaceRoot": root, "createdAt": "2026-12-01T00:00:00Z",
            "lastOpenedAt": "2026-12-01T00:00:00Z"})
        .to_string(),
    );
    let folder = project.join(id);
    write(&folder.join("conversation.jsonl"), &(lines.join("\n") + "\n"));
    write(
        &folder.join("meta.json"),
        &json!({"threadId": id, "workspaceRoot": root, "title": title,
            "createdAt": "2026-12-01T00:00:00Z",
            "updatedAt": format!("2026-12-{:02}T{:02}:00:00Z", 1 + at % 20, at % 24)})
        .to_string(),
    );
}

#[test]
#[ignore = "makes the sweep's data: set AURORA_OVERFULL to the folder"]
fn make_the_overfull_data() {
    let Some(out) = std::env::var_os("AURORA_OVERFULL").map(PathBuf::from) else {
        panic!("set AURORA_OVERFULL to the folder to make");
    };
    let out = std::path::absolute(out).expect("an absolute path");
    for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        std::env::set_var(proxy, "http://127.0.0.1:9");
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    std::fs::create_dir_all(out.join("empty")).expect("empty");
    let root = out.join("overfull");
    assert!(!root.exists(), "{} is there already: name a new folder", root.display());
    let data = root.join("data");
    std::env::set_var("AURORA_DATA_ROOT", &data);
    let (link, _events) = EngineLink::start().expect("engine");

    // 40 providers, 60 models in the first.
    for p in 0..40 {
        let id = format!("made-up-{p:02}");
        let mut row = sample::provider(&id, &name("Provider", p), "not-a-real-key", true);
        row["baseUrl"] = json!("http://127.0.0.1:9/v1");
        call(&link, "save_provider", json!({ "provider": row }));
        let models = if p == 0 { 60 } else { 1 + p % 3 };
        for m in 0..models {
            let mut model = sample::model(&id, &format!("model-{m:02}"), m as i32);
            model["name"] = json!(name("Model", m));
            model["supportsVision"] = json!(m % 2 == 0);
            call(&link, "upsert_provider_model", json!({ "model": model }));
        }
    }
    // 8 instruction sets with long names.
    let sets: Vec<Value> = (0..8)
        .map(|n| {
            json!({"id": format!("set-{n}"), "name": name("Instruction set", n),
                "text": "A made-up instruction. ".repeat(200)})
        })
        .collect();
    call(
        &link,
        "save_app_settings_entries",
        json!({ "entries": [
            ["selectedModel", "made-up-00:model-00"],
            ["agentExecutionMode", "agent"],
            ["globalInstructionProfiles", sets],
            ["activeGlobalInstructionProfileId", "set-0"],
            ["globalInstructions", "A made-up instruction."],
        ] }),
    );
    // 30 MCP servers, none switched on: nothing can start.
    let mcp = call(&link, "mcp_get_config_path", Value::Null);
    let mcp = PathBuf::from(mcp.as_str().expect("a path"));
    assert!(mcp.starts_with(&root), "the MCP file is the made-up one");
    let servers: serde_json::Map<String, Value> = (0..30)
        .map(|n| {
            (name("server", n).replace(' ', "-"),
             json!({"command": "made-up-program-that-is-not-there", "args": ["--long", "x".repeat(120)],
                "enabled": false, "autoStart": false}))
        })
        .collect();
    write(&mcp, &json!({ "mcpServers": servers }).to_string());
    // 80 skills.
    let skills = call(&link, "get_global_skills_path", Value::Null);
    let skills = PathBuf::from(skills.as_str().expect("a path"));
    assert!(skills.starts_with(&root), "the skills folder is the made-up one");
    for n in 0..80 {
        write(
            &skills.join(format!("skill-{n:02}")).join("SKILL.md"),
            &format!("---\nname: {}\ndescription: {}\n---\nA made-up skill.\n",
                name("skill", n), name("What it does", n + 1)),
        );
    }
    // 25 projects, 60 chats; one folder 12 deep, one chat of 400 turns.
    let mut chats = 0;
    let mut first: Option<(String, String)> = None;
    for p in 0..25 {
        let mut folder = root.join("work");
        if p == 2 {
            for level in 1..=12 {
                folder = folder.join(format!("level-{level:02}-folder"));
            }
        }
        let leaf = match p % 3 {
            0 => format!("project-{p:02}-with-a-rather-long-folder-name-for-a-row-to-hold"),
            1 => format!("p{p:02}"),
            _ => format!("made-up-project-{p:02}"),
        };
        folder = folder.join(leaf);
        std::fs::create_dir_all(folder.join(".aurora")).expect("project");
        write(&folder.join("package.json"), &json!({"name": "made-up", "scripts":
            (0..20).map(|s| (format!("script-{s:02}-{}", if s % 4 == 0 { "with-a-very-long-name-indeed-and-more" } else { "a" }),
                json!("echo made up"))).collect::<serde_json::Map<_, _>>()}).to_string());
        write(&folder.join(".aurora").join("rule-with-a-long-file-name-for-the-list.md"), "A made-up rule.");
        let path = folder.to_string_lossy().into_owned();
        let mine = if p == 0 { 24 } else if p < 7 { 3 } else { 1 };
        for c in 0..mine {
            if chats == 60 {
                break;
            }
            let turns = if p == 0 && c == 0 { 400 } else { 3 };
            let id = format!("00000000-0000-4000-8000-{chats:012}");
            if first.is_none() {
                first = Some((path.clone(), id.clone()));
            }
            chat(&data, &path, &id, &name("Chat", c), turns, (chats as i64) * 100_000 + 1_798_000_000_000);
            chats += 1;
        }
    }
    // The long chat of the first project: 40 checklist steps, 15 sub-agents.
    let (first, long_chat) = first.expect("the first project");
    let thread = data.join("projects").join(slug(&first)).join(&long_chat);
    let steps: Vec<Value> = (0..40)
        .map(|n| {
            json!({"id": n.to_string(), "content": name("Step", n), "description": "",
                "activeForm": name("Doing step", n),
                "status": if n < 12 { "completed" } else if n == 12 { "in_progress" } else { "pending" }})
        })
        .collect();
    write(&thread.join("todos.json"), &json!({ "items": steps }).to_string());
    for n in 0..15 {
        let agent = format!("agent_{n:08}");
        let folder = thread.join("agents").join(&agent);
        write(
            &folder.join("agent.json"),
            &json!({"agentId": agent, "parentThreadId": long_chat, "agentType": "general",
                "name": name("Agent", n), "description": name("Look into", n + 1),
                "prompt": "A made-up task.", "background": true,
                "status": if n % 3 == 0 { "completed" } else if n % 3 == 1 { "failed" } else { "killed" },
                "createdAt": "2026-12-01T00:00:00Z", "updatedAt": "2026-12-01T00:05:00Z",
                "endedAt": "2026-12-01T00:05:00Z", "result": "A made-up result. ".repeat(40),
                "error": (n % 3 == 1).then(|| "made up: it failed for a long reason ".repeat(8))})
            .to_string(),
        );
        write(
            &folder.join("conversation.jsonl"),
            &(message("user", 1_798_000_000_000, "A made-up task.", n) + "\n"
                + &message("assistant", 1_798_000_001_000, "Done.", n + 100) + "\n"),
        );
    }
    // The side panel open on 14 tabs, the long chat shown.
    let tab = |kind: &str, title: String, key: &str| {
        json!({"kind": kind, "title": title, "key": key, "parent": null, "surface": null})
    };
    let mut tabs: Vec<Value> = ["Files", "Terminal", "Canvas", "Review", "Agents", "Phone"]
        .iter()
        .map(|kind| tab(kind, (*kind).to_string(), ""))
        .collect();
    for n in 0..4 {
        tabs.push(tab("Project", name("Project tab", n), &first));
        tabs.push(tab("Session", name("Chat tab", n + 1), &format!("00000000-0000-4000-8000-{n:012}")));
    }
    write(
        &root.join("window").join("side-panel.json"),
        &json!({"tabs": tabs, "active": 4, "width": 0.36, "terminal_zoom": 0}).to_string(),
    );
    write(
        &root.join("window").join("native-layout.json"),
        &json!({"chatsOpen": true, "panelOpen": true, "page": "home", "chat": long_chat,
            "root": first, "projects": {}})
        .to_string(),
    );
    println!("OVERFULL {}", root.display());
    println!("EMPTY {}", out.join("empty").display());
    println!("chats: {chats}");
}

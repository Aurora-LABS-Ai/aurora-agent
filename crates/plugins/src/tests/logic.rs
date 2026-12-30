//! What can be checked without a window.

use std::collections::BTreeMap;

use serde_json::json;

use super::server;
use crate::directory::DIRECTORY;
use crate::form::{self, Typed};
use crate::model::{self, IssueKind, Scope, Server, Transport};
use crate::secrets::{self, MASK};
use crate::skills::{playbook, scope_key};

fn parsed(value: serde_json::Value) -> Server {
    serde_json::from_value(value).unwrap()
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn secrets_in_arguments_and_addresses_are_masked() {
    let args = words(&[
        "-y",
        "tool",
        "--access-token",
        "made-up-token-123",
        "--api-key=made-up-key-456",
        "postgres://ada:made-up-pass@db.example.test/app",
    ]);
    let shown = secrets::mask_args(&args).join(" ");
    for secret in ["made-up-token-123", "made-up-key-456", "made-up-pass"] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
    }
    assert!(shown.contains("ada:••••••@db.example.test/app"));
    let url = secrets::mask_url("https://x.example.test/mcp?api_key=made-up&page=2");
    assert_eq!(url, format!("https://x.example.test/mcp?api_key={MASK}&page=2"));
}

#[test]
fn saving_an_edit_keeps_what_was_masked() {
    let old = parsed(server(
        "notes",
        "connected",
        json!({ "args": ["--token", "made-up-token-123", "a folder"], "env": { "API_KEY": "made-up-key-456" } }),
    ))
    .config;
    let mut typed = Typed::of(&old);
    assert!(!typed.args.contains("made-up-token-123") && !typed.env.contains("made-up-key-456"));
    // Untouched boxes keep the saved values, spaces inside an argument included.
    assert_eq!(typed.over(&old).unwrap().args, old.args);
    assert_eq!(typed.over(&old).unwrap().env, old.env);
    typed.args.push_str(" --verbose");
    typed.env.push_str("\nDEBUG=1");
    let saved = typed.over(&old).unwrap();
    assert!(saved.args.contains(&"made-up-token-123".to_string()));
    assert_eq!(saved.env["API_KEY"], "made-up-key-456");
    assert_eq!(saved.env["DEBUG"], "1");
    // A mask under a new name has nothing to stand for.
    typed.env = format!("OTHER={MASK}");
    assert!(typed.over(&old).is_err());
}

#[test]
fn an_error_never_echoes_a_key() {
    let config = parsed(server(
        "notes",
        "error",
        json!({ "headers": { "Authorization": "Bearer made-up-token-123" } }),
    ))
    .config;
    let text = secrets::scrub("401 for made-up-token-123", &config);
    assert_eq!(text, format!("401 for {MASK}"));
}

#[test]
fn pasted_json_becomes_servers_as_today_reads_it() {
    let configs = form::import(
        r#"{"mcpServers":{"a":{"command":"npx","args":["-y","x"]},"b":{"httpUrl":"https://b.example.test/mcp"}}}"#,
        Scope::Project,
    )
    .unwrap();
    assert_eq!(configs.len(), 2);
    assert_eq!(configs[0].transport, Transport::Stdio);
    assert_eq!(configs[1].transport, Transport::Http);
    assert!(configs[1].enabled && configs[1].auto_approve && !configs[1].auto_start);
    assert_eq!(configs[1].scope, Scope::Project);
    assert!(form::import("{}", Scope::Global).is_err());
    assert!(form::import("nope", Scope::Global).unwrap_err().starts_with("Invalid JSON"));
    let typed = Typed {
        env: "A=1\nbad\n =2\nB = two = 2".into(),
        ..Typed::default()
    };
    let expected = BTreeMap::from([("A".into(), "1".into()), ("B".into(), "two = 2".into())]);
    assert_eq!(typed.config(Scope::Global).env, expected);
}

#[test]
fn what_needs_attention() {
    let servers: Vec<Server> = [
        server("one", "connected", json!({ "args": ["x"] })),
        server("two", "connected", json!({ "args": ["x"] })),
        server("mcp-1700000000000-abc123def", "disconnected", json!({})),
        server("broken", "error", json!({})),
    ]
    .into_iter()
    .map(parsed)
    .collect();
    let issues = model::issues(&servers);
    assert_eq!(issues["one"].message, "Same command as two");
    assert_eq!(issues["mcp-1700000000000-abc123def"].kind, IssueKind::Unnamed);
    assert_eq!(issues["broken"].message, "Could not start");
    assert_eq!(
        model::split_error("No.\n\nThe server's last output:\nline"),
        Some(("No.".into(), Some("line".into())))
    );
}

#[test]
fn directory_entries_fill_the_form_and_know_when_they_are_installed() {
    let filesystem = DIRECTORY.iter().find(|e| e.id == "filesystem").unwrap();
    assert!(filesystem.typed().args.ends_with("{{FOLDER}}"));
    assert!(filesystem.note().starts_with("Replace {{FOLDER}} with "));
    let installed = parsed(server(
        "files",
        "connected",
        json!({ "args": ["-y", "@modelcontextprotocol/server-filesystem", "C:\\x"] }),
    ));
    assert!(filesystem.installed([&installed.config]));
    let sentry = DIRECTORY.iter().find(|e| e.id == "sentry").unwrap();
    assert!(!sentry.installed([&installed.config]));
}

#[test]
fn skills_are_filed_as_the_engine_files_them() {
    assert_eq!(scope_key(Some("C:\\Work\\App\\")), "c:/work/app");
    assert_eq!(scope_key(None), "__global__");
    assert_eq!(playbook("---\nname: a\n---\nDo this.\n"), "Do this.");
    assert_eq!(playbook("No front matter"), "No front matter");
}

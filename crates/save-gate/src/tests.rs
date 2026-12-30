use std::sync::atomic::{AtomicBool, Ordering};

use aurora_host::FakeHost;
use rusqlite::Connection;
use serde_json::json;

use super::*;

const READS: &[&str] = &["get_app_settings", "mcp_get_config_path"];

struct Made {
    gate: SaveGate,
    host: Arc<FakeHost>,
    running: Arc<AtomicBool>,
    day: Arc<Mutex<NaiveDate>>,
    root: tempfile::TempDir,
}

fn made() -> Made {
    let root = tempfile::tempdir().expect("folder");
    let places = Places::under(root.path());
    std::fs::create_dir_all(places.database.parent().expect("parent")).expect("data");
    let db = Connection::open(&places.database).expect("database");
    db.execute_batch("CREATE TABLE app_settings (key TEXT, value TEXT); INSERT INTO app_settings VALUES ('theme', 'dark');")
        .expect("made-up rows");
    let mcp = root.path().join("mcp.json");
    std::fs::write(&mcp, r#"{"mcpServers":{}}"#).expect("mcp");
    let host = Arc::new(FakeHost::new());
    host.answer("mcp_get_config_path", json!(mcp.to_string_lossy()));
    host.answer("get_app_settings", json!({}));
    for write in WRITES {
        host.answer(write, json!(null));
    }
    let running = Arc::new(AtomicBool::new(false));
    let day = Arc::new(Mutex::new(NaiveDate::from_ymd_opt(2026, 12, 20).expect("day")));
    let (asked, told) = (running.clone(), day.clone());
    let gate = SaveGate::new(host.clone(), READS, places)
        .with_clock(move || asked.load(Ordering::SeqCst), move || *told.lock().expect("day"));
    Made { gate, host, running, day, root }
}

fn call(made: &Made, command: &str, args: Value) -> Result<Value, String> {
    pollster::block_on(made.gate.call(command, args))
}

fn save(made: &Made) -> Result<Value, String> {
    call(made, "save_app_settings_entries", json!({ "entries": [["theme", "light"]] }))
}

fn saved(made: &Made) -> usize {
    made.host.calls().iter().filter(|c| c.command == "save_app_settings_entries").count()
}

fn copies(made: &Made) -> Vec<String> {
    let folder = made.root.path().join("backups").join("settings");
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn nothing_is_saved_while_the_other_aurora_runs_and_it_is_asked_each_time() {
    let made = made();
    assert_eq!(made.gate.why_not(), None);
    assert!(save(&made).is_ok());
    made.running.store(true, Ordering::SeqCst);
    assert_eq!(save(&made), Err(CLOSE_THE_OTHER.to_string()));
    assert!(call(&made, "get_app_settings", json!({})).is_ok(), "reading goes on");
    made.running.store(false, Ordering::SeqCst);
    assert!(save(&made).is_ok());
    assert_eq!(saved(&made), 2);
}

#[test]
fn the_first_save_of_a_day_copies_the_settings_and_a_few_days_are_kept() {
    let made = made();
    assert!(copies(&made).is_empty());
    save(&made).expect("saved");
    save(&made).expect("saved");
    assert_eq!(copies(&made), ["2026-12-20"]);
    let day = made.root.path().join("backups").join("settings").join("2026-12-20");
    let copy = Connection::open(day.join("aurora.db")).expect("the copy opens");
    let theme: String = copy
        .query_row("SELECT value FROM app_settings WHERE key = 'theme'", [], |r| r.get(0))
        .expect("row");
    assert_eq!(theme, "dark");
    // Windows will not delete a folder whose database is still open.
    drop(copy);
    assert_eq!(std::fs::read_to_string(day.join("mcp.json")).expect("mcp"), r#"{"mcpServers":{}}"#);
    for later in 21..=27 {
        *made.day.lock().expect("day") = NaiveDate::from_ymd_opt(2026, 12, later).expect("day");
        save(&made).expect("saved");
    }
    assert_eq!(copies(&made), ["2026-12-23", "2026-12-24", "2026-12-25", "2026-12-26", "2026-12-27"]);
}

#[test]
fn a_failed_copy_stops_the_save_and_says_so() {
    let made = made();
    std::fs::write(Places::under(made.root.path()).database, b"not a database").expect("broken");
    let refused = save(&made).expect_err("refused");
    assert!(refused.starts_with("Nothing was saved: the copy"), "{refused}");
    assert_eq!(saved(&made), 0);
    assert!(!copies(&made).iter().any(|name| name.starts_with("2026")));
}

/// Around the message box's host: sends pass at any time, saves are held to
/// the same rules as a page's.
#[test]
fn beside_a_sending_host_only_the_saves_are_held() {
    let mut made = made();
    let places = Places::under(made.root.path());
    let (asked, told) = (made.running.clone(), made.day.clone());
    made.gate = SaveGate::beside(made.host.clone(), places)
        .with_clock(move || asked.load(Ordering::SeqCst), move || *told.lock().expect("day"));
    made.host.answer("agent_queue_message", json!(null));
    made.running.store(true, Ordering::SeqCst);
    assert!(call(&made, "agent_queue_message", json!({})).is_ok(), "sending goes on");
    assert_eq!(save(&made), Err(CLOSE_THE_OTHER.to_string()));
    assert_eq!(saved(&made), 0);
    assert!(copies(&made).is_empty(), "a refused save makes no copy");
    made.running.store(false, Ordering::SeqCst);
    save(&made).expect("saved");
    assert_eq!(copies(&made), ["2026-12-20"]);
}

#[test]
fn only_named_saves_pass_a_page_held_by_the_gate_alone() {
    let made = made();
    for command in [
        "codex_reset_use",
        "codex_auth_login",
        "codex_account_remove",
        "antigravity_account_remove",
        "antigravity_quota_get",
        "verda_overview",
        "anthropic_console_account",
        "claude_code_account_set_main",
        "modal_save_workspace",
        "provider_test_model",
        "provider_test_pick",
        "mcp_check_command",
        "shell_execute",
        "save_all_providers",
    ] {
        assert_eq!(call(&made, command, json!({})), Err(REFUSED.to_string()), "{command}");
    }
    assert!(made.host.calls().is_empty(), "none of them reached the engine");
}

/// The Providers page's host lets sign-ins and account actions through: each waits like any
/// save: none runs past the check.
#[test]
fn an_account_action_a_host_lets_through_still_waits_for_the_other_aurora() {
    let root = tempfile::tempdir().expect("folder");
    let places = Places::under(root.path());
    std::fs::create_dir_all(places.database.parent().expect("parent")).expect("data");
    Connection::open(&places.database)
        .expect("database")
        .execute_batch("CREATE TABLE app_settings (key TEXT, value TEXT);")
        .expect("tables");
    for command in ACCOUNT_WRITES {
        assert!(!WRITES.contains(command), "{command} is in both lists");
        let inner = Arc::new(FakeHost::new());
        inner.answer(command, json!(null));
        let running = Arc::new(AtomicBool::new(true));
        let asked = running.clone();
        let gate = SaveGate::beside(inner.clone(), places.clone())
            .with_clock(move || asked.load(Ordering::SeqCst), || {
                NaiveDate::from_ymd_opt(2026, 12, 20).expect("day")
            });
        let refused = pollster::block_on(gate.call(command, json!({})));
        assert_eq!(refused, Err(CLOSE_THE_OTHER.to_string()), "{command}");
        assert!(inner.calls().is_empty(), "{command}");
    }
}

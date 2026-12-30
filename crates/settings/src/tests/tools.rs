use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
use gpui_kit::TestAppContext;
use serde_json::{json, Value};

use super::{database, engine, open_on, Db};
use crate::PageId;

const PAGE: PageId = PageId::Tools;

fn shells(db: Db) -> (Arc<FakeHost>, Arc<Mutex<Db>>) {
    let (host, db) = engine(db);
    let registry = json!({ "version": 1, "profiles": [
        { "id": "git", "kind": "bash", "label": "Git Bash", "path": "C:/Git/bin/bash.exe",
          "enabled": true, "source": "manual", "health": { "state": "ready" } },
    ] });
    let answer = registry.clone();
    host.answer_with("shell_profiles_get", move |_| Ok(answer.clone()));
    host.answer("shell_profiles_set_enabled", registry.clone());
    host.answer("shell_profiles_remove", json!({ "version": 1, "profiles": [] }));
    host.answer("get_all_tool_settings", json!([
        { "toolName": "shell_execute", "approvalMode": "auto", "updatedAt": "x" },
    ]));
    host.answer("set_tool_approval", Value::Null);
    (host, db)
}

#[gpui_kit::test]
fn opening_it_writes_nothing_and_scans_nothing(cx: &mut TestAppContext) {
    let (host, db) = shells(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    assert_eq!(f.calls("shell_profiles_get").len(), 1);
    assert!(f.calls("shell_profiles_scan").is_empty());
    assert!(f.calls("set_tool_approval").is_empty());
    assert!(f.calls("save_app_settings_entries").is_empty());
}

#[gpui_kit::test]
fn one_tool_is_written_at_a_time(cx: &mut TestAppContext) {
    let (host, db) = shells(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("group-shell");
    f.pick("shell_spawn", 2);
    assert_eq!(
        f.calls("set_tool_approval"),
        [json!({ "toolName": "shell_spawn", "approvalMode": "deny" })]
    );
}

#[gpui_kit::test]
fn set_all_writes_only_the_ones_that_differ(cx: &mut TestAppContext) {
    let (host, db) = shells(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("group-shell");
    f.click("all-shell-auto");
    assert_eq!(
        f.calls("set_tool_approval"),
        [json!({ "toolName": "shell_spawn", "approvalMode": "auto" })]
    );
}

#[gpui_kit::test]
fn a_refused_approval_says_why(cx: &mut TestAppContext) {
    let (host, db) = shells(database());
    host.fail("set_tool_approval", "database is locked");
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("group-shell");
    f.pick("shell_spawn", 0);
    let (problem, _) = f.row(PAGE, "Start Background Process").unwrap();
    assert_eq!(problem.as_deref(), Some("Could not save this: database is locked"));
}

#[gpui_kit::test]
fn the_access_scope_writes_the_old_switch_too(cx: &mut TestAppContext) {
    let (host, db) = shells(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.pick("access", 2);
    assert_eq!(
        f.calls("save_app_settings_entries"),
        [json!({ "entries": [["workspaceAccess", "full"], ["allowOutsideWorkspace", true]] })]
    );
}

#[gpui_kit::test]
fn removing_a_shell_asks_first(cx: &mut TestAppContext) {
    let (host, db) = shells(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("shell-remove-git");
    assert!(f.calls("shell_profiles_remove").is_empty());
    f.click("confirm-action");
    assert_eq!(f.calls("shell_profiles_remove"), [json!({ "id": "git" })]);
}

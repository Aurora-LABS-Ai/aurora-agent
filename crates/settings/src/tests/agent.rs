use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
use gpui_kit::TestAppContext;
use serde_json::{json, Value};

use super::{database, engine, open, open_on, Db, Fixture};
use crate::PageId;

const PAGE: PageId = PageId::Agent;

/// The engine with a code index for one project that keeps its settings.
fn indexed(db: Db) -> (Arc<FakeHost>, Arc<Mutex<Db>>, Arc<Mutex<Value>>) {
    let (host, db) = engine(db);
    let settings = Arc::new(Mutex::new(json!({
        "enabled": true, "autoBuild": true, "searchResults": 8, "searchBytes": 24000,
        "excludedFolders": [], "somethingNewer": 1,
    })));
    let saved = settings.clone();
    host.answer_with("code_index_build_status", move |_| {
        Ok(json!({
            "index": { "built": true, "files": 3, "symbols": 9, "refs": 12, "cacheBytes": 2048,
                        "buildMs": 1500, "reusedFiles": 2, "skippedGenerated": 0, "skippedDirs": [] },
            "settings": saved.lock().unwrap().clone(),
            "job": null,
        }))
    });
    let saved = settings.clone();
    host.answer_with("code_index_save_settings", move |args| {
        *saved.lock().unwrap() = args["settings"].clone();
        Ok(Value::Null)
    });
    host.answer(
        "code_index_list_folders",
        json!({ "totalFiles": 3, "folders": [{ "path": "src", "files": 2 }] }),
    );
    host.answer("code_index_start_build", Value::Null);
    host.answer(
        "code_index_list_storage",
        json!([{ "projectId": "p1", "workspace": "C:/demo", "bytes": 2048, "updatedAt": null,
                  "building": false, "workspaceExists": true }]),
    );
    host.answer("code_index_delete_storage", Value::Null);
    (host, db, settings)
}

fn workspace(f: &mut Fixture, root: &str) {
    let view = f.page.clone();
    f.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.set_workspace(Some(root.to_string()), cx)
        })
    });
    f.cx.run_until_parked();
}

#[gpui_kit::test]
fn opening_the_agent_page_writes_nothing(cx: &mut TestAppContext) {
    let (host, db, _) = indexed(database());
    let mut f = open_on(host, db, None, cx);
    workspace(&mut f, "C:/demo");
    f.show(PAGE, "general");
    f.show(PAGE, "code-index");
    assert!(!f.calls("code_index_build_status").is_empty());
    let writes: Vec<String> = f
        .writes()
        .into_iter()
        .filter(|c| c.as_str() != "code_index_list_storage")
        .collect();
    assert_eq!(writes, Vec::<String>::new());
}

#[gpui_kit::test]
fn a_subagent_switch_and_browser_switch_write_their_keys(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert("browserTools".into(), json!(true));
    let mut f = open(db, None, cx);
    f.show(PAGE, "general");
    f.click("browser-tools");
    f.click("subagents");
    assert_eq!(
        f.calls("save_app_settings_entries"),
        [
            json!({ "entries": [["browserTools", false]] }),
            json!({ "entries": [["subagentsEnabled", true]] }),
        ]
    );
}

#[gpui_kit::test]
fn switching_a_set_on_writes_the_list_the_id_and_the_old_text(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert(
        "globalInstructionProfiles".into(),
        json!([{ "id": "a", "name": "Default", "text": "be brief" }]),
    );
    db.app.insert("activeGlobalInstructionProfileId".into(), json!(""));
    db.app.insert("globalInstructions".into(), json!(""));
    let mut f = open(db, None, cx);
    f.show(PAGE, "general");
    f.click("gi-active");
    let saved = f.db.lock().unwrap().app.clone();
    assert_eq!(saved["activeGlobalInstructionProfileId"], json!("a"));
    assert_eq!(saved["globalInstructions"], json!("be brief"));
}

#[gpui_kit::test]
fn a_new_set_is_added_and_named(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    f.show(PAGE, "general");
    f.click("gi-add");
    let saved = f.db.lock().unwrap().app["globalInstructionProfiles"].clone();
    assert_eq!(saved.as_array().unwrap().len(), 2);
    assert_eq!(saved[1]["name"], json!("Persona 2"));
}

#[gpui_kit::test]
fn the_index_switch_sends_every_setting_back(cx: &mut TestAppContext) {
    let (host, db, settings) = indexed(database());
    let mut f = open_on(host, db, None, cx);
    workspace(&mut f, "C:/demo");
    f.show(PAGE, "code-index");
    f.click("index-enabled");
    assert_eq!(
        *settings.lock().unwrap(),
        json!({
            "enabled": false, "autoBuild": true, "searchResults": 8, "searchBytes": 24000,
            "excludedFolders": [], "somethingNewer": 1,
        })
    );
}

#[gpui_kit::test]
fn unticking_a_folder_saves_then_builds(cx: &mut TestAppContext) {
    let (host, db, settings) = indexed(database());
    let mut f = open_on(host, db, None, cx);
    workspace(&mut f, "C:/demo");
    f.show(PAGE, "code-index");
    f.click("index-folder-src");
    assert!(f.calls("code_index_save_settings").is_empty(), "not saved until asked");
    f.click("folders-save");
    assert_eq!(settings.lock().unwrap()["excludedFolders"], json!(["src"]));
    assert_eq!(f.calls("code_index_start_build"), [json!({ "workspacePath": "C:/demo" })]);
}

#[gpui_kit::test]
fn a_refused_index_save_says_why_and_does_not_build(cx: &mut TestAppContext) {
    let (host, db, _) = indexed(database());
    host.fail("code_index_save_settings", "read only folder");
    let mut f = open_on(host, db, None, cx);
    workspace(&mut f, "C:/demo");
    f.show(PAGE, "code-index");
    f.click("index-folder-src");
    f.click("folders-save");
    assert!(f.calls("code_index_start_build").is_empty());
    let (problem, _) = f.row(PAGE, "Save folders").unwrap();
    assert_eq!(problem.as_deref(), Some("read only folder"));
}

#[gpui_kit::test]
fn deleting_an_index_asks_first(cx: &mut TestAppContext) {
    let (host, db, _) = indexed(database());
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "code-index");
    f.click("index-list");
    f.click("delete-p1");
    assert!(f.calls("code_index_delete_storage").is_empty());
    f.click("confirm-action");
    assert_eq!(
        f.calls("code_index_delete_storage"),
        [json!({ "projectId": "p1" })]
    );
}

use std::sync::{Arc, Mutex};

use aurora_host::FakeHost;
use gpui_kit::TestAppContext;
use serde_json::{json, Value};

use super::{database, engine, open_on, Db};
use crate::PageId;

const PAGE: PageId = PageId::Lights;

fn settings() -> Value {
    let moment = |kind: &str| {
        json!({ "kind": kind, "enabled": true, "target": { "kind": "all" },
                "colour": "#2f90eb", "effect": "solid" }) // theme-exempt: made-up strip data
    };
    json!({
        "featureEnabled": true, "enabled": true,
        "strips": [{ "id": "strip-1", "name": "Middle", "address": "AA:BB" }],
        "quietHours": { "enabled": false, "start": "22:00", "end": "07:00" },
        "moments": [moment("needsYou"), moment("done")],
        "live": { "streamBreathe": false, "streamStrips": { "kind": "all" },
                  "background": false, "backgroundStrips": { "kind": "all" },
                  "contextGauge": false, "contextStrips": { "kind": "all" } },
    })
}

fn lit() -> (Arc<FakeHost>, Arc<Mutex<Db>>) {
    let mut db = database();
    db.lights = true;
    let (host, db) = engine(db);
    let view = json!({ "settings": settings(), "status": { "available": true, "problem": null,
        "strips": [{ "id": "strip-1", "state": "connected" }] } });
    let answer = view.clone();
    host.answer_with("lights_get", move |_| Ok(answer.clone()));
    host.answer_with("lights_save_settings", move |args| {
        Ok(json!({ "settings": args["settings"], "status": view["status"] }))
    });
    host.answer("lights_scan", json!([{ "address": "CC:DD", "name": null, "rssi": -60 }]));
    host.answer("lights_identify", Value::Null);
    host.answer("lights_test", Value::Null);
    (host, db)
}

#[gpui_kit::test]
fn a_remembered_lights_page_survives_the_first_read(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("aurora-settings-lamp-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("settings-view.json"), r#"{"page":"lights"}"#).unwrap();
    let (host, db) = lit();
    let f = open_on(host, db, Some(folder.clone()), cx);
    let page = f.page.clone();
    assert_eq!(f.cx.update(|_, cx| page.read(cx).page()), PageId::Lights);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[gpui_kit::test]
fn opening_it_neither_saves_nor_scans(cx: &mut TestAppContext) {
    let (host, db) = lit();
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    assert_eq!(f.calls("lights_get").len(), 1);
    assert!(f.calls("lights_save_settings").is_empty());
    assert!(f.calls("lights_scan").is_empty());
}

#[gpui_kit::test]
fn a_switch_sends_every_setting_back(cx: &mut TestAppContext) {
    let (host, db) = lit();
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("moment-done");
    let mut expected = settings();
    expected["moments"][1]["enabled"] = json!(false);
    assert_eq!(f.calls("lights_save_settings"), [json!({ "settings": expected })]);
}

#[gpui_kit::test]
fn a_found_strip_is_added(cx: &mut TestAppContext) {
    let (host, db) = lit();
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("lights-scan");
    f.click("add-strip-0");
    let saved = f.calls("lights_save_settings");
    assert_eq!(
        saved[0]["settings"]["strips"][1],
        json!({ "id": "strip-2", "name": "Strip 2", "address": "CC:DD" })
    );
}

#[gpui_kit::test]
fn removing_a_strip_asks_first(cx: &mut TestAppContext) {
    let (host, db) = lit();
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("remove-strip-1");
    assert!(f.calls("lights_save_settings").is_empty());
    f.click("confirm-action");
    assert_eq!(f.calls("lights_save_settings")[0]["settings"]["strips"], json!([]));
}

#[gpui_kit::test]
fn a_refused_save_says_why_and_shows_what_is_saved(cx: &mut TestAppContext) {
    let (host, db) = lit();
    host.fail("lights_save_settings", "adapter gone");
    let mut f = open_on(host, db, None, cx);
    f.show(PAGE, "");
    f.click("lights-enabled");
    let (problem, _) = f.row(PAGE, "Lights").unwrap();
    assert_eq!(problem.as_deref(), Some("Could not save: adapter gone"));
    assert_eq!(f.calls("lights_get").len(), 2);
}

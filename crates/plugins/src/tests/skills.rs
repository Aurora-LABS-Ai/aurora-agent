use gpui_kit::TestAppContext;
use serde_json::json;

use super::open;
use crate::Tab;

#[gpui_kit::test]
fn equipping_saves_only_the_toggles_of_this_project(cx: &mut TestAppContext) {
    let mut page = open(Vec::new(), cx);
    page.db
        .lock()
        .unwrap()
        .app
        .insert("skillToggles".into(), json!({ "d:/other": { "x": true } }));
    page.cx.update(|_, cx| page.page.update(cx, |p, cx| p.show(Tab::Skills, cx)));
    page.click(("equip", 0usize));
    let saved = page.db.lock().unwrap().app["skillToggles"].clone();
    assert_eq!(saved["d:/other"], json!({ "x": true }));
    assert_eq!(
        saved["c:/work/piano-roll"],
        json!({ "workspace:c:/work/piano-roll/.aurora/skills/tidy/skill.md": true })
    );
    assert_eq!(page.calls("save_app_settings_entries").len(), 1);
}

#[gpui_kit::test]
fn a_refused_save_says_why_and_changes_nothing(cx: &mut TestAppContext) {
    let mut page = open(Vec::new(), cx);
    page.host
        .fail("save_app_settings_entries", "This window cannot save yet.");
    page.cx.update(|_, cx| page.page.update(cx, |p, cx| p.show(Tab::Skills, cx)));
    page.click("skills-on");
    let (notice, on) = page
        .page
        .read_with(page.cx, |p, _| (p.skills.notice.clone(), p.skills.on));
    assert_eq!(notice.as_deref(), Some("Could not save this: This window cannot save yet."));
    assert!(on);
}

#[gpui_kit::test]
fn deleting_a_skill_asks_then_takes_its_folder_and_its_switches(cx: &mut TestAppContext) {
    let mut page = open(Vec::new(), cx);
    page.host.answer("delete_path", json!(null));
    let key = "workspace:c:/work/piano-roll/.aurora/skills/tidy/skill.md";
    page.db.lock().unwrap().app.insert(
        "skillToggles".into(),
        json!({ "c:/work/piano-roll": { key: true }, "d:/other": { key: true, "x": true } }),
    );
    page.cx.update(|_, cx| page.page.update(cx, |p, cx| p.show(Tab::Skills, cx)));
    page.click("delete-skill");
    assert!(page.calls("delete_path").is_empty(), "asked first");
    page.click("confirm-action");
    assert_eq!(
        page.calls("delete_path"),
        [json!({ "path": "c:/work/piano-roll/.aurora/skills/tidy" })]
    );
    let saved = page.db.lock().unwrap().app["skillToggles"].clone();
    assert_eq!(saved, json!({ "c:/work/piano-roll": {}, "d:/other": { "x": true } }));
}

#[gpui_kit::test]
fn a_refused_delete_says_why(cx: &mut TestAppContext) {
    let mut page = open(Vec::new(), cx);
    page.host.fail("delete_path", "Close the other Aurora.");
    page.cx.update(|_, cx| page.page.update(cx, |p, cx| p.show(Tab::Skills, cx)));
    page.click("delete-skill");
    page.click("confirm-action");
    let notice = page.page.read_with(page.cx, |p, _| p.skills.notice.clone());
    assert_eq!(notice.as_deref(), Some("Could not delete “Tidy”: Close the other Aurora."));
    assert!(page.calls("save_app_settings_entries").is_empty());
}

#[gpui_kit::test]
fn skills_follow_the_project_without_starting_its_servers(cx: &mut TestAppContext) {
    let page = open(Vec::new(), cx);
    let before = page.calls("mcp_set_workspace").len();
    page.cx.update(|_, cx| {
        page.page
            .update(cx, |p, cx| p.set_skills_project(Some("D:\\other".into()), cx))
    });
    page.cx.run_until_parked();
    assert_eq!(page.calls("mcp_set_workspace").len(), before);
    assert_eq!(page.calls("native_prompt_catalog").last().unwrap()["root"], "D:\\other");
}

/// While changes are refused, Refresh asks for the list and rereads nothing.
#[gpui_kit::test]
fn refresh_while_locked_does_not_reread(cx: &mut TestAppContext) {
    let page = open(Vec::new(), cx);
    page.cx.update(|_, cx| {
        page.page.update(cx, |p, cx| {
            p.set_look_only(Some("Close the other.".into()), cx);
            p.load_servers(true, cx);
        })
    });
    page.cx.run_until_parked();
    assert!(page.calls("mcp_load_servers").is_empty());
}

/// Both lists' right side stands in the middle of its room in a wide window,
/// the name on the same edges as what is under it.
#[gpui_kit::test]
fn the_chosen_one_stands_in_the_middle(cx: &mut TestAppContext) {
    use gpui_kit::size;
    let page = open(Vec::new(), cx);
    let (wide, high) = (aurora_theme::WINDOW_WIDTH * 2., aurora_theme::WINDOW_HEIGHT);
    let room = wide - aurora_theme::RAIL_MAX_WIDTH;
    for tab in [Tab::Skills, Tab::Mcp] {
        page.cx.update(|_, cx| page.page.update(cx, |p, cx| p.show(tab, cx)));
        page.cx.simulate_resize(size(wide, high));
        page.cx.run_until_parked();
        let head = page.cx.debug_bounds("sheet-head").unwrap();
        let body = page.cx.debug_bounds("sheet-body").unwrap();
        assert_eq!((head.left(), head.right()), (body.left(), body.right()), "{tab:?}");
        let middle = aurora_theme::RAIL_MAX_WIDTH + room / 2.;
        // Off by half the margin that stands only on the right.
        assert!((body.center().x - middle).abs() <= room * 0.005, "{tab:?} {body:?}");
        assert!(body.left() - aurora_theme::RAIL_MAX_WIDTH > room * 0.1, "{tab:?} {body:?}");
    }
    page.cx.update(|_, cx| page.page.update(cx, |p, cx| p.show(Tab::Skills, cx)));
    page.cx.run_until_parked();
    assert!(page.cx.debug_bounds("skill-lead").is_some());
}

#[gpui_kit::test]
fn a_skill_opens_and_reads_its_file(cx: &mut TestAppContext) {
    let mut page = open(Vec::new(), cx);
    page.cx.update(|_, cx| page.page.update(cx, |p, cx| p.show(Tab::Skills, cx)));
    page.click(("skill", 0usize));
    assert_eq!(
        page.calls("read_file_content")[0]["path"],
        "c:/work/piano-roll/.aurora/skills/tidy/skill.md"
    );
    assert!(page.shown("equip-open"));
}

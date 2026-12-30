use gpui_kit::TestAppContext;

use super::{database, open};
use crate::PageId;

#[gpui_kit::test]
fn escape_clears_the_search(cx: &mut TestAppContext) {
    let f = open(database(), None, cx);
    let view = f.page.clone();
    f.cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_query("chapter", window, cx))
    });
    f.cx.run_until_parked();
    assert_eq!(f.cx.update(|_, cx| view.read(cx).query(cx)), "chapter");
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    assert_eq!(f.cx.update(|_, cx| view.read(cx).query(cx)), "");
}

#[gpui_kit::test]
fn a_search_result_is_the_control_itself(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    let view = f.page.clone();
    f.cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_query("chapters", window, cx))
    });
    f.cx.run_until_parked();
    f.click("chapters");
    assert_eq!(
        f.calls("save_app_settings_entries"),
        [serde_json::json!({ "entries": [["transcriptChapters", true]] })]
    );
    // The heading of the result opens its page.
    f.click("result-preferences");
    assert_eq!(f.cx.update(|_, cx| view.read(cx).query(cx)), "");
    assert_eq!(f.cx.update(|_, cx| view.read(cx).page()), PageId::Preferences);
}

#[gpui_kit::test]
fn the_page_and_tab_are_remembered(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("aurora-settings-view-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    {
        let mut f = open(database(), Some(folder.clone()), cx);
        f.show(PageId::Preferences, "chat");
    }
    let view = crate::view_state::ViewState::load(Some(&folder));
    assert_eq!(view.get("page"), Some("preferences"));
    assert_eq!(view.get("tab.preferences"), Some("chat"));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[gpui_kit::test]
fn a_look_change_shows_at_once_is_saved_and_reset_all_asks(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("aurora-settings-look-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut f = open(database(), Some(folder.clone()), cx);
    f.show(PageId::Look, "");
    f.click("outlines");
    assert!(f.cx.update(|_, cx| aurora_theme::get(cx).settings.outlines));
    assert!(aurora_theme::Settings::load(&folder).outlines);
    f.click("reset-all");
    assert!(aurora_theme::Settings::load(&folder).outlines, "asked first");
    f.click("confirm-action");
    assert_eq!(aurora_theme::Settings::load(&folder), aurora_theme::Settings::default());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[gpui_kit::test]
fn a_look_that_cannot_be_saved_says_why(cx: &mut TestAppContext) {
    // A file where the folder should be: nothing can be written under it.
    let blocked = std::env::temp_dir().join(format!("aurora-settings-blocked-{}", std::process::id()));
    std::fs::write(&blocked, "in the way").unwrap();
    let mut f = open(database(), Some(blocked.clone()), cx);
    f.show(PageId::Look, "");
    f.click("inline-code");
    let view = f.page.clone();
    let problem = f
        .cx
        .update(|_, cx| view.read(cx).look_message(cx))
        .expect("the failure is shown");
    std::fs::remove_file(&blocked).unwrap();
    assert!(problem.starts_with("Could not save the look: "), "{problem}");
    assert_eq!(f.writes(), Vec::<String>::new());
}

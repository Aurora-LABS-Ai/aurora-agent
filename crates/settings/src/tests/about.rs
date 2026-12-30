//! Settings → About: "in entire aurora i dont find anywhere it have about aurora
//! version cite makers details" (Alvan, 2026-12-30).

use gpui_kit::{px, size, TestAppContext};
use serde_json::json;

use super::{database, engine, open_on};
use crate::PageId;

#[gpui_kit::test]
fn about_says_the_version_and_who_worked_on_it(cx: &mut TestAppContext) {
    let (host, db) = engine(database());
    host.answer("get_system_info", json!({ "os": "windows", "osVersion": "10.0.26200", "arch": "x86_64", "hostname": "MY-PC" }));
    let mut f = open_on(host, db, None, cx);
    let about = f.page.read_with(f.cx, |page, _| page.about.clone());
    about.update(f.cx, |about, _| about.set_release(r#"{"version":"0.1.12","built":"2026-12-30"}"#));
    f.click("about");
    let at = |f: &mut super::Fixture, name: &'static str| f.cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}"));
    let (word, version) = (at(&mut f, "about-word"), at(&mut f, "about-version"));
    assert!(word.bottom() <= version.top(), "the word stands over the version");
    let labs = ["about-anthropic", "about-openai", "about-google"].map(|lab| at(&mut f, lab));
    assert!(labs.iter().all(|lab| lab.top() > version.bottom() && lab.top() == labs[0].top()), "{labs:?}");

    f.click("about-copy");
    let copied = f.cx.update(|_, cx| cx.read_from_clipboard()).and_then(|item| item.text()).unwrap_or_default();
    assert!(copied.contains("Version 0.1.12 \u{00b7} 30 December 2026"), "{copied}");
    assert!(copied.contains("10.0.26200") && !copied.contains("MY-PC"), "{copied}");
    assert!(f.writes().is_empty(), "nothing on it is a setting");

    // In a narrow window the names go under each other, and none is cut off.
    f.cx.simulate_resize(size(px(620.0), px(900.0))); // theme-exempt: test window
    f.cx.run_until_parked();
    let labs = ["about-anthropic", "about-openai", "about-google"].map(|lab| at(&mut f, lab));
    assert!(labs[2].top() > labs[0].top(), "{labs:?}");
    assert!(labs.iter().all(|lab| lab.right() <= px(620.0)), "{labs:?}");
}

#[gpui_kit::test]
fn about_is_found_by_what_people_look_for(cx: &mut TestAppContext) {
    let _ = cx;
    for word in ["version", "license", "aurora labs", "credits", "about"] {
        assert!(crate::catalog::entry(PageId::About).matches(word), "{word}");
    }
}

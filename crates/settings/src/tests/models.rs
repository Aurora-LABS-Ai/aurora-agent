//! The model pickers wear their provider's logo.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, TestAppContext};
use serde_json::json;

use super::{database, open, Fixture};
use crate::PageId;

fn frames(f: &mut Fixture) {
    for _ in 0..4 {
        f.cx.update(|window, cx| window.render_frame(cx));
        f.cx.run_until_parked();
    }
}

fn agent<'a>(chosen: &str, cx: &'a mut TestAppContext) -> Fixture<'a> {
    let mut db = database();
    db.app.insert("compactionModel".into(), json!(chosen));
    let mut f = open(db, None, cx);
    f.show(PageId::Agent, "general");
    frames(&mut f);
    f
}

#[gpui_kit::test]
fn a_chosen_model_shows_its_providers_logo_and_the_default_has_none(cx: &mut TestAppContext) {
    let mut f = agent("acme:swift-1", cx);
    let mark = f.cx.debug_bounds("select-chosen-mark-acme:swift-1").expect("the logo");
    // The sub-agent picker stands on "Same as chat model".
    assert!(f.cx.debug_bounds("select-chosen-mark-").is_none());

    f.cx.simulate_click(mark.center(), Modifiers::default());
    frames(&mut f);
    assert!(f.cx.debug_bounds("select-mark-acme:swift-1").is_some(), "in the list");
    assert!(f.cx.debug_bounds("select-mark-").is_none());
    let standing = f.cx.debug_bounds("select-name-").expect("the default row");
    let model = f.cx.debug_bounds("select-name-acme:swift-1").expect("the model row");
    assert_eq!(standing.left(), model.left());
}

#[gpui_kit::test]
fn a_saved_model_that_is_gone_keeps_its_providers_logo_only_if_that_is_known(
    cx: &mut TestAppContext,
) {
    let mut app = cx.clone();
    let known = agent("acme:retired", &mut app);
    assert!(known.cx.debug_bounds("select-chosen-mark-acme:retired").is_some());
    let mut app = cx.clone();
    let unknown = agent("removed:retired", &mut app);
    assert!(unknown.cx.debug_bounds("select-chosen-mark-removed:retired").is_none());
}

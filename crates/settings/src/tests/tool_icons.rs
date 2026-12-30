//! "Tool icons" on the Look page: chosen with the keys in a windowless window.

use aurora_ui::ToolIconSet;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Focusable as _, TestAppContext};
use serde_json::json;

use super::{database, open, Fixture};
use crate::PageId;

const THEME: &str = "aurora-agent-window-theme";

fn saved(set: &str) -> super::Db {
    let mut db = database();
    let blob = json!({ "state": { "toolIconSet": set, "contrast": 61 }, "version": 4 });
    db.prefs.insert(THEME.into(), json!(blob.to_string()));
    db
}

impl Fixture<'_> {
    /// Open the dropdown, move `steps` rows down and take it.
    fn choose_tool_icons(&mut self, steps: i32) {
        let view = self.page.clone();
        self.cx.update(|window, cx| {
            let select = view.read(cx).tool_icon_select(cx);
            window.render_frame(cx);
            let handle = select.focus_handle(cx);
            window.focus(&handle, cx);
            window.render_frame(cx);
        });
        self.cx.simulate_keystrokes("enter");
        self.cx.run_until_parked();
        for _ in 0..steps {
            self.cx.simulate_keystrokes("down");
        }
        self.cx.simulate_keystrokes("enter");
        self.cx.run_until_parked();
    }

    fn shown_tool_icons(&mut self) -> Option<String> {
        let view = self.page.clone();
        self.cx.update(|_, cx| {
            let select = view.read(cx).tool_icon_select(cx);
            select.read(cx).selected_value().map(|v| v.to_string())
        })
    }
}

#[gpui_kit::test]
fn the_set_saved_by_todays_aurora_is_the_one_shown(cx: &mut TestAppContext) {
    let mut f = open(saved("vernier"), None, cx);
    f.show(PageId::Look, "");
    assert_eq!(f.shown_tool_icons().as_deref(), Some("vernier"));
    assert_eq!(f.writes(), Vec::<String>::new(), "looking saves nothing");
}

#[gpui_kit::test]
fn a_choice_is_drawn_and_saved_beside_the_other_preferences(cx: &mut TestAppContext) {
    let mut f = open(saved("classic"), None, cx);
    f.show(PageId::Look, "");
    f.choose_tool_icons(1);
    assert_eq!(f.cx.update(|_, cx| aurora_ui::tool_icons(cx)), ToolIconSet::Isometric);
    assert_eq!(
        f.blob(THEME),
        json!({ "state": { "toolIconSet": "isometric", "contrast": 61 }, "version": 4 })
    );
    assert_eq!(f.shown_tool_icons().as_deref(), Some("isometric"));
    assert_eq!(f.row(PageId::Look, "Tool icons"), Some((None, None)));
}

#[gpui_kit::test]
fn a_set_from_a_newer_build_shows_as_classic_and_stays_saved(cx: &mut TestAppContext) {
    let mut f = open(saved("holographic"), None, cx);
    f.show(PageId::Look, "");
    assert_eq!(f.shown_tool_icons().as_deref(), Some("classic"));
    assert_eq!(f.writes(), Vec::<String>::new());
    assert_eq!(f.blob(THEME)["state"]["toolIconSet"], json!("holographic"));
}

#[gpui_kit::test]
fn each_choice_in_the_list_shows_its_marks(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    f.show(PageId::Look, "");
    let view = f.page.clone();
    f.cx.update(|window, cx| {
        let select = view.read(cx).tool_icon_select(cx);
        window.render_frame(cx);
        let handle = select.focus_handle(cx);
        window.focus(&handle, cx);
        window.render_frame(cx);
    });
    f.cx.simulate_keystrokes("enter");
    f.cx.run_until_parked();
    f.cx.update(|window, cx| window.render_frame(cx));
    for marks in [
        "select-samples-classic",
        "select-samples-isometric",
        "select-samples-vernier",
    ] {
        let shown = f.cx.debug_bounds(marks).expect(marks);
        assert!(shown.size.width > gpui_kit::px(0.), "{marks}: {shown:?}");
    }
}

#[gpui_kit::test]
fn reset_all_puts_the_tool_icons_back_too(cx: &mut TestAppContext) {
    let mut f = open(saved("vernier"), None, cx);
    f.show(PageId::Look, "");
    // Nothing of the native look was changed: the set alone makes it pressable.
    f.click("reset-all");
    f.click("confirm-action");
    assert_eq!(f.blob(THEME)["state"], json!({ "toolIconSet": "classic", "contrast": 61 }));
    assert_eq!(f.shown_tool_icons().as_deref(), Some("classic"));
    assert_eq!(f.cx.update(|_, cx| aurora_ui::tool_icons(cx)), ToolIconSet::Classic);
}

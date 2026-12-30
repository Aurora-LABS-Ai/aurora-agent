//! "File icons" on the Look page: chosen with the keys in a windowless window.

use super::*;
use aurora_ui::IconPack;
use gpui_kit::Focusable as _;

impl Fixture<'_> {
    /// Open the dropdown, move `steps` rows (up when negative) and take it.
    fn choose_icons(&mut self, steps: i32) {
        let view = self.page.clone();
        self.cx.update(|window, cx| {
            let select = view.read(cx).icon_select(cx);
            window.render_frame(cx);
            let handle = select.focus_handle(cx);
            window.focus(&handle, cx);
            window.render_frame(cx);
        });
        self.cx.simulate_keystrokes("enter");
        self.cx.run_until_parked();
        let arrow = if steps < 0 { "up" } else { "down" };
        for _ in 0..steps.abs() {
            self.cx.simulate_keystrokes(arrow);
        }
        self.cx.simulate_keystrokes("enter");
        self.cx.run_until_parked();
    }

    fn shown_icons(&mut self) -> Option<String> {
        let view = self.page.clone();
        self.cx.update(|_, cx| {
            let select = view.read(cx).icon_select(cx);
            select.read(cx).selected_value().map(|v| v.to_string())
        })
    }

    fn drawn_pack(&mut self) -> IconPack {
        self.cx.update(|_, cx| aurora_ui::icon_pack(cx))
    }
}

#[gpui_kit::test]
fn a_choice_changes_the_icons_and_is_saved_as_the_plain_id(cx: &mut TestAppContext) {
    let mut f = open(database(), None, cx);
    f.show(PageId::Look, "");
    assert_eq!(f.shown_icons().as_deref(), Some("material"), "the default");
    f.choose_icons(1);
    assert_eq!(f.drawn_pack(), IconPack::Vscode);
    assert_eq!(f.db.lock().unwrap().app["explorerIconPack"], json!("vscode"));
    assert_eq!(f.shown_icons().as_deref(), Some("vscode"));
    assert_eq!(f.row(PageId::Look, "File icons"), Some((None, None)));
}

/// An imported pack is listed by name, after the two shipped ones, and its
/// saved id is the one shown, also when the packs are read after the page.
#[gpui_kit::test]
fn an_imported_pack_is_listed_and_chosen_by_its_id(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert("explorerIconPack".into(), json!("made-up"));
    let mut f = open(db, None, cx);
    f.show(PageId::Look, "");
    assert_eq!(f.shown_icons().as_deref(), Some("material"), "not read yet");
    let packs = json!([{"format": "aurora-pack", "schemaVersion": 1, "packageType": "icon-pack",
        "manifest": {"id": "made-up", "name": "Made-up Icons", "version": "1"},
        "icons": {}, "mappings": {}}]);
    f.cx.update(|_, cx| aurora_ui::set_custom_icon_packs(packs.to_string(), cx));
    f.cx.run_until_parked();
    assert_eq!(f.shown_icons().as_deref(), Some("made-up"));
    assert_eq!(f.writes(), Vec::<String>::new(), "looking saves nothing");
    // Up twice from the third row is Material, down twice the imported one.
    f.choose_icons(-2);
    assert_eq!(f.drawn_pack(), IconPack::Material);
    f.choose_icons(2);
    assert_eq!(f.drawn_pack(), IconPack::Imported("made-up".into()));
    assert_eq!(f.db.lock().unwrap().app["explorerIconPack"], json!("made-up"));
}

#[gpui_kit::test]
fn the_saved_pack_is_the_one_shown(cx: &mut TestAppContext) {
    let mut db = database();
    db.app.insert("explorerIconPack".into(), json!("vscode"));
    let mut f = open(db, None, cx);
    f.show(PageId::Look, "");
    assert_eq!(f.shown_icons().as_deref(), Some("vscode"));
    assert_eq!(f.writes(), Vec::<String>::new(), "looking saves nothing");
}

#[gpui_kit::test]
fn a_refused_save_still_holds_for_this_window_and_says_why(cx: &mut TestAppContext) {
    let (host, db) = engine(database());
    host.answer_with("save_app_settings_entries", |_| {
        Err("Close the other Aurora to change settings here.".into())
    });
    let mut f = open_on(host, db, None, cx);
    f.show(PageId::Look, "");
    f.choose_icons(1);
    assert_eq!(f.drawn_pack(), IconPack::Vscode, "the icons changed");
    assert_eq!(f.shown_icons().as_deref(), Some("vscode"), "and the dropdown says so");
    assert!(!f.db.lock().unwrap().app.contains_key("explorerIconPack"));
    let (problem, _) = f.row(PageId::Look, "File icons").expect("the row");
    let problem = problem.expect("said under the row");
    assert!(problem.contains("Close the other Aurora") && problem.contains("this window"), "{problem}");
    // Back to what is saved: nothing is left to say.
    f.choose_icons(-1);
    assert_eq!(f.drawn_pack(), IconPack::Material);
    assert_eq!(f.row(PageId::Look, "File icons"), Some((None, None)));
}

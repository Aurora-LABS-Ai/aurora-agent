//! `@` with real key events, against a made-up project.

use std::sync::Arc;

use aurora_composer::{Composer, ComposerEvent, OpenTerminal};
use aurora_host::{FakeHost, Host};
use gpui_kit::{
    div, point, px, size, AppContext as _, Context, Entity, IntoElement, Modifiers,
    ParentElement as _, Render, ScrollDelta, ScrollEvent, Styled as _, TestAppContext,
    VisualTestContext, Window,
};
use serde_json::json;

fn open(cx: &mut TestAppContext) -> (Entity<Composer>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer(
        "explorer_list_files",
        json!({ "files": ["README.md", "src/apps/App.tsx", "src/apps/AppShell.tsx", "docs/notes.md"], "truncated": false }),
    );
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.set_project(host as Arc<dyn Host>, Some("E:/demo".into()), cx);
        composer.set_state(true, false, cx);
        composer.focus(window, cx);
        composer
    });
    cx.run_until_parked();
    (composer, cx)
}

fn sent(composer: &Entity<Composer>, cx: &mut VisualTestContext) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
    let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let into = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(composer, move |_, event: &ComposerEvent, _| {
            if let ComposerEvent::Send(text) = event {
                into.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    sent
}

fn typed(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn enter_picks_the_highlighted_file_and_then_sends(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let sent = sent(&composer, cx);
    typed(cx, "look at @app");
    keys(cx, "down enter");
    assert!(sent.borrow().is_empty(), "the first Enter picks, it does not send");
    typed(cx, "please");
    keys(cx, "enter");
    assert_eq!(*sent.borrow(), ["look at @src/apps/AppShell.tsx please"]);
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
    use gpui_kit::test::TestWindowExt as _;
    cx.update(|window, cx| window.render_frame(cx));
    cx.debug_bounds(selector)
}

#[gpui_kit::test]
fn file_rows_and_pills_wear_the_persons_file_icons(cx: &mut TestAppContext) {
    let (_composer, cx) = open(cx);
    typed(cx, "@app");
    // The first row is a file or folder: its mark is the file icon, at the size the row had.
    let mark = bounds(cx, "menu-file-0").expect("a file icon on the row");
    assert_eq!(mark.size.width, aurora_theme::icon::LG);
    assert_eq!(mark.size.height, aurora_theme::icon::LG);
    keys(cx, "down enter");
    let pill = bounds(cx, "pill-icon-src/apps/AppShell.tsx").expect("a file icon on the pill");
    assert_eq!(pill.size.width, aurora_theme::icon::SM);
}

#[gpui_kit::test]
fn an_open_terminal_is_picked_by_name_and_sent_by_id(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let sent = sent(&composer, cx);
    composer.update(cx, |c, _| {
        c.set_terminals(|_| {
            vec![OpenTerminal { id: "7".into(), title: "dev server".into(), shell: "pwsh".into() }]
        })
    });
    typed(cx, "read @pwsh");
    keys(cx, "enter");
    typed(cx, "now");
    keys(cx, "enter");
    assert_eq!(*sent.borrow(), ["read @terminal:7 now"]);
    let chips = composer.read_with(cx, |c, _| c.attached().chips);
    assert_eq!(chips, [json!({ "kind": "terminal", "title": "dev server", "value": "7" })]);
}

#[gpui_kit::test]
fn tab_picks_and_escape_closes_until_the_text_changes(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let sent = sent(&composer, cx);
    typed(cx, "@read");
    keys(cx, "tab");
    typed(cx, "and @notes");
    keys(cx, "escape enter");
    assert_eq!(*sent.borrow(), ["@README.md and @notes"], "after Escape, Enter sends the words");
}

#[gpui_kit::test]
fn a_folder_is_named_to_the_model_and_a_bare_at_lists_folders(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let sent = sent(&composer, cx);
    typed(cx, "@");
    keys(cx, "enter");
    keys(cx, "enter");
    assert_eq!(
        *sent.borrow(),
        ["@docs\n\n(Folder the user pointed to: docs — look inside it.)"]
    );
}

#[gpui_kit::test]
fn a_pills_own_at_does_not_reopen_the_list(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let sent = sent(&composer, cx);
    typed(cx, "@read");
    keys(cx, "enter backspace enter");
    assert_eq!(*sent.borrow(), ["@README.md"]);
}

/// The box at the bottom of the window, so the list has room above it.
struct Stage(Entity<Composer>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().justify_end().size_full().child(self.0.clone())
    }
}

#[gpui_kit::test]
fn the_pointer_scrolls_highlights_and_picks(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    let files: Vec<String> = (0..60).map(|n| format!("file-{n:02}.rs")).collect();
    host.answer("explorer_list_files", json!({ "files": files, "truncated": false }));
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.set_project(host as Arc<dyn Host>, Some("E:/demo".into()), cx);
            composer.set_state(true, false, cx);
            composer.focus(window, cx);
            composer
        });
        made = Some(composer.clone());
        Stage(composer)
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
    cx.run_until_parked();
    let composer = made.expect("made");
    let sent = sent(&composer, cx);
    typed(cx, "@file");
    let first = cx.debug_bounds("menu-row-0").expect("the list is open");
    let over = first.center() + point(px(0.), first.size.height * 2.);
    cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(0.), -first.size.height * 10.)),
        ..Default::default()
    });
    cx.run_until_parked();
    let scrolled = cx.debug_bounds("menu-row-0").expect("row");
    assert!(scrolled.origin.y < first.origin.y, "the wheel moves the list");

    let row = cx.debug_bounds("menu-row-12").expect("row 12").center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    cx.simulate_click(row, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("menu-row-0").is_none(), "picking closes the list");
    typed(cx, "ok");
    keys(cx, "enter");
    assert_eq!(*sent.borrow(), ["@file-12.rs ok"], "the box kept the keyboard");
}

/// Long lists: the keys walk past the bottom and the highlighted row follows
/// into view; Up from the top goes to the end.
#[gpui_kit::test]
fn a_long_list_keeps_the_highlighted_row_in_view(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    let files: Vec<String> = (0..200).map(|n| format!("src/file_{n:03}.rs")).collect();
    host.answer("explorer_list_files", json!({ "files": files, "truncated": false }));
    let (_, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.set_project(host as Arc<dyn Host>, Some("E:/demo".into()), cx);
        composer.set_state(true, false, cx);
        composer.focus(window, cx);
        composer
    });
    cx.simulate_resize(size(px(800.), px(700.)));
    cx.run_until_parked();
    typed(cx, "@file_");
    let visible = |cx: &mut VisualTestContext, name: &'static str| {
        cx.update(|window, cx| {
            use gpui_kit::test::TestWindowExt as _;
            window.render_frame(cx);
        });
        let row = cx.debug_bounds(name);
        let list = cx.debug_bounds("composer-menu").expect("list");
        row.is_some_and(|row| row.top() >= list.top() && row.bottom() <= list.bottom())
    };
    assert!(visible(cx, "menu-row-0"));
    for _ in 0..30 {
        keys(cx, "down");
    }
    assert!(visible(cx, "menu-row-30"), "row 30 scrolled into view");
    assert!(!visible(cx, "menu-row-0"));
}

/// Whether the list is open, told by what Enter does with "look at @app".
fn enter_picks(composer: &Entity<Composer>, cx: &mut VisualTestContext, after: impl FnOnce(&mut VisualTestContext)) -> bool {
    let sent = sent(composer, cx);
    typed(cx, "look at @app");
    after(cx);
    cx.run_until_parked();
    cx.update(|window, cx| composer.update(cx, |c, cx| c.focus(window, cx)));
    keys(cx, "enter");
    let sent = sent.borrow();
    sent.is_empty()
}

#[gpui_kit::test]
fn a_press_elsewhere_closes_the_list(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let open = enter_picks(&composer, cx, |cx| cx.simulate_click(point(px(700.), px(700.)), Modifiers::default()));
    assert!(!open, "the list was still there");
}

#[gpui_kit::test]
fn a_press_in_the_box_keeps_the_list(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    let open = enter_picks(&composer, cx, |cx| {
        let at = cx.debug_bounds("composer-box").expect("box");
        cx.simulate_click(point(at.left() + px(6.), at.top() + px(6.)), Modifiers::default());
    });
    assert!(open);
}

#[gpui_kit::test]
fn leaving_the_window_closes_the_list(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let open = enter_picks(&composer, cx, |cx| cx.deactivate_window());
    assert!(!open, "the list was still there");
}

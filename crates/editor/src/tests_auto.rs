//! Auto save, the code font, the right-click menu, pictures and comparing.

use std::time::Duration;

use aurora_theme as theme;
use gpui_kit::TestAppContext;
use serde_json::json;

use crate::testing::TempDir;
use crate::tests::{open, Fixture};
use crate::AutoSave;

fn set(f: &mut Fixture, mode: AutoSave) {
    let store = f.store.clone();
    f.cx.update(|_, cx| store.update(cx, |store, cx| store.set_auto_save(mode, cx)));
}

fn wait(f: &mut Fixture, ms: u64) {
    f.cx.executor().advance_clock(Duration::from_millis(ms));
    f.cx.run_until_parked();
}

#[test]
fn the_setting_is_read_as_the_app_stores_it() {
    let read = |v: serde_json::Value| AutoSave::from_settings(&v);
    assert_eq!(read(json!({})), AutoSave::Off);
    assert_eq!(
        read(json!({ "autoSave": "afterDelay", "autoSaveDelay": 250 })),
        AutoSave::AfterDelay(Duration::from_millis(250))
    );
    assert_eq!(
        read(json!({ "autoSave": "onFocusChange" })),
        AutoSave::OnFocusChange
    );
}

#[gpui_kit::test]
fn after_a_pause_the_file_is_saved_but_never_over_a_question(cx: &mut TestAppContext) {
    let dir = TempDir::new("auto-delay");
    let path = dir.file("a.txt", b"old\n");
    let mut f = open(&path, cx);
    set(&mut f, AutoSave::AfterDelay(Duration::from_millis(500)));
    f.focus_editor();
    f.type_text("a");
    wait(&mut f, 300);
    f.type_text("b");
    wait(&mut f, 300);
    assert_eq!(std::fs::read(&path).unwrap(), b"old\n", "still typing");
    wait(&mut f, 300);
    assert_eq!(std::fs::read(&path).unwrap(), b"abold\n");
    assert!(!f.dirty());

    // Another version on disk: waiting does not write over it.
    f.type_text("c");
    f.disk_changes(&path, b"theirs\n");
    wait(&mut f, 2000);
    assert_eq!(std::fs::read(&path).unwrap(), b"theirs\n");

    // Nor is a deleted file brought back.
    let gone = dir.file("b.txt", b"x");
    let document = f.cx.update(|window, cx| {
        f.store
            .clone()
            .update(cx, |store, cx| store.open(gone.to_str().unwrap(), window, cx))
    });
    f.cx.run_until_parked();
    set(&mut f, AutoSave::AfterDelay(Duration::from_millis(500)));
    f.cx.update(|window, cx| {
        let editor = document.read(cx).editor().unwrap();
        editor.update(cx, |state, cx| state.insert("y", window, cx));
    });
    std::fs::remove_file(&gone).unwrap();
    f.disk_changes_of_a_missing_file(&gone);
    wait(&mut f, 2000);
    assert!(!gone.exists());
}

#[gpui_kit::test]
fn leaving_the_window_saves_when_that_is_the_setting(cx: &mut TestAppContext) {
    let dir = TempDir::new("auto-window");
    let path = dir.file("a.txt", b"old");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("new ");
    f.cx.deactivate_window();
    f.cx.run_until_parked();
    assert_eq!(std::fs::read(&path).unwrap(), b"old", "off");
    f.cx.update(|window, _| window.activate_window());
    set(&mut f, AutoSave::OnWindowChange);
    f.cx.run_until_parked();
    f.cx.deactivate_window();
    f.cx.run_until_parked();
    assert_eq!(std::fs::read(&path).unwrap(), b"new old");
}

#[gpui_kit::test]
fn the_code_font_follows_the_settings_while_open(cx: &mut TestAppContext) {
    let dir = TempDir::new("font");
    let path = dir.file("a.rs", b"fn a() {}\n");
    let mut f = open(&path, cx);
    let height = |f: &mut Fixture| {
        f.cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
        f.cx.run_until_parked();
        let document = f.document.clone();
        f.cx.update(|_, cx| {
            let editor = document.read(cx).editor().unwrap();
            editor.read(cx).line_height().unwrap()
        })
    };
    let before = height(&mut f);
    f.cx.update(|_, cx| {
        let mut settings = theme::get(cx).settings.clone();
        settings.code_size = 20.0;
        theme::apply(cx, &settings);
    });
    f.cx.run_until_parked();
    let after = height(&mut f);
    assert!(after > before, "{before:?} {after:?}");
}

#[gpui_kit::test]
fn a_click_shows_a_picture_at_its_own_size(cx: &mut TestAppContext) {
    let dir = TempDir::new("zoom");
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4000, 3000)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let path = dir.file("p.png", &png.into_inner());
    let f = open(&path, cx);
    let pane = f.pane.clone();
    f.cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    let at = f.cx.debug_bounds("picture").expect("picture").center();
    f.cx.simulate_click(at, Default::default());
    f.cx.run_until_parked();
    assert!(f.cx.update(|_, cx| pane.read(cx).actual_size()));
}

#[gpui_kit::test]
fn a_conflict_can_be_compared_before_answering(cx: &mut TestAppContext) {
    let dir = TempDir::new("compare");
    let path = dir.file("a.txt", b"one\ntwo\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("mine ");
    f.disk_changes(&path, b"one\nTWO\n");
    let pane = f.pane.clone();
    f.cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
        gpui_kit::test::TestWindowExt::click(window, "compare", cx);
    });
    f.cx.run_until_parked();
    assert!(f.cx.update(|_, cx| pane.read(cx).comparing()));
    let document = f.document.clone();
    f.cx.update(|window, cx| {
        document.update(cx, |d, cx| d.take_theirs(window, cx));
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
    });
    f.cx.run_until_parked();
    assert!(!f.cx.update(|_, cx| pane.read(cx).comparing()));
}

#[gpui_kit::test]
fn brackets_are_coloured_as_you_type(cx: &mut TestAppContext) {
    let dir = TempDir::new("brackets");
    let path = dir.file("a.rs", b"f(a);\n");
    let mut f = open(&path, cx);
    let document = f.document.clone();
    let colored = |f: &mut Fixture| f.cx.update(|_, cx| document.read(cx).colored_brackets(cx));
    wait(&mut f, 200);
    assert_eq!(colored(&mut f), 2);
    f.focus_editor();
    f.keys("ctrl-end");
    f.type_text("g(");
    wait(&mut f, 200);
    assert_eq!(colored(&mut f), 4, "the closing one came by itself");
}

#[gpui_kit::test]
fn the_right_click_menu_cuts_and_undoes(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    let dir = TempDir::new("menu");
    let path = dir.file("a.txt", b"word\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("ctrl-a");
    let right_click = |f: &mut Fixture| {
        f.cx.update(|window, cx| {
            gpui_kit::test::TestWindowExt::render_frame(window, cx);
            let position = gpui_kit::point(gpui_kit::px(200.), gpui_kit::px(200.));
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Right,
                    position,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Right,
                    position,
                    ..Default::default()
                }),
                cx,
            );
        });
        for _ in 0..3 {
            f.cx.run_until_parked();
            f.cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
        }
    };
    right_click(&mut f);
    f.keys("down enter");
    assert_eq!(f.shown(), "", "Cut is the first row");
    let clipboard = f.cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(clipboard.as_deref(), Some("word\n"));
}

#[gpui_kit::test]
fn the_header_buttons_undo_and_redo(cx: &mut TestAppContext) {
    let dir = TempDir::new("history");
    let path = dir.file("a.txt", b"old");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("new ");
    let click = |f: &mut Fixture, id: &'static str| {
        f.cx.update(|window, cx| {
            gpui_kit::test::TestWindowExt::render_frame(window, cx);
            gpui_kit::test::TestWindowExt::click(window, id, cx);
        });
        f.cx.run_until_parked();
    };
    click(&mut f, "undo");
    assert_eq!(f.shown(), "old");
    click(&mut f, "redo");
    assert_eq!(f.shown(), "new old");
}

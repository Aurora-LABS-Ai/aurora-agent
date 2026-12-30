//! The pane driven by real key events in a test window, on real files in a
//! temporary folder.

use std::sync::Arc;

use aurora_host::{FakeHost, Host};
use aurora_theme as theme;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
// By name, not `gpui_kit::*`: the glob brings a `test` macro that recurses.
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use serde_json::json;

use crate::testing::TempDir;
use crate::{editors, request_close, Document, Editors, Pane, Place, Problem, WithDisk};

pub(crate) struct Fixture<'a> {
    pub fake: Arc<FakeHost>,
    pub store: Entity<Editors>,
    pub pane: Entity<Pane>,
    pub document: Entity<Document>,
    pub cx: &'a mut VisualTestContext,
}

pub(crate) fn open<'a>(path: &std::path::Path, cx: &'a mut TestAppContext) -> Fixture<'a> {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(cx, theme::Appearance::Dark);
        crate::init(cx);
    });
    let fake = Arc::new(FakeHost::new());
    let host: Arc<dyn Host> = Arc::new(WithDisk(fake.clone()));
    let path = path.to_str().unwrap().to_string();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let store = editors(&host, window, cx);
        let pane = cx.new(|cx| Pane::new(store.clone(), &path, window, cx));
        made = Some((store, pane.clone()));
        Root::new(pane, window, cx)
    });
    let (store, pane) = made.unwrap();
    cx.run_until_parked();
    let document = cx.update(|_, cx| pane.read(cx).document.clone());
    let fixture = Fixture {
        fake,
        store,
        pane,
        document,
        cx,
    };
    fixture
}

impl Fixture<'_> {
    pub(crate) fn focus_editor(&mut self) {
        let document = self.document.clone();
        self.cx.update(|window, cx| {
            let editor = document.read(cx).editor().expect("a text file");
            editor.update(cx, |state, cx| state.focus(window, cx));
        });
        self.cx.run_until_parked();
    }

    pub(crate) fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    pub(crate) fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    pub(crate) fn shown(&mut self) -> String {
        let document = self.document.clone();
        self.cx.update(|_, cx| {
            let editor = document.read(cx).editor().expect("a text file");
            editor.read(cx).text().to_string()
        })
    }

    pub(crate) fn cursor(&mut self) -> (u32, u32) {
        let document = self.document.clone();
        self.cx.update(|_, cx| {
            let at = document.read(cx).editor().unwrap().read(cx).cursor_position();
            (at.line, at.character)
        })
    }

    pub(crate) fn dirty(&mut self) -> bool {
        let document = self.document.clone();
        self.cx.update(|_, cx| document.read(cx).dirty())
    }

    pub(crate) fn disk_changes_of_a_missing_file(&mut self, path: &std::path::Path) {
        self.fake.emit(
            "fs-changed",
            json!({ "paths": [path.to_str().unwrap()], "kind": "remove" }),
        );
        self.cx.run_until_parked();
    }

    pub(crate) fn disk_changes(&mut self, path: &std::path::Path, bytes: &[u8]) {
        std::fs::write(path, bytes).unwrap();
        self.fake.emit(
            "fs-changed",
            json!({ "paths": [path.to_str().unwrap()], "kind": "modify" }),
        );
        self.cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn typing_and_saving_keeps_the_crlf_and_the_missing_last_newline(cx: &mut TestAppContext) {
    let dir = TempDir::new("type");
    let path = dir.file("a.rs", b"\xef\xbb\xbffn main() {}\r\n// end");
    let mut f = open(&path, cx);
    assert_eq!(f.shown(), "fn main() {}\n// end");
    assert!(!f.dirty());

    f.focus_editor();
    f.keys("ctrl-end");
    f.type_text(" x");
    assert!(f.dirty());
    assert_eq!(std::fs::read(&path).unwrap(), b"\xef\xbb\xbffn main() {}\r\n// end");

    f.keys("ctrl-s");
    assert!(!f.dirty());
    assert_eq!(std::fs::read(&path).unwrap(), b"\xef\xbb\xbffn main() {}\r\n// end x");

    f.keys("ctrl-z");
    assert!(f.dirty(), "undo past the save is an unsaved change");
    f.keys("ctrl-y");
    assert!(!f.dirty(), "redo back to what is on disk");
}

#[gpui_kit::test]
fn go_to_line_takes_the_cursor_there(cx: &mut TestAppContext) {
    let dir = TempDir::new("goto");
    let text: String = (1..=500).map(|n| format!("line {n}\n")).collect();
    let path = dir.file("a.txt", text.as_bytes());
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("ctrl-g");
    f.type_text("320:3");
    f.keys("enter");
    assert_eq!(f.cursor(), (319, 2));

    // Asked from outside (a chat link): a range is selected.
    let store = f.store.clone();
    let name = path.to_str().unwrap().to_string();
    f.cx.update(|window, cx| {
        store.update(cx, |store, cx| {
            let place = Place {
                line: 2,
                end_line: Some(3),
                ..Default::default()
            };
            store.open_at(&name, place, window, cx);
        })
    });
    f.cx.run_until_parked();
    let document = f.document.clone();
    let selected = f.cx.update(|_, cx| {
        let editor = document.read(cx).editor().unwrap();
        let state = editor.read(cx);
        state.text().to_string()[state.selected_range()].to_string()
    });
    assert_eq!(selected, "line 2\nline 3");
}

#[gpui_kit::test]
fn a_clean_file_follows_the_disk_and_keeps_the_cursor(cx: &mut TestAppContext) {
    let dir = TempDir::new("follow");
    let path = dir.file("a.txt", b"one\ntwo\nthree\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("down down end");
    assert_eq!(f.cursor(), (2, 5));
    f.disk_changes(&path, b"zero\none\ntwo\nthree\n");
    assert_eq!(f.shown(), "zero\none\ntwo\nthree\n");
    assert_eq!(f.cursor(), (3, 5), "still at the end of \"three\"");
    assert!(!f.dirty());
}

#[gpui_kit::test]
fn a_changed_file_is_never_overwritten_in_silence(cx: &mut TestAppContext) {
    let dir = TempDir::new("ours");
    let path = dir.file("a.txt", b"old\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("mine ");
    f.disk_changes(&path, b"theirs\n");
    assert_eq!(f.shown(), "mine old\n");
    let document = f.document.clone();
    let conflict = |f: &mut Fixture| {
        f.cx.update(|_, cx| matches!(document.read(cx).problem, Some(Problem::Conflict { .. })))
    };
    assert!(conflict(&mut f));
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"theirs\n", "save waits for an answer");

    let document = f.document.clone();
    f.cx.update(|_, cx| document.update(cx, |d, cx| d.keep_mine(cx)));
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"mine old\n");
}

#[gpui_kit::test]
fn a_save_that_finds_another_version_asks(cx: &mut TestAppContext) {
    let dir = TempDir::new("late");
    let path = dir.file("a.txt", b"old\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("mine ");
    // No watcher event: the save itself must notice.
    std::fs::write(&path, b"theirs\n").unwrap();
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"theirs\n");
    let document = f.document.clone();
    f.cx.update(|window, cx| {
        assert!(matches!(document.read(cx).problem, Some(Problem::Conflict { .. })));
        document.update(cx, |d, cx| d.take_theirs(window, cx));
    });
    assert_eq!(f.shown(), "theirs\n");
    assert!(!f.dirty());
}

#[gpui_kit::test]
fn closing_with_changes_asks_and_saves(cx: &mut TestAppContext) {
    let dir = TempDir::new("close");
    let path = dir.file("a.txt", b"old");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("new ");
    let closed = std::rc::Rc::new(std::cell::Cell::new(false));
    let (store, name) = (f.store.clone(), path.to_str().unwrap().to_string());
    let flag = closed.clone();
    f.cx.update(|window, cx| {
        request_close(&store, &name, window, cx, move |_, _| flag.set(true));
    });
    f.cx.run_until_parked();
    assert!(!closed.get(), "nothing closes before the answer");
    // Cancel has the focus: Enter leaves everything as it is. The dialog moves
    // the focus there on the frame after it appears.
    for _ in 0..3 {
        f.cx.update(|window, cx| window.render_frame(cx));
        f.cx.run_until_parked();
    }
    // `press` sends the key-up too, which is when a button activates.
    f.cx.update(|window, cx| window.press("enter", cx));
    f.cx.run_until_parked();
    assert!(!closed.get());
    assert_eq!(f.shown(), "new old", "the key never reaches the text behind");
    assert!(!f.cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(std::fs::read(&path).unwrap(), b"old");

    let flag = closed.clone();
    f.cx.update(|window, cx| {
        request_close(&store, &name, window, cx, move |_, _| flag.set(true));
    });
    f.cx.run_until_parked();
    f.cx.update(|window, cx| window.click("close-save", cx));
    f.cx.run_until_parked();
    assert!(closed.get());
    assert_eq!(std::fs::read(&path).unwrap(), b"new old");
    assert!(f.cx.update(|_, cx| store.read(cx).find(&name).is_none()));
}

#[gpui_kit::test]
fn a_file_that_cannot_be_written_is_read_only(cx: &mut TestAppContext) {
    let dir = TempDir::new("ro");
    let path = dir.file("a.txt", b"keep");
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&path, perms.clone()).unwrap();
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("x");
    assert_eq!(f.shown(), "keep");
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(&path, perms).unwrap();
}

#[gpui_kit::test]
fn binary_files_are_never_shown_as_text(cx: &mut TestAppContext) {
    let dir = TempDir::new("bin");
    let path = dir.file("a.exe", b"MZ\x90\0\x03\0\0\0");
    let f = open(&path, cx);
    let document = f.document.clone();
    let binary = f.cx.update(|_, cx| {
        matches!(document.read(cx).content, crate::document::Content::Binary { bytes: 8 })
    });
    assert!(binary);
    // It says so and offers the way on.
    f.fake.answer("reveal_in_explorer", serde_json::Value::Null);
    let at = f
        .cx
        .debug_bounds("editor-reveal")
        .expect("Open in File Explorer is offered")
        .center();
    f.cx.simulate_click(at, gpui_kit::Modifiers::default());
    f.cx.run_until_parked();
    let asked: Vec<_> = f
        .fake
        .calls()
        .into_iter()
        .filter(|c| c.command == "reveal_in_explorer")
        .map(|c| c.args)
        .collect();
    assert_eq!(asked, [serde_json::json!({ "path": path.to_str().unwrap() })]);
}

#[gpui_kit::test]
fn a_failed_save_keeps_the_text(cx: &mut TestAppContext) {
    let dir = TempDir::new("fail");
    let path = dir.file("a.txt", b"caf\xe9");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("ctrl-end");
    // Windows-1252 cannot hold this.
    f.type_text("\u{4f60}");
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"caf\xe9");
    assert!(f.dirty());
    let document = f.document.clone();
    f.cx.update(|_, cx| match &document.read(cx).problem {
        Some(Problem::SaveFailed(why)) => assert!(why.contains("Windows-1252"), "{why}"),
        other => panic!("{other:?}"),
    });
    assert_eq!(f.shown(), "caf\u{e9}\u{4f60}");
}

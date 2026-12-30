//! Saving must never lose work: every kind of file, a refused write, and a
//! disk that changed or vanished under the editor.

use std::sync::Arc;

use aurora_host::{async_trait, FakeHost, Host, Value};
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, TestAppContext};

use crate::testing::TempDir;
use crate::tests::open;
use crate::{disk, editors, Content, Pane, Problem, WithDisk};

#[gpui_kit::test]
fn every_kind_of_file_is_saved_as_it_was_read(cx: &mut TestAppContext) {
    let dir = TempDir::new("kinds");
    let cases: [(&str, &[u8], &[u8]); 10] = [
        ("lf", b"a\nb\n", b"x"),
        ("crlf", b"a\r\nb\r\n", b"x"),
        ("no-newline", b"a\r\nb", b"x"),
        ("mixed", b"a\r\nb\nc\r\n", b"x"),
        ("cr", b"a\rb\r", b"x"),
        ("bom", b"\xef\xbb\xbfhi\r\n", b"x"),
        ("utf16le", b"\xff\xfeh\0i\0\r\0\n\0", b"x\0"),
        ("utf16be", b"\xfe\xff\0h\0i\0\n", b"\0x"),
        ("cp1252", b"caf\xe9 \x80 \x9f\r\n", b"x"),
        ("empty", b"", b"x"),
    ];
    let first = dir.file("first", b"");
    let f = open(&first, cx);
    let (store, cx) = (f.store.clone(), f.cx);
    for (name, bytes, added) in cases {
        let path = dir.file(name, bytes);
        let shown = path.to_str().unwrap();
        let document = cx.update(|window, cx| {
            store.update(cx, |store, cx| store.open(shown, window, cx))
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let editor = document.read(cx).editor().expect(name);
            editor.update(cx, |state, cx| {
                let end = state.text().len();
                state.set_selected_range(end..end, cx);
                state.insert("x", window, cx);
            });
        });
        cx.run_until_parked();
        assert!(cx.update(|_, cx| document.read(cx).dirty()), "{name}");
        cx.update(|window, cx| {
            document.update(cx, |d, cx| d.save(window, cx)).detach();
        });
        cx.run_until_parked();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            [bytes, added].concat(),
            "{name}"
        );
        assert!(!cx.update(|_, cx| document.read(cx).dirty()), "{name}");
    }
    // Nothing but the files themselves is left in the folder.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), cases.len() + 1);
}

/// Reads work; every write fails as a full disk does.
struct FullDisk(WithDisk);

#[async_trait]
impl Host for FullDisk {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        if command == disk::WRITE {
            return Err("There is not enough space on the disk. (os error 112)".into());
        }
        self.0.call(command, args).await
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.0.events(name)
    }
}

#[gpui_kit::test]
fn a_full_disk_keeps_the_text_and_says_so(cx: &mut TestAppContext) {
    let dir = TempDir::new("full");
    let path = dir.file("a.txt", b"old");
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(cx, theme::Appearance::Dark);
        crate::init(cx);
    });
    let host: Arc<dyn Host> = Arc::new(FullDisk(WithDisk(Arc::new(FakeHost::new()))));
    let shown = path.to_str().unwrap().to_string();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let store = editors(&host, window, cx);
        let pane = cx.new(|cx| Pane::new(store, &shown, window, cx));
        made = Some(pane.clone());
        Root::new(pane, window, cx)
    });
    cx.run_until_parked();
    let document = cx.update(|_, cx| made.unwrap().read(cx).document.clone());
    cx.update(|window, cx| {
        let editor = document.read(cx).editor().unwrap();
        editor.update(cx, |state, cx| state.insert("new ", window, cx));
    });
    cx.run_until_parked();
    let saved = cx.update(|window, cx| document.update(cx, |d, cx| d.save(window, cx)));
    cx.run_until_parked();
    cx.update(|_, cx| {
        let d = document.read(cx);
        assert!(d.dirty() && !d.saving);
        match &d.problem {
            Some(Problem::SaveFailed(why)) => assert!(why.contains("not enough space"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(d.editor().unwrap().read(cx).text().to_string(), "new old");
    });
    let answer = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = answer.clone();
    cx.update(|window, cx| {
        window
            .spawn(cx, async move |_| seen.set(Some(saved.await)))
            .detach();
    });
    cx.run_until_parked();
    assert_eq!(answer.get(), Some(false), "the save reports that it failed");
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
}

#[gpui_kit::test]
fn keeping_mine_after_an_undo_still_saves_mine(cx: &mut TestAppContext) {
    let dir = TempDir::new("keep-undo");
    let path = dir.file("a.txt", b"old\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("mine ");
    f.disk_changes(&path, b"theirs\n");
    f.keys("ctrl-z");
    assert_eq!(f.shown(), "old\n");
    let document = f.document.clone();
    f.cx.update(|_, cx| document.update(cx, |d, cx| d.keep_mine(cx)));
    assert!(f.dirty(), "it is not what is on disk");
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"old\n");
}

#[gpui_kit::test]
fn a_deleted_file_keeps_its_text_as_unsaved(cx: &mut TestAppContext) {
    let dir = TempDir::new("deleted");
    let path = dir.file("a.txt", b"only copy\r\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    std::fs::remove_file(&path).unwrap();
    f.fake.emit(
        "fs-changed",
        serde_json::json!({ "paths": [path.to_str().unwrap()], "kind": "remove" }),
    );
    f.cx.run_until_parked();
    assert_eq!(f.shown(), "only copy\n");
    assert!(f.dirty(), "closing this tab would lose it");
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"only copy\r\n");
    assert!(!f.dirty());
}

#[gpui_kit::test]
fn a_file_made_again_by_someone_else_is_not_overwritten(cx: &mut TestAppContext) {
    let dir = TempDir::new("again");
    let path = dir.file("a.txt", b"old");
    let mut f = open(&path, cx);
    f.focus_editor();
    std::fs::remove_file(&path).unwrap();
    f.disk_changes_of_a_missing_file(&path);
    // Back with other text, and no watcher event this time.
    std::fs::write(&path, b"other").unwrap();
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"other");
    assert_eq!(f.shown(), "old");
}

#[gpui_kit::test]
fn a_file_turned_binary_is_not_written_over_without_being_asked(cx: &mut TestAppContext) {
    let dir = TempDir::new("binary");
    let path = dir.file("a.txt", b"old");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("mine ");
    std::fs::write(&path, b"\0\x01\x02").unwrap();
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"\0\x01\x02");
    let document = f.document.clone();
    f.cx.update(|_, cx| {
        assert!(matches!(document.read(cx).problem, Some(Problem::Unreadable(_))));
    });
    f.keys("ctrl-s");
    assert_eq!(std::fs::read(&path).unwrap(), b"\0\x01\x02", "Ctrl+S is not an answer");
    f.cx.update(|window, cx| {
        document.update(cx, |d, cx| {
            d.keep_mine(cx);
            d.save(window, cx).detach();
        });
    });
    f.cx.run_until_parked();
    assert_eq!(std::fs::read(&path).unwrap(), b"mine old");
}

#[gpui_kit::test]
fn a_clean_file_turned_binary_stops_showing_old_text(cx: &mut TestAppContext) {
    let dir = TempDir::new("clean-binary");
    let path = dir.file("a.txt", b"old");
    let mut f = open(&path, cx);
    f.disk_changes(&path, b"\0\x01\x02");
    let document = f.document.clone();
    f.cx.update(|_, cx| {
        assert!(matches!(document.read(cx).content, Content::Binary { bytes: 3 }));
        assert!(!document.read(cx).dirty());
    });
}

#[gpui_kit::test]
fn save_all_writes_every_changed_file(cx: &mut TestAppContext) {
    let dir = TempDir::new("all");
    let (a, b) = (dir.file("a.txt", b"a"), dir.file("b.txt", b"b"));
    let mut f = open(&a, cx);
    let store = f.store.clone();
    let other = f.cx.update(|window, cx| {
        store.update(cx, |store, cx| store.open(b.to_str().unwrap(), window, cx))
    });
    f.cx.run_until_parked();
    f.focus_editor();
    f.type_text("1");
    f.cx.update(|window, cx| {
        let editor = other.read(cx).editor().unwrap();
        editor.update(cx, |state, cx| state.insert("2", window, cx));
    });
    f.cx.run_until_parked();
    f.keys("ctrl-alt-s");
    assert_eq!(std::fs::read(&a).unwrap(), b"1a");
    assert_eq!(std::fs::read(&b).unwrap(), b"2b");
    assert!(f.cx.update(|_, cx| store.read(cx).dirty_paths(cx).is_empty()));
}

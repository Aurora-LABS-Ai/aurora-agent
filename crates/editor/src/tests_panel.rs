//! The editor inside the real side panel.

use std::rc::Rc;
use std::sync::Arc;

use aurora_host::{FakeHost, Host};
use aurora_panels::{Dock, Registry, Surface};
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};

use crate::testing::TempDir;
use crate::{Editors, PanelEditor, WithDisk};

fn dock<'a>(
    root: &std::path::Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Dock>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(cx, theme::Appearance::Dark);
        crate::init(cx);
    });
    let host: Arc<dyn Host> = Arc::new(WithDisk(Arc::new(FakeHost::new())));
    let editor = PanelEditor::new(host.clone());
    editor.set_root(Some(root.to_string_lossy().into_owned()));
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let registry = Registry::default().with_editor(Rc::clone(&editor) as _);
        let dock = cx.new(|cx| Dock::new(host.clone(), registry, Surface::Build, cx));
        editor.attach(&dock, window, cx);
        made = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    (made.unwrap(), cx)
}

fn open(dock: &Entity<Dock>, path: &str, line: usize, column: usize, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        dock.update(cx, |dock, cx| {
            assert!(dock.open_file(path, line, column, window, cx));
        })
    });
    cx.run_until_parked();
}

fn store(cx: &mut VisualTestContext) -> Entity<Editors> {
    cx.update(|_, cx| Editors::shared(cx).expect("opened"))
}

fn cursor(path: &str, cx: &mut VisualTestContext) -> (u32, u32) {
    let store = store(cx);
    cx.update(|_, cx| {
        let document = store.read(cx).find(path).expect("open");
        let at = document.read(cx).editor().unwrap().read(cx).cursor_position();
        (at.line, at.character)
    })
}

fn text(path: &str, cx: &mut VisualTestContext) -> String {
    let store = store(cx);
    cx.update(|_, cx| {
        let document = store.read(cx).find(path).expect("open");
        let editor = document.read(cx).editor().unwrap();
        editor.read(cx).text().to_string()
    })
}

#[gpui_kit::test]
fn a_file_is_one_tab_that_opens_at_the_line_and_keeps_its_place(cx: &mut TestAppContext) {
    let dir = TempDir::new("tab");
    let lines: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    let path = dir.file("a.rs", lines.as_bytes());
    let path = path.to_str().unwrap();
    let (dock, cx) = dock(dir.path(), cx);

    open(&dock, path, 120, 3, cx);
    assert_eq!(cursor(path, cx), (119, 2));

    // From the Files tree (1:1): the tab is shown again, the reader stays put.
    open(&dock, path, 1, 1, cx);
    assert_eq!(cursor(path, cx), (119, 2));
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 1);

    // A chat link to another line moves there.
    open(&dock, path, 7, 1, cx);
    assert_eq!(cursor(path, cx), (6, 0));
}

#[gpui_kit::test]
fn typing_in_the_panel_marks_the_tab_and_saving_clears_it(cx: &mut TestAppContext) {
    let dir = TempDir::new("dirty");
    let path = dir.file("a.py", b"def f():\n");
    let path = path.to_str().unwrap().to_string();
    let (dock, cx) = dock(dir.path(), cx);
    open(&dock, &path, 3, 1, cx);
    assert!(!cx.update(|_, cx| dock.read(cx).has_unsaved_files()));

    // Tab indents the text: the panel's own Tab handling does not take it.
    cx.simulate_keystrokes("tab");
    cx.simulate_input("pass");
    cx.run_until_parked();
    assert_eq!(text(&path, cx), "def f():\n    pass");
    assert!(cx.update(|_, cx| dock.read(cx).has_unsaved_files()));

    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| dock.read(cx).has_unsaved_files()));
    assert_eq!(std::fs::read(&path).unwrap(), b"def f():\n    pass");
}

#[gpui_kit::test]
fn closing_a_clean_tab_lets_the_file_go(cx: &mut TestAppContext) {
    let dir = TempDir::new("close-tab");
    let path = dir.file("a.txt", b"a");
    let path = path.to_str().unwrap();
    let (dock, cx) = dock(dir.path(), cx);
    open(&dock, path, 1, 1, cx);
    let store = store(cx);
    cx.update(|window, cx| {
        dock.update(cx, |dock, cx| {
            let id = dock.active().unwrap();
            dock.close(id, window, cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.update(|_, cx| store.read(cx).find(path).is_none()));
}

#[gpui_kit::test]
fn switching_tabs_keeps_the_text_cursor_and_undo(cx: &mut TestAppContext) {
    let dir = TempDir::new("switch");
    let (a, b) = (dir.file("a.txt", b"one\ntwo\n"), dir.file("b.txt", b"b\n"));
    let (a, b) = (a.to_str().unwrap().to_string(), b.to_str().unwrap().to_string());
    let (dock, cx) = dock(dir.path(), cx);
    open(&dock, &a, 2, 2, cx);
    cx.simulate_input("X");
    cx.run_until_parked();
    open(&dock, &b, 1, 1, cx);
    open(&dock, &a, 1, 1, cx);
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 2);
    assert_eq!(text(&a, cx), "one\ntXwo\n");
    assert_eq!(cursor(&a, cx), (1, 2));
}

#[gpui_kit::test]
fn closing_a_changed_tab_offers_to_save_it(cx: &mut TestAppContext) {
    let dir = TempDir::new("close-dirty");
    let path = dir.file("a.txt", b"old");
    let path = path.to_str().unwrap().to_string();
    let (dock, cx) = dock(dir.path(), cx);
    open(&dock, &path, 1, 1, cx);
    cx.simulate_input("new ");
    cx.run_until_parked();
    let close = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            dock.update(cx, |dock, cx| {
                let id = dock.active().unwrap();
                dock.close(id, window, cx);
            })
        });
        for _ in 0..3 {
            cx.update(|window, cx| window.render_frame(cx));
            cx.run_until_parked();
        }
    };
    close(cx);
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 1, "it asks");
    cx.update(|window, cx| window.click("close-save", cx));
    cx.run_until_parked();
    assert_eq!(std::fs::read(&path).unwrap(), b"new old");
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 0);
    let store = store(cx);
    assert!(cx.update(|_, cx| store.read(cx).find(&path).is_none()));
}

#[gpui_kit::test]
fn a_deleted_file_is_named_on_its_tab_and_a_missing_one_says_why(cx: &mut TestAppContext) {
    let dir = TempDir::new("gone-tab");
    let path = dir.file("a.txt", b"a");
    let path = path.to_str().unwrap();
    let (dock, cx) = dock(dir.path(), cx);
    open(&dock, path, 1, 1, cx);
    std::fs::remove_file(path).unwrap();
    let store = store(cx);
    cx.update(|window, cx| {
        let document = store.read(cx).find(path).unwrap();
        document.update(cx, |document, cx| document.check_disk(window, cx));
    });
    cx.run_until_parked();
    let title = cx.update(|_, cx| dock.read(cx).tabs().next().unwrap().1.title.clone());
    assert_eq!(title, "a.txt (deleted)");
    assert!(cx.update(|_, cx| dock.read(cx).has_unsaved_files()));

    let missing = dir.path().join("no.txt");
    let missing = missing.to_str().unwrap();
    open(&dock, missing, 1, 1, cx);
    cx.update(|_, cx| {
        let document = store.read(cx).find(missing).unwrap();
        match &document.read(cx).content {
            crate::Content::Failed(why) => assert_eq!(why, "The file does not exist."),
            _ => panic!("it opened"),
        }
    });
}

#[gpui_kit::test]
fn markdown_opens_as_a_page_and_a_link_opens_its_file(cx: &mut TestAppContext) {
    let dir = TempDir::new("md");
    let page = dir.file("a.md", b"# Title\n\n[next](sub/b.txt)\n");
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    dir.file("sub/b.txt", b"b\n");
    let page = page.to_str().unwrap().to_string();
    let (dock, cx) = dock(dir.path(), cx);
    open(&dock, &page, 1, 1, cx);
    let store = store(cx);
    let rendered = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| store.read(cx).find(&page).unwrap().read(cx).rendered)
    };
    assert!(rendered(cx));
    // Typing on the page changes nothing: there is no cursor to see.
    cx.simulate_input("x");
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| dock.read(cx).has_unsaved_files()));

    cx.update(|_, cx| {
        store.update(cx, |_, cx| {
            cx.emit(crate::EditorsEvent::Link {
                from: page.clone().into(),
                href: "sub/b.txt".into(),
            })
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 2);

    // Asked for a line, the text is shown.
    open(&dock, &page, 3, 1, cx);
    assert!(!rendered(cx));
    assert_eq!(cursor(&page, cx), (2, 0));
}

#[gpui_kit::test]
fn leaving_a_tab_saves_it_and_closing_without_saving_does_not(cx: &mut TestAppContext) {
    let dir = TempDir::new("auto-tab");
    let (a, b) = (dir.file("a.txt", b"old"), dir.file("b.txt", b"b"));
    let (a, b) = (a.to_str().unwrap().to_string(), b.to_str().unwrap().to_string());
    let (dock, cx) = dock(dir.path(), cx);
    open(&dock, &a, 1, 1, cx);
    let store = store(cx);
    let auto = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            store.update(cx, |store, cx| {
                store.set_auto_save(crate::AutoSave::OnFocusChange, cx)
            })
        });
    };
    auto(cx);
    cx.simulate_input("new ");
    cx.run_until_parked();
    open(&dock, &b, 1, 1, cx);
    for _ in 0..3 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
    assert_eq!(std::fs::read(&a).unwrap(), b"new old");

    open(&dock, &a, 1, 1, cx);
    auto(cx);
    cx.simulate_input("unwanted ");
    cx.run_until_parked();
    cx.update(|window, cx| {
        dock.update(cx, |dock, cx| {
            let id = dock.active().unwrap();
            dock.close(id, window, cx);
        })
    });
    for _ in 0..3 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.click("close-discard", cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 1);
    assert_eq!(std::fs::read(&a).unwrap(), b"new old");
}

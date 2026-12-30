//! What the Kit's editor does for us, checked by real keys, and what we add
//! to it.

use gpui_kit::TestAppContext;

use crate::testing::TempDir;
use crate::tests::{open, Fixture};

fn folds(f: &mut Fixture) -> Vec<(usize, usize)> {
    let document = f.document.clone();
    f.cx.update(|_, cx| {
        let editor = document.read(cx).editor().unwrap();
        editor
            .read(cx)
            .fold_candidates()
            .iter()
            .map(|f| (f.start_line, f.end_line))
            .collect()
    })
}

fn selections(f: &mut Fixture) -> Vec<(usize, usize)> {
    let document = f.document.clone();
    f.cx.update(|_, cx| {
        let editor = document.read(cx).editor().unwrap();
        let mut all: Vec<_> = editor
            .read(cx)
            .selections()
            .into_iter()
            .map(|(r, _)| (r.start, r.end))
            .collect();
        all.sort_unstable();
        all
    })
}

#[gpui_kit::test]
fn braces_fold(cx: &mut TestAppContext) {
    let dir = TempDir::new("fold-rs");
    let path = dir.file("a.rs", b"fn a() {\n    b();\n}\nfn c() {\n}\n");
    let mut f = open(&path, cx);
    assert!(folds(&mut f).contains(&(0, 2)), "{:?}", folds(&mut f));
}

#[gpui_kit::test]
fn python_folds_by_indentation_and_stays_so_while_typing(cx: &mut TestAppContext) {
    let dir = TempDir::new("fold-py");
    let path = dir.file("a.py", b"def a():\n    x = {\n        1\n    }\n\ny = 1\n");
    let mut f = open(&path, cx);
    assert_eq!(folds(&mut f), [(0, 3), (1, 2)]);
    f.focus_editor();
    f.keys("ctrl-end");
    f.type_text("def b():");
    f.keys("enter");
    f.type_text("pass");
    assert_eq!(folds(&mut f), [(0, 3), (1, 2), (6, 7)]);
}

#[gpui_kit::test]
fn ctrl_d_adds_a_cursor_at_the_next_same_word(cx: &mut TestAppContext) {
    let dir = TempDir::new("ctrl-d");
    let path = dir.file("a.txt", b"one ones one two one\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("ctrl-d");
    assert_eq!(selections(&mut f), [(0, 3)]);
    f.keys("ctrl-d ctrl-d");
    assert_eq!(selections(&mut f), [(0, 3), (9, 12), (17, 20)], "not \"ones\"");
    f.type_text("1");
    assert_eq!(f.shown(), "1 ones 1 two 1\n");
    f.keys("ctrl-z");
    assert_eq!(f.shown(), "one ones one two one\n");
}

#[gpui_kit::test]
fn several_cursors_wrap_and_undo(cx: &mut TestAppContext) {
    let dir = TempDir::new("cursors");
    let path = dir.file("a.txt", b"a\nb\nc\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("ctrl-alt-down ctrl-alt-down");
    f.type_text("- ");
    assert_eq!(f.shown(), "- a\n- b\n- c\n");
    f.keys("ctrl-z");
    assert_eq!(f.shown(), "a\nb\nc\n");
    f.keys("ctrl-y");
    assert_eq!(f.shown(), "- a\n- b\n- c\n");

    let wrapped = |f: &mut Fixture| {
        let document = f.document.clone();
        f.cx.update(|_, cx| document.read(cx).wrap)
    };
    assert!(!wrapped(&mut f));
    f.keys("alt-z");
    assert!(wrapped(&mut f));
}

#[gpui_kit::test]
fn a_tab_indented_file_is_indented_with_tabs(cx: &mut TestAppContext) {
    let dir = TempDir::new("tabs");
    let path = dir.file("a.go", b"func a() {\n\tb()\n}\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("down end enter");
    f.type_text("c()");
    assert_eq!(f.shown(), "func a() {\n\tb()\n\tc()\n}\n");
    f.keys("tab");
    assert_eq!(f.shown(), "func a() {\n\tb()\n\tc()\t\n}\n");
}

#[gpui_kit::test]
fn find_and_replace_every_match(cx: &mut TestAppContext) {
    let dir = TempDir::new("find");
    let path = dir.file("a.txt", b"cat Cat category\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("ctrl-f");
    f.type_text("cat");
    let document = f.document.clone();
    let replace = |f: &mut Fixture| {
        f.cx.update(|window, cx| {
            let editor = document.read(cx).editor().unwrap();
            editor.update(cx, |state, cx| {
                state.set_search_whole_word(true, cx);
                state.replace_all_search_matches("dog", window, cx);
            });
        });
        f.cx.run_until_parked();
    };
    replace(&mut f);
    assert_eq!(f.shown(), "dog dog category\n");
}

#[gpui_kit::test]
fn a_line_far_down_a_long_file_is_on_screen(cx: &mut TestAppContext) {
    let dir = TempDir::new("far");
    let text: String = (1..=20_000).map(|n| format!("line {n}\n")).collect();
    let path = dir.file("a.txt", text.as_bytes());
    let f = open(&path, cx);
    let (store, name) = (f.store.clone(), path.to_str().unwrap().to_string());
    f.cx.update(|window, cx| {
        store.update(cx, |store, cx| {
            store.open_at(&name, crate::Place::line(15_000), window, cx)
        })
    });
    for _ in 0..3 {
        f.cx.run_until_parked();
        f.cx.update(|window, cx| {
            gpui_kit::test::TestWindowExt::render_frame(window, cx)
        });
    }
    let document = f.document.clone();
    let rows = f.cx.update(|_, cx| {
        let editor = document.read(cx).editor().unwrap();
        editor.read(cx).visible_row_range().unwrap()
    });
    assert!(rows.contains(&14_999), "{rows:?}");
}

#[gpui_kit::test]
fn brackets_close_themselves_and_a_picture_is_shown_as_one(cx: &mut TestAppContext) {
    let dir = TempDir::new("auto");
    let path = dir.file("a.rs", b"");
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(3, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let picture = dir.file("p.png", &png.into_inner());
    let mut f = open(&path, cx);
    f.focus_editor();
    f.type_text("f(");
    assert_eq!(f.shown(), "f()");

    let store = f.store.clone();
    let document = f.cx.update(|window, cx| {
        store.update(cx, |store, cx| store.open(picture.to_str().unwrap(), window, cx))
    });
    f.cx.run_until_parked();
    f.cx.update(|_, cx| {
        assert!(matches!(
            document.read(cx).content,
            crate::Content::Picture {
                size: Some((3, 2)),
                ..
            }
        ));
    });
}

#[gpui_kit::test]
fn lines_that_differ_from_git_are_marked_as_you_type(cx: &mut TestAppContext) {
    let dir = TempDir::new("git");
    let path = dir.file("a.txt", b"one\r\nTWO\r\nthree\r\n");
    let mut f = open(&path, cx);
    f.fake.answer(
        "git_get_file_versions",
        serde_json::json!({ "originalContent": "one\r\ntwo\r\nthree\r\n", "modifiedContent": "" }),
    );
    let store = f.store.clone();
    let root = dir.path().to_str().unwrap().to_string();
    let document = f.document.clone();
    f.cx.update(|_, cx| {
        store.update(cx, |store, _| store.root = Some(root.clone()));
        document.update(cx, |document, cx| {
            document.git.root = Some(root);
            document.git_read(cx);
        });
    });
    f.cx.run_until_parked();
    let rows = |f: &mut Fixture| f.cx.update(|_, cx| document.read(cx).git_rows(cx));
    assert_eq!(rows(&mut f), [1]);
    let asked = f.fake.calls();
    let asked = asked.iter().find(|c| c.command == "git_get_file_versions").unwrap();
    assert_eq!(asked.args["filePath"], "a.txt");

    f.focus_editor();
    f.keys("ctrl-end");
    f.type_text("four");
    f.cx.executor().advance_clock(std::time::Duration::from_secs(1));
    f.cx.run_until_parked();
    assert_eq!(rows(&mut f), [1, 3]);
}

#[gpui_kit::test]
fn the_word_and_bracket_at_the_cursor_are_framed(cx: &mut TestAppContext) {
    let dir = TempDir::new("frames");
    let path = dir.file("a.rs", b"let a = f(a);\n");
    let mut f = open(&path, cx);
    f.focus_editor();
    f.keys("right right right right");
    f.cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::render_frame(window, cx)
    });
    let pane = f.pane.clone();
    let framed = f.cx.update(|_, cx| pane.read(cx).framed(cx));
    assert_eq!(framed, [4..5, 10..11]);
}

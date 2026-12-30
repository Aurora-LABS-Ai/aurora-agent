//! The Files tree: indent guides over five levels, the keys, typing to jump,
//! the chosen file apart from the keyboard's row, change marks clear of the
//! scrollbar, long names keeping their extension, and showing a file opened
//! from elsewhere.
#[path = "../examples/support/files.rs"]
mod data;

use aurora_host::FakeHost;
use aurora_panels::files::Files;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{
    px, size, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext,
};
use serde_json::{json, Value};
use std::{cell::RefCell, rc::Rc, sync::Arc};

const ROOT: &str = "D:\\demo\\tree";
const LONG: &str = "a-very-long-component-name-that-cannot-fit-in-a-narrow-panel.test.tsx";

fn row(parent: &str, name: &str, dir: bool) -> Value {
    json!({"name": name, "path": format!("{parent}\\{name}"), "is_file": !dir, "is_dir": dir})
}

/// a/b/c/d/e.rs, a/b/s.txt, a long name and z.md.
fn host() -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    host.answer("start_fs_watcher", Value::Null)
        .answer("git_is_repository", json!(true))
        .answer(
            "git_get_status",
            json!({"staged": [], "untracked": [], "conflicted": [],
                   "unstaged": [{"path": "a/b/c/d/e.rs", "status": "modified"}]}),
        )
        .answer_with("read_directory", |args| {
            let path = args["path"].as_str().unwrap();
            let rows = match path.strip_prefix(ROOT).unwrap() {
                "" => vec![row(path, "a", true), row(path, LONG, false), row(path, "z.md", false)],
                "\\a" => vec![row(path, "b", true)],
                "\\a\\b" => vec![row(path, "c", true), row(path, "s.txt", false)],
                "\\a\\b\\c" => vec![row(path, "d", true)],
                "\\a\\b\\c\\d" => vec![row(path, "e.rs", false)],
                _ => vec![],
            };
            Ok(Value::Array(rows))
        });
    host
}

fn open(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<Dock>, Rc<data::Recorder>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let editor = Rc::new(data::Recorder::default());
    let made = Rc::new(RefCell::new(None));
    let (slot, given) = (made.clone(), editor.clone());
    let source = host();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let registry = Registry::default().with_files(ROOT).with_editor(given);
        let dock = cx.new(|cx| Dock::new(source, registry, Surface::Build, cx));
        dock.update(cx, |dock, cx| dock.open(Tab::panel(Kind::Files), window, cx));
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(px(width), px(900.)));
    cx.run_until_parked();
    let dock = made.borrow().clone().unwrap();
    (dock, editor, cx)
}

fn files(dock: &Entity<Dock>, cx: &mut VisualTestContext) -> Entity<Files> {
    cx.update(|_, cx| dock.read(cx).files().expect("the Files tab"))
}

fn unfold(tree: &Entity<Files>, cx: &mut VisualTestContext) {
    for folder in ["\\a", "\\a\\b", "\\a\\b\\c", "\\a\\b\\c\\d"] {
        cx.update(|_, cx| tree.update(cx, |t, cx| t.expand(&format!("{ROOT}{folder}"), cx)));
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
        .center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn guides(tree: &Entity<Files>, cx: &mut VisualTestContext, row: usize) -> Vec<bool> {
    cx.update(|_, cx| tree.read(cx).guides(row))
}

/// (the keyboard's row, the chosen row)
fn at(tree: &Entity<Files>, cx: &mut VisualTestContext) -> (Option<usize>, Option<usize>) {
    cx.update(|_, cx| (tree.read(cx).cursor(), tree.read(cx).chosen()))
}

#[gpui_kit::test]
fn guides_run_unbroken_to_the_last_child_and_the_chosen_folder_is_stronger(
    cx: &mut TestAppContext,
) {
    let (dock, _, cx) = open(cx, 700.);
    let tree = files(&dock, cx);
    unfold(&tree, cx);
    // a, b, c, d, e.rs, s.txt, the long name, z.md
    let quiet = |n: usize| vec![false; n];
    for (row, levels) in [0, 1, 2, 3, 4, 2, 0, 0].into_iter().enumerate() {
        assert_eq!(guides(&tree, cx, row), quiet(levels), "row {row}");
    }
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let line = |cx: &mut VisualTestContext, name: &'static str| {
        cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"))
    };
    // Level 0 runs from b to s.txt, one straight line without a gap.
    let level0 = [
        line(cx, "guide-1-0"),
        line(cx, "guide-2-0"),
        line(cx, "guide-3-0"),
        line(cx, "guide-4-0"),
        line(cx, "guide-5-0"),
    ];
    for pair in level0.windows(2) {
        assert_eq!(pair[0].left(), pair[1].left());
        assert!(pair[1].top() <= pair[0].bottom() + px(0.01), "{pair:?}");
    }
    assert!(cx.debug_bounds("guide-6-0").is_none(), "it ends at the last child");
    // One step per level.
    assert!(line(cx, "guide-4-1").left() > line(cx, "guide-4-0").left());

    // The folder holding the chosen file: only its guide, only its rows.
    // Opening it shows its editor tab; the tree is then looked at again.
    click(cx, "file-5");
    cx.update(|window, cx| dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Files), window, cx)));
    for _ in 0..6 {
        cx.run_until_parked();
    }
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = files(&dock, cx);
    assert_eq!(at(&tree, cx), (Some(5), Some(5)));
    for row in 2..=5 {
        let found = guides(&tree, cx, row);
        assert!(found[1] && !found[0], "row {row}: {found:?}");
    }
    assert_eq!(guides(&tree, cx, 1), [false]);
    assert!(cx.debug_bounds("strong-guide-2-1").is_some());
}

#[gpui_kit::test]
fn the_keys_move_and_fold_as_an_explorer_and_the_chosen_file_stays(cx: &mut TestAppContext) {
    let (dock, editor, cx) = open(cx, 700.);
    let tree = files(&dock, cx);
    // z.md is chosen by a click; a file opens in the editor.
    click(cx, "file-2");
    assert_eq!(editor.0.borrow()[0].0, format!("{ROOT}\\z.md"));
    cx.update(|window, cx| dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Files), window, cx)));
    cx.run_until_parked();
    let tree = files(&dock, cx);
    let keys = |cx: &mut VisualTestContext, keys: &str| {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
    };
    // The keyboard goes to the tree by clicking a folder, which unfolds it.
    click(cx, "file-0");
    assert_eq!(cx.update(|_, cx| tree.read(cx).count()), 4);
    let chosen = |cx: &mut VisualTestContext, tree: &Entity<Files>| {
        cx.update(|_, cx| {
            let t = tree.read(cx);
            t.chosen().and_then(|i| t.path(i).map(str::to_owned))
        })
    };
    keys(cx, "end");
    assert_eq!(at(&tree, cx).0, Some(3));
    assert_eq!(chosen(cx, &tree), Some(format!("{ROOT}\\z.md")), "it stays put");
    keys(cx, "home");
    assert_eq!(at(&tree, cx).0, Some(0));
    keys(cx, "right");
    assert_eq!(at(&tree, cx).0, Some(1), "right on an open folder goes in");
    keys(cx, "left");
    assert_eq!(at(&tree, cx).0, Some(0), "left goes to the parent");
    keys(cx, "left");
    assert_eq!(cx.update(|_, cx| tree.read(cx).count()), 3, "and closes it");
    keys(cx, "right");
    assert_eq!(cx.update(|_, cx| tree.read(cx).count()), 4);
    keys(cx, "down down");
    assert_eq!(at(&tree, cx).0, Some(2));
    // Typing jumps to a name.
    keys(cx, "z");
    assert_eq!(at(&tree, cx).0, Some(3));
    keys(cx, "home");
    keys(cx, "a - v");
    assert_eq!(at(&tree, cx).0, Some(2), "more letters narrow it");
    keys(cx, "enter");
    assert_eq!(editor.0.borrow().last().unwrap().0, format!("{ROOT}\\{LONG}"));
}

#[gpui_kit::test]
fn a_file_opened_from_elsewhere_is_unfolded_to_and_chosen(cx: &mut TestAppContext) {
    let (dock, _, cx) = open(cx, 700.);
    let path = "D:/demo/tree/a/b/c/d/e.rs";
    cx.update(|window, cx| {
        dock.update(cx, |d, cx| assert!(d.open_file(path, 1, 1, window, cx)));
    });
    cx.run_until_parked();
    cx.update(|window, cx| dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Files), window, cx)));
    for _ in 0..6 {
        cx.run_until_parked();
    }
    let tree = files(&dock, cx);
    let (cursor, chosen) = at(&tree, cx);
    assert_eq!(chosen, Some(4));
    assert_eq!(cursor, Some(4));
}

#[gpui_kit::test]
fn marks_clear_the_scrollbar_and_a_long_name_keeps_its_extension(cx: &mut TestAppContext) {
    let (dock, _, cx) = open(cx, 320.);
    let tree = files(&dock, cx);
    unfold(&tree, cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let room = cx.debug_bounds("tree").unwrap();
    for name in ["git-0", "git-1", "git-4"] {
        let mark = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"));
        assert!(
            mark.right() <= room.right() - theme::SCROLLBAR_WIDTH + px(0.5),
            "{name} {mark:?} in {room:?}"
        );
    }
    assert!(cx.debug_bounds("git-5").is_none(), "s.txt is unchanged");
    let row = cx.debug_bounds("file-6").expect("the long name's row");
    let extension = cx.debug_bounds("extension-6").unwrap();
    assert!(extension.size.width > px(0.) && extension.right() <= row.right());
    let short = cx.debug_bounds("file-0").unwrap();
    assert!(row.size.width == short.size.width, "no sideways scrolling");
    // As tall as VS Code's rows at this size, or a little more.
    assert!(row.size.height <= px(24.), "{row:?}");
}

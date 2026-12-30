//! A tree row's arrow belongs to its folder: rows arriving above it, or coming
//! back into view, must not turn it.

#[path = "../examples/support/files.rs"]
mod data;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use aurora_host::FakeHost;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{point, size, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};
use serde_json::json;

/// Draws until nothing on screen is still moving.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.executor().advance_clock(theme::motion::BASE);
        cx.run_until_parked();
        if moving(cx) == 0 {
            return;
        }
    }
    panic!("the tree never came to rest");
}

/// Draws one frame and counts what asked for another, which a turning arrow
/// does for as long as it turns.
fn moving(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx)
    })
}

/// Whether anything is still turning after the one frame a press or a scroll
/// asks for by itself.
fn turning(cx: &mut VisualTestContext) -> bool {
    moving(cx);
    moving(cx) > 0
}

#[gpui_kit::test]
fn an_arrow_stays_with_its_folder_when_rows_arrive_above_it(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    data::register(&host, 10);
    let grown = Arc::new(AtomicBool::new(false));
    let more = grown.clone();
    host.answer_with("read_directory", move |args| {
        let path = args["path"].as_str().unwrap();
        let folder = |name: &str| {
            json!({"name": name, "path": format!("{path}\\{name}"), "is_file": false, "is_dir": true})
        };
        let mut rows = vec![];
        if path == data::ROOT {
            if more.load(Ordering::SeqCst) {
                rows.push(folder("aaa"));
            }
            rows.extend(["docs", "src", "tests"].map(folder));
        } else if path.ends_with("src") {
            rows.push(folder("deeper"));
        } else if path.ends_with("tests") {
            // More than a screen of them.
            rows.extend((0..300).map(|i| folder(&format!("case-{i:03}"))));
        }
        Ok(serde_json::Value::Array(rows))
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let registry = Registry::default().with_files(data::ROOT);
        let mut dock = Dock::new(host.clone(), registry, Surface::Build, cx);
        dock.open(Tab::panel(Kind::Files), window, cx);
        dock
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    settle(cx);

    // Open "src", the second row, and watch that its arrow does turn.
    let src = cx.debug_bounds("file-1").expect("src").center();
    cx.simulate_click(src, Modifiers::default());
    cx.run_until_parked();
    assert!(turning(cx), "a press turns the arrow");
    settle(cx);

    // A folder appears above it on disk: the open row moves down one, and the
    // row that takes its place is closed.
    grown.store(true, Ordering::SeqCst);
    host.emit(
        "fs-changed",
        json!({"kind": "create", "paths": [format!("{}\\aaa", data::ROOT)]}),
    );
    cx.run_until_parked();
    cx.executor().advance_clock(theme::motion::FAST);
    cx.run_until_parked();
    assert!(cx.debug_bounds("file-4").is_some(), "the new row is in");
    assert!(!turning(cx), "an arrow turned on its own");

    // Open "tests" too, then scroll its open row and "src" out of sight and
    // back: they come back already turned.
    let tests = cx.debug_bounds("file-4").expect("tests").center();
    cx.simulate_click(tests, Modifiers::default());
    cx.run_until_parked();
    settle(cx);
    let tree = cx.debug_bounds("tree").expect("the tree").center();
    let scroll = |cx: &mut VisualTestContext, lines: f32| {
        cx.simulate_event(ScrollEvent {
            position: tree,
            delta: ScrollDelta::Lines(point(0., lines)),
            ..Default::default()
        });
        cx.run_until_parked();
    };
    scroll(cx, -500.);
    settle(cx);
    assert!(cx.debug_bounds("file-1").is_none(), "the folders are out of sight");
    scroll(cx, 500.);
    assert!(cx.debug_bounds("file-2").is_some(), "and back");
    assert!(!turning(cx), "a row turned its arrow on arrival");
}

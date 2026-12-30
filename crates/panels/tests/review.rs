//! Review against the engine's saved-chat shape, inside the real panel.
use aurora_host::FakeHost;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{size, AppContext as _, TestAppContext};
use serde_json::{json, Value};
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn edit(path: &str, old: &str, new: &str) -> Value {
    json!({"id": path, "name": "file_edit", "arguments": json!({"path": path}).to_string(),
        "result": json!({"path": path, "oldContent": old, "newContent": new}).to_string()})
}

#[gpui_kit::test]
fn lists_folds_refreshes_and_says_why_it_cannot_read(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    let calls: Vec<Value> = (0..4)
        .map(|i| edit(&format!("src/{i}.rs"), "a\n", "b\n"))
        .collect();
    host.answer(
        "thread_load",
        json!({"messages": [
            {"role": "user", "content": "go"},
            {"role": "assistant", "tool_calls": calls},
            {"role": "user", "content": "and"},
            {"role": "assistant", "content": "nothing changed"},
        ]}),
    );
    let made = Rc::new(RefCell::new(None));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let dock = cx.new(|cx| {
            Dock::new(
                source,
                Registry::default().with_agents("chat-1"),
                Surface::Build,
                cx,
            )
        });
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    let dock = made.borrow().clone().unwrap();
    cx.update(|window, cx| {
        assert!(dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Review), window, cx)))
    });
    cx.run_until_parked();
    let review = cx.update(|_, cx| dock.read(cx).review().expect("mounted"));
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    cx.update(|_, cx| {
        let listed = review.read(cx).listed();
        assert_eq!(listed.len(), 4);
        // Four files are too many to open by themselves.
        assert!(listed.iter().all(|(_, open, _)| !open));
    });

    // What a person opened survives leaving the tab.
    cx.update(|_, cx| review.update(cx, |r, cx| r.toggle("src/1.rs", cx)));
    cx.update(|window, cx| {
        dock.update(cx, |d, cx| d.open(Tab::panel(Kind::New), window, cx));
        dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Review), window, cx));
    });
    cx.run_until_parked();
    let review = cx.update(|_, cx| dock.read(cx).review().expect("mounted again"));
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    cx.update(|_, cx| assert!(review.read(cx).listed()[1].1));

    // A turn that ends is read again, and a failed read is said.
    host.fail("thread_load", "disk is locked");
    host.emit("agent_turn_complete", json!({}));
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(review.read(cx).error(), Some("disk is locked")));
}

#[gpui_kit::test]
fn an_edit_card_brings_review_to_its_file(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    let calls: Vec<Value> = (0..6).map(|i| edit(&format!("src/{i}.rs"), "a\n", "b\n")).collect();
    host.answer("thread_load", json!({"messages": [{"role": "assistant", "tool_calls": calls}]}));
    let made = Rc::new(RefCell::new(None));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let dock = cx.new(|cx| {
            Dock::new(source, Registry::default().with_agents("chat-1"), Surface::Build, cx)
        });
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    let dock = made.borrow().clone().unwrap();
    // Asked while the panel is closed and nothing is read yet.
    cx.update(|window, cx| {
        assert!(dock.update(cx, |d, cx| d.review_file("D:\\work\\src\\4.rs", window, cx)))
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let listed = dock.read(cx).review().expect("mounted").read(cx).listed();
        assert!(listed[4].1, "the file is unfolded");
        assert!(listed.iter().enumerate().all(|(i, f)| f.1 == (i == 4)));
    });
}

/// "Show in Review" in a chat open beside the middle one turns Review to it,
/// and the tab says whose changes these are, until the middle chat changes.
#[gpui_kit::test]
fn a_side_chats_change_turns_review_to_that_chat(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer("thread_load", json!({"messages": [{"role": "assistant",
        "tool_calls": [edit("src/a.rs", "a\n", "b\n")]}]}));
    let made = Rc::new(RefCell::new(None));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let dock = cx.new(|cx| {
            Dock::new(source, Registry::default().with_agents("chat-1"), Surface::Build, cx)
        });
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    let dock = made.borrow().clone().unwrap();
    let asked = |host: &FakeHost| {
        host.calls()
            .iter()
            .rev()
            .find(|call| call.command == "thread_load")
            .map(|call| call.args["threadId"].clone())
    };
    let title = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|_, cx| {
            let dock = dock.read(cx);
            let tab = dock.tabs().find(|(_, tab)| tab.kind == Kind::Review);
            tab.map(|(_, tab)| tab.title.clone()).expect("the Review tab")
        })
    };
    cx.update(|window, cx| {
        dock.update(cx, |d, cx| d.review_file("src/a.rs", window, cx));
    });
    cx.run_until_parked();
    assert_eq!(asked(&host), Some(json!("chat-1")));

    cx.update(|window, cx| {
        dock.update(cx, |d, cx| {
            d.review_file_of("chat-2".into(), "D:\\other".into(), "Other", "src/a.rs", window, cx)
        });
    });
    cx.run_until_parked();
    assert_eq!(asked(&host), Some(json!("chat-2")));
    assert_eq!(title(cx), "Review \u{00b7} Other");
    // The window draws again with the same chat in the middle: it stays.
    cx.update(|window, cx| dock.update(cx, |d, cx| d.set_parent("chat-1".into(), window, cx)));
    cx.run_until_parked();
    assert_eq!(title(cx), "Review \u{00b7} Other");

    cx.update(|window, cx| dock.update(cx, |d, cx| d.set_parent("chat-3".into(), window, cx)));
    cx.run_until_parked();
    assert_eq!(asked(&host), Some(json!("chat-3")));
    assert_eq!(title(cx), Kind::Review.label());
}

/// Sixty files on deep paths: the name is whole, the folders are either whole
/// beside it or out of sight, and only the files drawn open are coloured.
#[gpui_kit::test]
fn deep_paths_keep_the_name_and_only_open_files_are_coloured(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    let folders = "level-01-folder/level-02-folder/level-03-a-very-long-folder-name-indeed";
    let calls: Vec<Value> = (0..60)
        .map(|i| {
            edit(
                &format!("{folders}/component-{i}.rs"),
                "let a = 1;\n",
                "let a = 2;\n",
            )
        })
        .collect();
    host.answer("thread_load", json!({"messages": [{"role": "assistant", "tool_calls": calls}]}));
    let made = Rc::new(RefCell::new(None));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let dock = cx.new(|cx| {
            Dock::new(source, Registry::default().with_agents("chat-1"), Surface::Build, cx)
        });
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    let dock = made.borrow().clone().unwrap();
    let wide = theme::WINDOW_WIDTH;
    let narrow = theme::RAIL_MIN_WIDTH * 1.4;
    cx.simulate_resize(size(narrow, theme::WINDOW_HEIGHT));
    cx.update(|window, cx| {
        dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Review), window, cx));
    });
    cx.run_until_parked();
    let name = cx.debug_bounds("review-name-0").expect("the name");
    let folder = cx.debug_bounds("review-folder-0").expect("the folders");
    assert!(name.right() <= narrow && name.size.width > gpui_kit::px(0.), "{name:?}");
    assert!(
        folder.top() >= name.bottom(),
        "no room for the folders: they are on the hidden line, not squeezed: {folder:?} {name:?}"
    );
    cx.simulate_resize(size(wide, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let name = cx.debug_bounds("review-name-0").unwrap();
    let folder = cx.debug_bounds("review-folder-0").unwrap();
    assert!(folder.right() <= name.left() + gpui_kit::px(0.5) && folder.top() == name.top());
    // Beside its icon, not at the far end of the row.
    let row = cx.debug_bounds("review-file-0").unwrap();
    assert!(folder.left() - row.left() < theme::RAIL_MIN_WIDTH * 0.5, "{folder:?} in {row:?}");

    let review = cx.update(|_, cx| dock.read(cx).review().expect("mounted"));
    assert!(cx.update(|_, cx| review.read(cx).coloured().is_empty()));
    let path = format!("{folders}/component-1.rs");
    cx.update(|_, cx| review.update(cx, |r, cx| r.toggle(&path, cx)));
    cx.run_until_parked();
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| review.read(cx).coloured()), [path]);
}

/// Two columns in a wide panel, one in a narrow one, and the choice is kept.
#[gpui_kit::test]
fn the_diff_is_side_by_side_when_there_is_room_and_the_choice_is_kept(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer(
        "thread_load",
        json!({"messages": [
            {"role": "user", "content": "go"},
            {"role": "assistant", "tool_calls": [edit("src/a.rs", "a\nb\n", "a\nc\n")]},
        ]}),
    )
    .answer("client_prefs_get", json!({"values": {}}))
    .answer("client_prefs_save", Value::Null);
    let made = Rc::new(RefCell::new(None));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let dock = cx.new(|cx| {
            Dock::new(source, Registry::default().with_agents("chat-1"), Surface::Build, cx)
        });
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    let dock = made.borrow().clone().unwrap();
    cx.update(|window, cx| {
        dock.update(cx, |d, cx| d.open(Tab::panel(Kind::Review), window, cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("diff-split").is_some(), "side by side by default");
    cx.simulate_resize(size(theme::RAIL_MAX_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    assert!(cx.debug_bounds("diff-split").is_none(), "one column when narrow");
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let review = cx.update(|_, cx| dock.read(cx).review().expect("mounted"));
    cx.update(|_, cx| review.update(cx, |r, cx| r.set_split(false, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("diff-split").is_none());
    let saved: Vec<Value> = host
        .calls()
        .into_iter()
        .filter(|c| c.command == "client_prefs_save")
        .map(|c| c.args)
        .collect();
    assert_eq!(saved, [json!({"entries": [["aurora.review.diffMode", "unified"]]})]);
}

//! Behaviour behind FEATURES.md points that no other test reaches.
#[path = "../examples/support/agents.rs"]
mod data;

use aurora_host::FakeHost;
use aurora_panels::memory::Memory;
use aurora_panels::terminal::Terminal;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{size, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{json, Value};
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn init(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn facts() -> Value {
    Value::Array((0..8).map(|i| json!({"id": format!("f{i}"), "text": format!("Fact number {i}"), "pinned": i == 0,
        "sourceChatId": null, "createdAt": "2026-09-20 10:00:00", "updatedAt": "2026-09-20 10:00:00"})).collect())
}

#[gpui_kit::test]
fn memory_adds_searches_edits_and_rebuilds(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    host.answer("chat_memory_list_facts", facts())
        .answer("chat_memory_stats", json!({"indexedChats": 12, "facts": 8}))
        .answer("chat_memory_add_fact", Value::Null)
        .answer("chat_memory_update_fact", Value::Null)
        .answer("chat_memory_rebuild_index", json!(12));
    let made = Rc::new(RefCell::new(None::<Entity<Memory>>));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Memory::new(source, window, cx));
        *slot.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT * 2.));
    cx.run_until_parked();
    let memory = made.borrow().clone().unwrap();
    let sent = |command: &str| {
        host.calls()
            .into_iter()
            .filter(|c| c.command == command)
            .map(|c| c.args)
            .collect::<Vec<_>>()
    };
    // Blank is not remembered; words are trimmed and the field is cleared.
    click(cx, "memory-draft");
    cx.simulate_input("   ");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(sent("chat_memory_add_fact").is_empty());
    cx.simulate_input("Likes tea  ");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(sent("chat_memory_add_fact")[0]["text"], "Likes tea");
    // Search ignores case and leaves what matches.
    click(cx, "memory-search");
    cx.simulate_input("NUMBER 7");
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| memory.read(cx).shown_count(cx)), 1);
    click(cx, "memory-reset");
    assert_eq!(cx.update(|_, cx| memory.read(cx).shown_count(cx)), 8);
    // Editing: unchanged ends without a write; Escape too; a change is saved.
    click(cx, "fact-1");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    click(cx, "fact-1");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(sent("chat_memory_update_fact").is_empty());
    click(cx, "fact-1");
    cx.simulate_input(" changed");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(sent("chat_memory_update_fact")[0]["id"], "f1");
    click(cx, "memory-rebuild");
    assert_eq!(sent("chat_memory_rebuild_index").len(), 1);
    assert!(!cx.update(|w, cx| w.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn panel_width_keys_between_views_and_message_filters(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    data::register(&host, 3);
    let source = host.clone();
    let (dock, cx) = cx.add_window_view(move |window, cx| {
        let mut dock = Dock::new(
            source,
            Registry::default().with_agents("release"),
            Surface::Build,
            cx,
        );
        dock.open(Tab::panel(Kind::Agents), window, cx);
        dock
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT * 2.));
    cx.run_until_parked();
    // 36% at rest, 72% expanded, and closing forgets the expansion.
    cx.update(|_, cx| {
        dock.update(cx, |d, cx| {
            assert_eq!(d.shown_share(), theme::DOCK_SHARE);
            d.set_expanded(true, cx);
            assert_eq!(d.shown_share(), theme::DOCK_EXPANDED_SHARE);
            d.hide(cx);
            assert!(!d.expanded() && d.shown_share() == theme::DOCK_SHARE);
        })
    });
    cx.update(|w, cx| dock.update(cx, |d, cx| d.toggle(w, cx)));
    cx.run_until_parked();
    let view = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| dock.read(cx).agents().unwrap().read(cx).current_view())
    };
    // Left and Right cycle the four views.
    click(cx, "views");
    let at = view(cx);
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert_eq!(view(cx), (at + 1) % 4);
    cx.simulate_keystrokes("left left");
    cx.run_until_parked();
    assert_eq!(view(cx), (at + 3) % 4);
    let agents = cx.update(|_, cx| dock.read(cx).agents().unwrap());
    cx.update(|w, cx| agents.update(cx, |v, cx| v.change_view(3, w, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("card-1").is_some(), "the first brief");
    click(cx, "filter-1");
    assert!(
        cx.debug_bounds("card-1").is_none(),
        "Reports leaves briefs out"
    );
}

#[gpui_kit::test]
fn shells_are_read_again_and_a_dead_start_says_where_to_look(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    host.answer("shell_profiles_get", json!({"profiles": []}))
        .answer(
            "terminal_pty_open_events",
            json!({"id": 1, "exe": "C:\\pwsh.exe"}),
        )
        .answer("terminal_pty_attach_events", Value::Null)
        .answer("terminal_pty_resize", Value::Null);
    let source = host.clone();
    let (term, cx) = cx.add_window_view(move |_, cx| Terminal::new(source, None, cx));
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let reads = || {
        host.calls()
            .iter()
            .filter(|c| c.command == "shell_profiles_get")
            .count()
    };
    let before = reads();
    let at = cx.debug_bounds("new-shell-area").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(reads(), before + 1);
    host.emit("terminal-pty-1", json!({"kind": "exit", "code": 1}));
    cx.run_until_parked();
    let note = cx.update(|_, cx| term.read(cx).exit_note()).unwrap();
    assert!(
        note.starts_with("PowerShell exited immediately (code 1). C:\\pwsh.exe"),
        "{note}"
    );
    assert!(note.ends_with("Check Settings → Tools → Shells."));
}

#[gpui_kit::test]
fn a_message_since_the_last_look_is_marked(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    data::register(&host, 2);
    let source = host.clone();
    let (dock, cx) = cx.add_window_view(move |window, cx| {
        let mut dock = Dock::new(
            source,
            Registry::default().with_agents("release"),
            Surface::Build,
            cx,
        );
        dock.open(Tab::panel(Kind::Agents), window, cx);
        dock
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT * 2.));
    cx.run_until_parked();
    let show = |cx: &mut VisualTestContext, view: usize| {
        let agents = cx.update(|_, cx| dock.read(cx).agents().unwrap());
        cx.update(|w, cx| agents.update(cx, |v, cx| v.change_view(view, w, cx)));
        cx.run_until_parked();
    };
    show(cx, 3);
    assert!(
        cx.debug_bounds("new-since").is_none(),
        "the first look marks nothing"
    );
    show(cx, 0);
    // The clock moves past the newest message before another arrives.
    std::thread::sleep(std::time::Duration::from_millis(20)); // theme-exempt: a test's clock, not motion
    host.emit(
        "agent_event",
        json!({"turnId": "turn-0", "event": {"type": "tool_execution_start", "id": "late",
        "name": "message_parent", "input": {"kind": "question", "message": "One more?"}}}),
    );
    cx.run_until_parked();
    show(cx, 3);
    assert!(cx.debug_bounds("new-since").is_some());
}

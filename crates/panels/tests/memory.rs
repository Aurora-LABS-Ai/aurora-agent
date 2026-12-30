//! Memory against the engine's shapes: the list, pinning, forgetting and errors.
use aurora_host::FakeHost;
use aurora_panels::memory::Memory;
use aurora_theme as theme;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{json, Value};
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn facts() -> Value {
    Value::Array((0..8).map(|i| json!({"id": format!("f{i}"), "text": format!("Fact number {i}"), "pinned": i == 0,
        "sourceChatId": null, "createdAt": format!("2026-09-{:02} 10:00:00", 20 - i), "updatedAt": format!("2026-09-{:02} 10:00:00", 20 - i)})).collect())
}

#[gpui_kit::test]
fn lists_pins_and_asks_before_forgetting(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer("chat_memory_list_facts", facts())
        .answer("chat_memory_stats", json!({"indexedChats": 12, "facts": 8}))
        .answer("chat_memory_forget_fact", Value::Null)
        .fail("chat_memory_set_fact_pinned", "database is locked");
    let made = Rc::new(RefCell::new(None));
    let (slot, source) = (made.clone(), host.clone());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Memory::new(source, window, cx));
        *slot.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT * 2.));
    cx.run_until_parked();
    let memory = made.borrow().clone().unwrap();
    let count = |cx: &mut VisualTestContext| cx.update(|_, cx| memory.read(cx).count());
    assert_eq!(count(cx), 8);
    let click = |cx: &mut VisualTestContext, name: &'static str| {
        let at = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name}"))
            .center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    };
    // A pin the engine refuses is undone and says why.
    click(cx, "fact-pin-1");
    assert!(host
        .calls()
        .iter()
        .any(|c| c.command == "chat_memory_set_fact_pinned" && c.args["id"] == "f1"));
    assert_eq!(
        cx.update(|_, cx| memory.read(cx).pinned_count()),
        1,
        "the refused pin is undone"
    );
    // Forget asks first; Enter presses Cancel.
    click(cx, "fact-forget-2");
    assert!(cx.update(|w, cx| w.has_active_dialog(cx)));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!host
        .calls()
        .iter()
        .any(|c| c.command == "chat_memory_forget_fact"));
    assert_eq!(count(cx), 8);
}

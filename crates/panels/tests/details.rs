//! Conversation and project details against the engine's shapes.
use aurora_host::FakeHost;
use aurora_panels::details::Session;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::{size, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{json, Value};
use std::{cell::RefCell, rc::Rc, sync::Arc};

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
        .center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn session() -> Value {
    json!({"threadId": "t", "title": "Release notes", "workspaceRoot": "D:\\demo\\orbit", "createdAt": 0, "updatedAt": 0,
        "messages": 12, "turns": 2, "activeMs": 65000, "spanMs": 900000, "longestTurnMs": 60000, "thinkingMs": 0, "compactions": 0,
        "toolCalls": 4, "toolSucceeded": 3, "toolFailed": 1, "toolUnresolved": 0,
        "tools": [{"name": "file_read", "calls": 4, "succeeded": 3, "failed": 1, "unresolved": 0}],
        "inputTokens": 1200, "outputTokens": 300, "cacheReadTokens": 0, "cacheWriteTokens": 0, "totalTokens": 1500,
        "requests": 3, "estimatedRequests": 0, "costUsd": null, "costReportedRequests": 0, "models": [], "peakContextTokens": 900,
        "contextWindow": 200000, "turnStats": [
            {"index": 1, "durationMs": 5000, "prompt": "Read it", "toolCalls": 1, "failedCalls": 0, "contextTokens": 500},
            {"index": 2, "durationMs": 60000, "prompt": "Fix it", "toolCalls": 3, "failedCalls": 1, "contextTokens": 900}]})
}

fn project() -> Value {
    json!({"totalConversations": 1, "archivedConversations": 0, "totalTurns": 2, "totalActiveMs": 65000, "inputTokens": 1,
        "outputTokens": 1, "cacheReadTokens": 0, "totalRequests": 3, "topModels": [], "topTools": [], "longestTurns": [],
        "requestsByProvider": [{"providerId": "abc", "requests": 3, "threads": 1, "models": [{"model": "m", "requests": 3}]}],
        "conversations": [{"threadId": "t", "title": "Release notes", "updatedAt": "2026-09-20T10:00:00Z", "turns": 2, "activeMs": 65000, "archived": false}]})
}

#[gpui_kit::test]
fn the_two_detail_tabs_read_retry_and_open(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.fail("conversation_stats_get", "No such conversation.")
        .answer("project_stats_get", project())
        .answer("get_all_providers", json!([{"id": "abc", "name": "Demo"}]));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let (seen, source) = (opened.clone(), host.clone());
    let (dock, cx) = cx.add_window_view(move |window, cx| {
        let registry = Registry::default().with_open_chat(move |chat, root, _, _| {
            seen.borrow_mut().push(format!("{chat} {root}"))
        });
        let mut dock = Dock::new(source, registry, Surface::Build, cx);
        let mut tab = Tab::panel(Kind::Session);
        tab.key = "t".into();
        dock.open(tab, window, cx);
        dock
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT * 2.));
    cx.run_until_parked();
    host.answer("conversation_stats_get", session());
    click(cx, "try-again");
    assert!(cx.debug_bounds("turn-1").is_some(), "a bar per turn");
    click(cx, "tools-toggle");
    click(cx, "refresh");
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| c.command == "conversation_stats_get")
            .count(),
        3
    );
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            let mut tab = Tab::panel(Kind::Project);
            tab.key = "D:\\demo\\orbit".into();
            assert!(d.open(tab, w, cx));
        })
    });
    cx.run_until_parked();
    click(cx, "provider-0");
    click(cx, "chat-0");
    assert_eq!(*opened.borrow(), ["t D:\\demo\\orbit"]);
}

#[gpui_kit::test]
fn the_readout_follows_the_pointer_and_rests_on_the_longest(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Light));
    let host = Arc::new(FakeHost::new());
    host.answer("conversation_stats_get", session());
    let source = host.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| Session::new(source, "t".into(), cx));
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let turn = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).readout_turn());
    assert_eq!(turn(cx), Some(2));
    let first = cx.debug_bounds("turn-0").unwrap().center();
    cx.simulate_mouse_move(first, None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(turn(cx), Some(1));
    cx.simulate_mouse_move(
        gpui_kit::point(first.x, theme::WINDOW_HEIGHT - theme::SCROLLBAR_WIDTH),
        None,
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert_eq!(turn(cx), Some(2));
}

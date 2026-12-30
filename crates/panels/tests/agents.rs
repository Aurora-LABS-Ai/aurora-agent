#[path = "../examples/support/agents.rs"]
mod data;
use aurora_host::FakeHost;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::{point, px, size, Modifiers, ScrollDelta, ScrollEvent, TestAppContext};
use serde_json::json;
use std::sync::Arc;

#[gpui_kit::test]
fn live_row_and_shared_preview_stay_under_pointer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    data::register(&host, 20);
    let (dock, cx) = cx.add_window_view(|w, cx| {
        let mut d = Dock::new(
            host.clone(),
            Registry::default().with_agents("release"),
            Surface::Build,
            cx,
        );
        d.open(Tab::panel(Kind::Agents), w, cx);
        d
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_MIN_HEIGHT));
    cx.run_until_parked();
    let agents = cx.update(|_, cx| dock.read(cx).agents().unwrap());
    assert_eq!(cx.update(|_, cx| agents.read(cx).count()), 20);
    host.emit(
        "agent_event",
        json!({"turnId":"turn-0","event":{"type":"thinking","text":"not visible"}}),
    );
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| agents.read(cx).live_line("child-0").unwrap().to_owned()),
        "Thinking…"
    );
    let at = cx.debug_bounds("agent-row-0").unwrap().center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| agents.read(cx).previews()), 1);
    assert_eq!(at, cx.debug_bounds("agent-row-0").unwrap().center());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| agents.read(cx).previews()), 0);
    let pos = cx.debug_bounds("agent-list").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position: pos,
        delta: ScrollDelta::Lines(point(0., -4.)),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(cx.update(|_, cx| agents.read(cx).offset()) < px(0.));
    for index in [1, 2, 3] {
        cx.update(|w, cx| agents.update(cx, |v, cx| v.change_view(index, w, cx)));
        cx.run_until_parked();
        let pos = cx.debug_bounds("replay-body").unwrap().center();
        cx.simulate_click(pos, Modifiers::default());
        cx.simulate_event(ScrollEvent {
            position: pos,
            delta: ScrollDelta::Lines(point(0., -5.)),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(cx.update(|_, cx| agents.read(cx).offset()) < px(0.));
    }
    cx.update(|w, cx| agents.update(cx, |v, cx| v.change_view(0, w, cx)));
    cx.run_until_parked();
    // The row's buttons show under the pointer.
    let row = cx.debug_bounds("agent-row-0").unwrap().center();
    cx.simulate_mouse_move(row, None, Modifiers::default());
    cx.run_until_parked();
    let pos = cx.debug_bounds("agent-tab-0").unwrap().center();
    cx.simulate_mouse_move(pos, None, Modifiers::default());
    cx.simulate_click(pos, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| dock.read(cx).tabs().last().unwrap().1.kind),
        Kind::Agent
    );
}

#[gpui_kit::test]
fn repeated_mount_releases_children(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Light));
    let host = Arc::new(FakeHost::new());
    data::register(&host, 40);
    let (dock, cx) = cx.add_window_view(|_, cx| {
        Dock::new(
            host.clone(),
            Registry::default().with_agents("release"),
            Surface::Build,
            cx,
        )
    });
    for i in 0..32 {
        let weak = cx.update(|w, cx| {
            dock.update(cx, |d, cx| {
                d.open(Tab::panel(Kind::Agents), w, cx);
                d.agents().unwrap().downgrade()
            })
        });
        cx.run_until_parked();
        cx.update(|w, cx| {
            weak.upgrade()
                .unwrap()
                .update(cx, |s, cx| s.change_view(i % 4, w, cx))
        });
        cx.run_until_parked();
        host.emit(
            "agent_event",
            json!({"turnId":"turn-0","event":{"type":"text_delta","delta":"a".repeat(1024*1024)}}),
        );
        cx.run_until_parked();
        cx.update(|w, cx| dock.update(cx, |d, cx| d.close(d.active().unwrap(), w, cx)));
        cx.run_until_parked();
        assert!(weak.upgrade().is_none());
    }
}

use aurora_host::FakeHost;
use aurora_panels::chips::SubagentRail;
use aurora_theme as theme;
use gpui_kit::{size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{json, Value};
use std::sync::Arc;

fn agent(n: i64) -> Value {
    json!({"agentId": format!("a{n}"), "name": format!("agent {n}"), "description": "look",
        "status": "completed", "agentType": "general", "startedAtMs": n, "endedAtMs": n + 1,
        "usage": {"inputTokens": 0, "outputTokens": 0, "toolCalls": 0}})
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}")).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// The rail at the foot of the window, where the icon strip holds it.
struct Low(gpui_kit::Entity<SubagentRail>);
impl gpui_kit::Render for Low {
    fn render(&mut self, _: &mut gpui_kit::Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
        use gpui_kit::{div, ParentElement as _, Styled as _};
        div().size_full().flex().flex_col().justify_end().items_start().child(self.0.clone())
    }
}

/// "Show more" makes the card taller. It grows upwards in the very frame it
/// grows in: for two frames it hung down over the message box, and its button
/// left the pointer and came back (his recording of 2026-12-28, 21:28).
#[gpui_kit::test]
fn a_card_that_grows_keeps_its_foot_in_the_same_frame(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    let said: Vec<Value> = (0..90)
        .map(|n| json!({"id": format!("m{n}"), "role": "assistant", "content": format!("step {n}")}))
        .collect();
    host.answer("agent_subagent_list", json!([agent(1), agent(2)]))
        .answer("subagent_thread_load", json!({ "messages": said }))
        .answer("agent_subagent_rail_get", json!({"pinned": [], "expanded": []}))
        .answer("agent_subagent_rail_set", Value::Null);
    let source = host.clone();
    let (low, cx) = cx.add_window_view(move |window, cx| {
        Low(cx.new(|cx| SubagentRail::new(source, window, cx)))
    });
    let rail = cx.update(|_, cx| low.read(cx).0.clone());
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    cx.update(|w, cx| rail.update(cx, |r, cx| r.set_chat(Some("one".into()), w, cx)));
    cx.run_until_parked();
    // Right where it belongs the first time it is drawn, too.
    click(cx, "rail-agent-0");
    let cell = cx.debug_bounds("rail-agent-0").unwrap();
    let opened = cx.debug_bounds("rail-card-a1").unwrap();
    assert!((opened.bottom() - cell.bottom()).abs() <= gpui_kit::px(7.), "{opened:?} {cell:?}");
    for _ in 0..3 {
        cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
        cx.run_until_parked();
    }
    let (before, tail) = (cx.debug_bounds("rail-card-a1").unwrap(), cx.debug_bounds("tail-0").unwrap());
    let button = gpui_kit::point(tail.center().x, tail.bottom() + gpui_kit::px(18.));
    cx.simulate_click(button, Modifiers::default());
    let after = cx.debug_bounds("rail-card-a1").unwrap();
    assert!(after.size.height > before.size.height + gpui_kit::px(100.), "it did not grow: {before:?} {after:?}");
    assert!((after.bottom() - before.bottom()).abs() <= gpui_kit::px(1.), "{before:?} {after:?}");
    // And back, with the same click in the same place.
    cx.simulate_click(button, Modifiers::default());
    let back = cx.debug_bounds("rail-card-a1").unwrap();
    assert!((back.size.height - before.size.height).abs() <= gpui_kit::px(1.), "{before:?} {back:?}");
    assert!((back.bottom() - before.bottom()).abs() <= gpui_kit::px(1.), "{before:?} {back:?}");
}

#[gpui_kit::test]
fn cells_open_cards_pins_stop_at_three_and_come_back_with_the_chat(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer("agent_subagent_list", json!([agent(1), agent(2), agent(3), agent(4)]))
        .answer("subagent_thread_load", json!({"messages": []}))
        .answer("agent_subagent_rail_get", json!({"pinned": [], "expanded": []}))
        .answer("agent_subagent_rail_set", Value::Null);
    let source = host.clone();
    let (low, cx) = cx.add_window_view(move |window, cx| {
        Low(cx.new(|cx| SubagentRail::new(source, window, cx)))
    });
    let rail = cx.update(|_, cx| low.read(cx).0.clone());
    cx.simulate_resize(size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT));
    let follow = |cx: &mut VisualTestContext, chat: &str| {
        let chat = Some(chat.to_owned());
        cx.update(|w, cx| rail.update(cx, |r, cx| r.set_chat(chat, w, cx)));
        cx.run_until_parked();
    };
    follow(cx, "one");
    let cards = |cx: &mut VisualTestContext| cx.update(|_, cx| rail.read(cx).cards_open());
    let pinned = |cx: &mut VisualTestContext| cx.update(|_, cx| rail.read(cx).pinned().to_vec());
    // A click opens one card, the next cell moves it, the same cell closes it.
    click(cx, "rail-agent-0");
    assert_eq!(cards(cx), 1);
    click(cx, "rail-agent-1");
    assert_eq!(cards(cx), 1);
    click(cx, "rail-agent-1");
    assert_eq!(cards(cx), 0);
    // Pins: three, and a fourth is refused.
    for name in ["rail-agent-0", "rail-agent-1", "rail-agent-2", "rail-agent-3"] {
        let at = cx.debug_bounds(name).unwrap().center();
        cx.simulate_event(gpui_kit::MouseDownEvent {
            position: at,
            button: gpui_kit::MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        cx.simulate_event(gpui_kit::MouseUpEvent {
            position: at,
            button: gpui_kit::MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        cx.run_until_parked();
    }
    assert_eq!(pinned(cx), ["a1", "a2", "a3"]);
    assert_eq!(cards(cx), 3);
    // Each card stands beside its own cell: ending a little below its centre
    // unless the card under it pushes it up, and never covering another.
    for _ in 0..3 {
        cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
        cx.run_until_parked();
    }
    let height = theme::WINDOW_HEIGHT;
    let placed: Vec<_> = ["a1", "a2", "a3"]
        .iter()
        .map(|id| {
            let (top, foot) = cx.update(|_, cx| rail.read(cx).placement(id, height)).unwrap();
            let name: &'static str = Box::leak(format!("rail-card-{id}").into_boxed_str());
            let card = cx.debug_bounds(name).unwrap();
            assert!((card.top() - top).abs() <= gpui_kit::px(1.), "{id}: {:?} {top:?}", card.top());
            (card, foot)
        })
        .collect();
    let (lowest, foot) = placed[2];
    assert!(lowest.bottom() <= foot + gpui_kit::px(7.), "{lowest:?} {foot:?}");
    assert!(placed[0].0.bottom() <= placed[1].0.top());
    assert!(placed[1].0.bottom() <= placed[2].0.top());
    let written = host
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.command == "agent_subagent_rail_set")
        .unwrap();
    assert_eq!(written.args["pinned"], json!(["a1", "a2", "a3"]));
    assert_eq!(written.args["parentThreadId"], "one");
    // Another chat has its own; coming back reads this one's again.
    host.answer("agent_subagent_rail_get", json!({"pinned": [], "expanded": []}));
    follow(cx, "two");
    assert_eq!(cards(cx), 0);
    host.answer("agent_subagent_rail_get", json!({"pinned": ["a2"], "expanded": []}));
    follow(cx, "one");
    assert_eq!(pinned(cx), ["a2"]);
    assert_eq!(cards(cx), 1);
}

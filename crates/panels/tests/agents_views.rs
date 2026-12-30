//! The Agents tab point by point: preview, thoughts, messages, the three run
//! views, an agent's own tab, Stop, and the header indicator.
#[path = "../examples/support/agents.rs"]
mod data;

use aurora_host::FakeHost;
use aurora_panels::chips::{AgentsEvent, SubAgents};
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;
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

#[gpui_kit::test]
fn rows_open_onto_steps_and_the_run_views_share_the_messages(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    data::register(&host, 3);
    let source = host.clone();
    let made = Rc::new(RefCell::new(None));
    let slot = made.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let dock = cx.new(|cx| {
            let mut dock = Dock::new(
                source,
                Registry::default().with_agents("release"),
                Surface::Build,
                cx,
            );
            dock.open(Tab::panel(Kind::Agents), window, cx);
            dock
        });
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT * 2.));
    cx.run_until_parked();
    let dock = made.borrow().clone().unwrap();
    let agents = cx.update(|_, cx| dock.read(cx).agents().unwrap());
    // The two running agents come first.
    click(cx, "agent-row-0");
    assert!(cx.debug_bounds("tail-1").is_some() || cx.debug_bounds("tail-0").is_some());
    // A thought is folded until asked for.
    click(cx, "thought-0");
    // Open rows are remembered across another tab and back.
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            let here = d.active().unwrap();
            d.open(Tab::panel(Kind::New), w, cx);
            d.select(here, w, cx);
        })
    });
    cx.run_until_parked();
    let agents_again = cx.update(|_, cx| dock.read(cx).agents().unwrap());
    assert_ne!(agents.entity_id(), agents_again.entity_id());
    assert_eq!(cx.update(|_, cx| agents_again.read(cx).previews()), 1);

    // Stop asks first; Enter presses Cancel.
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.open_agent("release".into(), "child-0".into(), "Check".into(), w, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| dock.read(cx).tabs().count()), 3);

    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.open(Tab::panel(Kind::Agents), w, cx);
        })
    });
    cx.run_until_parked();
    let agents = cx.update(|_, cx| dock.read(cx).agents().unwrap());
    cx.update(|w, cx| agents.update(cx, |v, cx| v.change_view(3, w, cx)));
    cx.run_until_parked();
    // Every agent has a brief and a question; the third also ended.
    assert!(cx.update(|_, cx| agents.read(cx).message_count()) >= 7);
    cx.update(|w, cx| agents.update(cx, |v, cx| v.change_view(2, w, cx)));
    cx.run_until_parked();
    click(cx, "dot-0");
    click(cx, "replay-track");
    cx.update(|w, cx| agents.update(cx, |v, cx| v.change_view(1, w, cx)));
    cx.run_until_parked();
    cx.run_until_parked();
    click(cx, "node-1");
    // The sub-view is remembered too.
    cx.update(|w, cx| {
        dock.update(cx, |d, cx| {
            d.toggle(w, cx);
            d.toggle(w, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| dock.read(cx).agents().unwrap().read(cx).current_view()),
        1
    );
}

#[gpui_kit::test]
fn an_agents_own_tab_stops_only_after_the_question(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    data::register(&host, 1);
    let source = host.clone();
    let made = Rc::new(RefCell::new(None));
    let slot = made.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let dock = cx.new(|cx| {
            let mut dock = Dock::new(
                source,
                Registry::default().with_agents("release"),
                Surface::Build,
                cx,
            );
            dock.open(Tab::panel(Kind::Agents), window, cx);
            dock
        });
        *slot.borrow_mut() = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    click(cx, "agent-row-0");
    click(cx, "agent-tab-0");
    let dock = made.borrow().clone().unwrap();
    assert_eq!(
        cx.update(|_, cx| dock.read(cx).tabs().last().unwrap().1.kind),
        Kind::Agent
    );
    click(cx, "own-stop");
    assert!(cx.update(|w, cx| w.has_active_dialog(cx)));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!host
        .calls()
        .iter()
        .any(|c| c.command == "agent_subagent_kill"));
}

#[gpui_kit::test]
fn the_indicator_counts_and_asks_the_window_to_open(cx: &mut TestAppContext) {
    init(cx);
    let host = Arc::new(FakeHost::new());
    data::register(&host, 3);
    let source = host.clone();
    let opened = Rc::new(RefCell::new(Vec::new()));
    let seen = opened.clone();
    let (chip, cx) = cx.add_window_view(move |_, cx| {
        let this = cx.entity();
        cx.subscribe(&this, move |_, _, event: &AgentsEvent, _| {
            let AgentsEvent::Open { agent, .. } = event;
            seen.borrow_mut().push(agent.clone());
        })
        .detach();
        SubAgents::new(source, cx)
    });
    cx.simulate_resize(size(theme::COLUMN_WIDTH, theme::WINDOW_HEIGHT));
    cx.update(|_, cx| chip.update(cx, |c, cx| c.set_chat(Some("release".into()), cx)));
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| chip.read(cx).counts()), Some((2, 3)));
    click(cx, "agents-popup");
    click(cx, "agent-pop-0");
    assert_eq!(opened.borrow().len(), 1);
    // Another chat's start changes nothing; this chat's reloads.
    let lists = || {
        host.calls()
            .iter()
            .filter(|c| c.command == "agent_subagent_list")
            .count()
    };
    let before = lists();
    host.emit(
        "agent_subagent",
        json!({"type": "started", "parentThreadId": "other"}),
    );
    cx.run_until_parked();
    assert_eq!(lists(), before);
    host.emit(
        "agent_subagent",
        json!({"type": "started", "parentThreadId": "release"}),
    );
    cx.run_until_parked();
    assert_eq!(lists(), before + 1);
}

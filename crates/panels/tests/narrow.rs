//! The narrowest side panel the window gives: the current tab is in view and
//! an agent's name gets the room beside its time, at both spacings.

#[path = "../examples/support/agents.rs"]
mod data;

use aurora_host::FakeHost;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme::{self as theme, Density};
use aurora_ui as ui;
use gpui_kit::component::Root;
use gpui_kit::{
    px, size, AppContext as _, Bounds, Entity, Pixels, TestAppContext, VisualTestContext,
};
use std::sync::Arc;

/// 22% of the narrowest window.
const NARROWEST: f32 = 167.;

fn open(
    cx: &mut TestAppContext,
    spacing: Density,
    width: f32,
) -> (Entity<Dock>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(cx, theme::Appearance::Dark);
        let mut settings = theme::get(cx).settings.clone();
        settings.spacing = spacing;
        theme::apply(cx, &settings);
    });
    let host = Arc::new(FakeHost::new());
    data::register(&host, 6);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let registry = Registry::default()
            .with_files("D:\\demo\\orbit")
            .with_terminal(Some("D:\\demo\\orbit".into()))
            .with_agents("release");
        let dock = cx.new(|cx| Dock::new(host, registry, Surface::Build, cx));
        dock.update(cx, |dock, cx| {
            for kind in [Kind::Files, Kind::Review, Kind::Agents] {
                dock.open(Tab::panel(kind), window, cx);
            }
        });
        made = Some(dock.clone());
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(px(width), px(700.)));
    frames(cx);
    (made.expect("made"), cx)
}

fn frames(cx: &mut VisualTestContext) {
    use gpui_kit::test::TestWindowExt as _;
    for _ in 0..6 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

/// The chosen tab is wholly inside the row and under neither arrow.
fn the_current_tab_is_seen(cx: &mut VisualTestContext, spacing: Density, width: f32) {
    // "row-view" names every such row; the dock's own is the box "strip".
    let row = at(cx, "strip");
    let tab = at(cx, "Review");
    let what = format!("{spacing:?} {width}: tab {tab:?} strip {row:?}");
    assert!(row.right() <= px(width) + px(0.5), "the strip leaves the panel, {what}");
    assert!(tab.size.width >= px(60.), "too little of it, {what}");
    assert!(tab.left() >= row.left() - px(0.5) && tab.right() <= row.right() + px(0.5), "{what}");
    // The arrows of this row only: others are lower down.
    let beside = |a: Bounds<Pixels>| a.top() < tab.bottom() && a.bottom() > tab.top();
    if let Some(back) = cx.debug_bounds("row-back").filter(|a| beside(*a)) {
        assert!(back.right() <= tab.left() + px(0.5), "under an arrow {back:?}, {what}");
    }
    if let Some(more) = cx.debug_bounds("row-more").filter(|a| beside(*a)) {
        assert!(more.left() >= tab.right() - px(0.5), "under an arrow {more:?}, {what}");
    }
}

fn a_narrow_panel(cx: &mut TestAppContext, spacing: Density) {
    let (dock, cx) = open(cx, spacing, NARROWEST);
    // The middle tab, so there is an arrow at both sides: the worst case. Its
    // page has no row of its own to be taken for the dock's.
    cx.update(|window, cx| {
        dock.update(cx, |dock, cx| {
            let id = dock
                .tabs()
                .find(|(_, tab)| tab.kind == Kind::Review)
                .map(|(id, _)| *id)
                .expect("the Review tab");
            dock.select(id, window, cx);
        })
    });
    frames(cx);
    the_current_tab_is_seen(cx, spacing, NARROWEST);
    // Wider and narrower again, as a drag of the edge does.
    cx.simulate_resize(size(px(900.), px(700.)));
    frames(cx);
    the_current_tab_is_seen(cx, spacing, 900.);
    cx.simulate_resize(size(px(200.), px(700.)));
    frames(cx);
    the_current_tab_is_seen(cx, spacing, 200.);
    drop(dock);
}

#[gpui_kit::test]
fn the_current_tab_at_normal_spacing(cx: &mut TestAppContext) {
    a_narrow_panel(cx, Density::Normal);
}

#[gpui_kit::test]
fn the_current_tab_at_compact_spacing(cx: &mut TestAppContext) {
    a_narrow_panel(cx, Density::Compact);
}

/// A button takes room only while it is there to be pressed, and the time
/// stays clear of the scrollbar.
fn an_agent_row(cx: &mut TestAppContext, spacing: Density) {
    let (_, cx) = open(cx, spacing, 260.);
    let (row, name, time) = (
        at(cx, "agent-row-0"),
        at(cx, "agent-name-0"),
        at(cx, "agent-time-0"),
    );
    let (air, gutter) = cx.update(|_, cx| (theme::get(cx).space.s1, ui::scroll_gutter(cx)));
    assert!(
        time.left() - name.right() <= air * 2. + px(1.),
        "room left unused at {spacing:?}: {name:?} {time:?}"
    );
    assert!(
        time.right() <= row.right() - gutter + px(0.5),
        "the time is under the bar at {spacing:?}: {time:?} {row:?}"
    );
}

/// The Files search takes all the room beside its buttons in a wide panel.
#[gpui_kit::test]
fn the_files_search_fills_a_wide_panel(cx: &mut TestAppContext) {
    let (dock, cx) = open(cx, Density::Normal, 1200.);
    cx.update(|window, cx| {
        dock.update(cx, |dock, cx| {
            dock.open(Tab::panel(Kind::Files), window, cx);
        })
    });
    frames(cx);
    let (field, room) = (at(cx, "ui-search"), at(cx, "files-search"));
    assert!(
        (field.size.width - room.size.width).abs() < px(1.),
        "{field:?} in {room:?}"
    );
}

#[gpui_kit::test]
fn an_agent_name_at_normal_spacing(cx: &mut TestAppContext) {
    an_agent_row(cx, Density::Normal);
}

#[gpui_kit::test]
fn an_agent_name_at_compact_spacing(cx: &mut TestAppContext) {
    an_agent_row(cx, Density::Compact);
}

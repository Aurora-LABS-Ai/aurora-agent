//! A row of tabs that does not fit: every tab can be reached by the wheel
//! alone, by clicks alone and by keys alone.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    div, point, px, size, AppContext as _, Context, InteractiveElement as _, IntoElement, Modifiers, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _,
    ScrollDelta, ScrollEvent, SharedString, Styled as _, TestAppContext, VisualTestContext, Window,
};

const NAMES: [&str; 8] = [
    "Default instructions for every project",
    "Careful review of security changes",
    "Writing release notes for customers",
    "Refactoring without changing behaviour",
    "Explaining the code to a new person",
    "Database migrations and their rollbacks",
    "Design work on the settings pages",
    "Less talk, more doing, short answers",
];

struct Page {
    chosen: SharedString,
    count: usize,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        div().size_full().child(
            ui::tabs("sets", NAMES[..self.count].iter().map(|n| (*n, *n)), self.chosen.clone())
                .on_change(move |next, _, cx| {
                    let _ = view.update(cx, |page, cx| {
                        page.chosen = next;
                        cx.notify();
                    });
                }),
        )
    }
}

fn open(cx: &mut TestAppContext, chosen: usize, count: usize) -> &mut VisualTestContext {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Page { chosen: NAMES[chosen].into(), count });
        Root::new(page, window, cx)
    });
    cx.simulate_resize(size(px(760.), px(300.)));
    frames(cx);
    cx
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn tab(at: usize) -> &'static str {
    Box::leak(format!("tab-{}", NAMES[at]).into_boxed_str())
}

/// The tab is wholly inside what the row shows.
fn seen(cx: &mut VisualTestContext, at: usize) -> bool {
    let row = cx.debug_bounds("row-view").expect("the row");
    let tab = cx.debug_bounds(tab(at)).expect("the tab");
    tab.left() >= row.left() && tab.right() <= row.right()
}

#[gpui_kit::test]
fn the_wheel_alone_reaches_both_ends(cx: &mut TestAppContext) {
    let cx = open(cx, 0, 8);
    assert!(seen(cx, 0) && !seen(cx, 7));
    for (dy, want) in [(-200., 7), (200., 0)] {
        for _ in 0..30 {
            let at = cx.debug_bounds("row-view").expect("the row").center();
            cx.simulate_event(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            });
            frames(cx);
        }
        assert!(seen(cx, want), "tab {want}");
    }
}

#[gpui_kit::test]
fn clicks_alone_reach_every_tab(cx: &mut TestAppContext) {
    let cx = open(cx, 0, 8);
    let mut met = [false; 8];
    for _ in 0..12 {
        for (at, met) in met.iter_mut().enumerate() {
            *met |= seen(cx, at);
        }
        let Some(more) = cx.debug_bounds("row-more") else { break };
        cx.simulate_click(more.center(), Modifiers::default());
        frames(cx);
    }
    assert_eq!(met, [true; 8]);
    assert!(cx.debug_bounds("row-more").is_none(), "nothing more to the right");
    assert!(cx.debug_bounds("row-back").is_some());
}

#[gpui_kit::test]
fn keys_alone_bring_each_tab_into_view(cx: &mut TestAppContext) {
    let cx = open(cx, 0, 8);
    // The first press of Tab goes to the chosen tab.
    cx.simulate_keystrokes("tab");
    frames(cx);
    for at in 1..8 {
        cx.simulate_keystrokes("right");
        frames(cx);
        assert!(seen(cx, at), "tab {at}");
    }
}

#[gpui_kit::test]
fn the_chosen_tab_is_in_view_at_first_drawing(cx: &mut TestAppContext) {
    let cx = open(cx, 7, 8);
    assert!(seen(cx, 7));
}

#[gpui_kit::test]
fn a_row_that_fits_has_no_arrows(cx: &mut TestAppContext) {
    let cx = open(cx, 0, 2);
    assert!(seen(cx, 0) && seen(cx, 1));
    assert!(cx.debug_bounds("row-more").is_none() && cx.debug_bounds("row-back").is_none());
}

#[gpui_kit::test]
fn a_chosen_tab_in_the_middle_is_in_view_at_first_drawing(cx: &mut TestAppContext) {
    for at in 1..7 {
        let mut app = cx.clone();
        let window = open(&mut app, at, 8);
        assert!(seen(window, at), "tab {at}");
    }
}

struct Pills {
    count: usize,
    held: bool,
    dropped: Option<(usize, usize)>,
}

#[derive(Clone)]
struct Pill(usize);

struct Ghost;
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Render for Pills {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = ui::scroll_row("pills").children((0..self.count).map(|at| {
            div()
                .id(("pill", at))
                .debug_selector(move || format!("pill-{at}"))
                .w(px(150.))
                .h(px(30.))
                .on_drag(Pill(at), |_, _, _, cx| cx.new(|_| Ghost))
                .on_drop(cx.listener(move |page, from: &Pill, _, _| page.dropped = Some((from.0, at))))
                .into_any_element()
        }));
        div().size_full().child(if self.held { row.children_drag() } else { row })
    }
}

fn pills(cx: &mut TestAppContext, count: usize, held: bool) -> (gpui_kit::Entity<Pills>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
    });
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Pills { count, held, dropped: None });
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.simulate_resize(size(px(760.), px(300.)));
    frames(cx);
    (made.expect("a page"), cx)
}

fn middle(cx: &mut VisualTestContext, at: usize) -> gpui_kit::Point<gpui_kit::Pixels> {
    let name = Box::leak(format!("pill-{at}").into_boxed_str());
    cx.debug_bounds(name).expect("a pill").center()
}

fn drag(cx: &mut VisualTestContext, from: gpui_kit::Point<gpui_kit::Pixels>, to: gpui_kit::Point<gpui_kit::Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(from + point(px(10.), px(0.)), MouseButton::Left, Modifiers::default());
    frames(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    frames(cx);
}

#[gpui_kit::test]
fn children_can_be_dragged_when_all_fits_or_the_row_is_theirs(cx: &mut TestAppContext) {
    for (count, held) in [(3, false), (10, true)] {
        let mut app = cx.clone();
        let (page, window) = pills(&mut app, count, held);
        let (from, to) = (middle(window, 0), middle(window, 2));
        drag(window, from, to);
        window.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        frames(window);
        window.update(|_, cx| assert_eq!(page.read(cx).dropped, Some((0, 2)), "{count} {held}"));
    }
}

#[gpui_kit::test]
fn a_child_held_at_the_end_scrolls_the_row(cx: &mut TestAppContext) {
    let (_, cx) = pills(cx, 10, true);
    let row = cx.debug_bounds("row-view").expect("the row");
    let before = middle(cx, 0);
    let from = before;
    drag(cx, from, point(row.right() - px(5.), row.center().y));
    for _ in 0..10 {
        frames(cx);
    }
    assert!(middle(cx, 0).x < before.x - px(50.), "the row moved on by itself");
}

#[gpui_kit::test]
fn the_chosen_tab_stays_in_view_when_the_window_narrows(cx: &mut TestAppContext) {
    let cx = open(cx, 7, 8);
    cx.simulate_resize(size(px(1900.), px(300.)));
    frames(cx);
    cx.simulate_resize(size(px(760.), px(300.)));
    frames(cx);
    assert!(seen(cx, 7));
}

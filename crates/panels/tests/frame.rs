use std::sync::Arc;
use aurora_host::FakeHost;
use aurora_panels::{Dock, Registry, Surface, Kind, Tab, resize_edge};
use aurora_theme as theme;
use gpui_kit::{AppContext as _, ParentElement as _, Styled as _, Context, Window, Entity, Subscription, EmptyView, Render, IntoElement, VisualTestContext, TestAppContext, MouseButton, Modifiers, div, point, size, px, Pixels, Point, ScrollEvent, ScrollDelta};

struct Stage(Entity<Dock>, #[allow(dead_code)] Subscription);
impl Render for Stage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        div().flex().size_full().child(div().flex_1()).child(resize_edge(&self.0, width, cx))
            .child(div().h_full().w(width * self.0.read(cx).width_share()).child(self.0.clone()))
    }
}
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move((from + to) / 2., MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}
#[gpui_kit::test]
fn pointer_navigation_focus_search_scroll_resize(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let mut registry = Registry::default();
        for k in [Kind::Files, Kind::Canvas, Kind::Review] {
            registry = registry.with(k, |_,_,_,cx| cx.new(|_| EmptyView).into());
        }
        let dock = cx.new(|cx| Dock::new(Arc::new(FakeHost::new()),registry,Surface::Build,cx));
        dock.update(cx, |d,cx| {
            d.open(Tab::panel(Kind::Files),window,cx);
            d.open(Tab::panel(Kind::Review),window,cx);
        });
        made = Some(dock.clone());
        let observer = cx.observe(&dock, |_,_,cx| cx.notify());
        Stage(dock,observer)
    });
    let dock = made.unwrap();
    cx.simulate_resize(size(theme::WINDOW_WIDTH,theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let active = |cx: &mut VisualTestContext| cx.update(|_,cx| {
        let d = dock.read(cx);
        d.tabs().find(|(id,_)| Some(*id)==d.active()).map(|(_,t)| t.kind)
    });
    let a = cx.debug_bounds("Files").unwrap();
    let b = cx.debug_bounds("Review").unwrap();
    let head = cx.debug_bounds("dock-head").unwrap();
    assert!(b.top()>head.top() && b.center().y==head.center().y);
    cx.simulate_click(a.center(),Modifiers::default());
    assert_eq!(active(cx),Some(Kind::Files));
    cx.simulate_keystrokes("right");
    assert_eq!(active(cx),Some(Kind::Review));
    let before = cx.update(|w,c| w.focused(c));
    cx.simulate_keystrokes("tab");
    assert_ne!(before,cx.update(|w,c| w.focused(c)));
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(before,cx.update(|w,c| w.focused(c)));
    drag(cx,a.center(),b.center());
    assert!(cx.debug_bounds("Files").unwrap().left()>cx.debug_bounds("Review").unwrap().left());
    let edge = cx.debug_bounds("resize-edge").unwrap().center();
    drag(cx,edge,edge-point(theme::ICON_RAIL_WIDTH,px(0.)));
    assert!(cx.update(|_,cx|dock.read(cx).width_share())>theme::DOCK_SHARE);
    let at = cx.debug_bounds("Review").unwrap().center();
    cx.simulate_click(at,Modifiers::default());
    cx.simulate_keystrokes("ctrl-t");
    assert_eq!(active(cx),Some(Kind::New));
    cx.simulate_input("canvas");
    cx.simulate_keystrokes("enter");
    assert_eq!(active(cx),Some(Kind::Canvas));
    cx.simulate_keystrokes("ctrl-w");
    assert_eq!(active(cx),Some(Kind::Files));
    cx.simulate_keystrokes("ctrl-t ctrl-t ctrl-t ctrl-t ctrl-t");
    let pos = cx.debug_bounds("strip").unwrap().center();
    let left = cx.debug_bounds("Files").unwrap().left();
    cx.simulate_event(ScrollEvent { position:pos, delta:ScrollDelta::Pixels(point(px(0.),theme::ICON_RAIL_WIDTH)), ..Default::default() });
    cx.run_until_parked();
    assert!(cx.debug_bounds("Files").unwrap().left()>left);
}

/// A closing tab folds where it stood, and the tab after it takes over.
#[gpui_kit::test]
fn a_closed_tab_folds_in_place_and_its_neighbour_is_selected(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let mut registry = Registry::default();
        for k in [Kind::Files, Kind::Canvas, Kind::Review] {
            registry = registry.with(k, |_,_,_,cx| cx.new(|_| EmptyView).into());
        }
        let dock = cx.new(|cx| Dock::new(Arc::new(FakeHost::new()),registry,Surface::Build,cx));
        dock.update(cx, |d,cx| {
            for k in [Kind::Files, Kind::Review, Kind::Canvas] { d.open(Tab::panel(k),window,cx); }
        });
        made = Some(dock.clone());
        let observer = cx.observe(&dock, |_,_,cx| cx.notify());
        Stage(dock,observer)
    });
    let dock = made.unwrap();
    cx.simulate_resize(size(theme::WINDOW_WIDTH,theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let files = cx.debug_bounds("Files").unwrap();
    let middle = cx.debug_bounds("Review").unwrap();
    cx.update(|window, cx| dock.update(cx, |d, cx| {
        let id = d.tabs().find(|(_,t)| t.kind == Kind::Review).map(|(id,_)| *id).unwrap();
        d.select(id, window, cx);
        d.close(id, window, cx);
    }));
    cx.run_until_parked();
    let ghost = cx.debug_bounds("leaving").expect("folding");
    assert!(ghost.left() >= files.right() && ghost.left() <= middle.right(), "{ghost:?} {middle:?}");
    let active = cx.update(|_,cx| {
        let d = dock.read(cx);
        d.tabs().find(|(id,_)| Some(*id)==d.active()).map(|(_,t)| t.kind)
    });
    assert_eq!(active, Some(Kind::Canvas));
    cx.executor().advance_clock(theme::motion::EXIT * 2);
    cx.run_until_parked();
    assert!(cx.debug_bounds("leaving").is_none());
}

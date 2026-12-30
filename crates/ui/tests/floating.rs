//! Hand-made floating things and Kit menus go away: a press outside, the
//! window left, Escape one layer at a time, one open at a time.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    div, px, size, AppContext as _, Context, InteractiveElement as _, IntoElement, Modifiers,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    VisualTestContext, Window,
};

#[derive(Default)]
struct Page {
    picker: bool,
    side: bool,
    other: bool,
    under: usize,
}

fn surface(name: &'static str) -> impl IntoElement {
    div().debug_selector(move || name.into()).w(px(100.)).h(px(60.))
}

/// Where each floating thing is placed: by its owner.
fn placed(name: &'static str, x: f32, close: impl Fn(&mut Window, &mut gpui_kit::App) + 'static) -> ui::Floating {
    ui::floating(name, close).absolute().left(px(x)).top(px(100.)).child(surface(name))
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let close = move |set: fn(&mut Page)| {
            let view = view.clone();
            move |_: &mut Window, cx: &mut gpui_kit::App| {
                let _ = view.update(cx, |page, cx| {
                    set(page);
                    cx.notify();
                });
            }
        };
        let button = div()
            .id("trigger")
            .debug_selector(|| "trigger".into())
            .w(px(100.))
            .h(px(30.))
            .on_click(cx.listener(|page, _, _, cx| {
                page.picker = !page.picker;
                cx.notify();
            }));
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("under")
                    .debug_selector(|| "under".into())
                    .absolute()
                    .left(px(600.))
                    .top(px(400.))
                    .size(px(60.))
                    .on_click(cx.listener(|page, _, _, _| page.under += 1)),
            )
            .child(ui::floating_part("picker", button))
            .when_some(self.picker.then_some(()), |d, _| {
                d.child(placed("picker", 0., close(|p| p.picker = false)))
            })
            .when_some(self.side.then_some(()), |d, _| {
                d.child(placed("side", 200., close(|p| p.side = false)).inside("picker"))
            })
            .when_some(self.other.then_some(()), |d, _| {
                d.child(placed("other", 400., close(|p| p.other = false)))
            })
    }
}

use gpui_kit::prelude::FluentBuilder as _;

fn open(cx: &mut TestAppContext) -> (gpui_kit::Entity<Page>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
    });
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Page::default());
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.update(|window, _| window.activate_window());
    frames(cx);
    (made.expect("a page"), cx)
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn show(page: &gpui_kit::Entity<Page>, cx: &mut VisualTestContext, set: fn(&mut Page)) {
    cx.update(|_, cx| {
        page.update(cx, |p, cx| {
            set(p);
            cx.notify();
        })
    });
    frames(cx);
}

fn state(page: &gpui_kit::Entity<Page>, cx: &mut VisualTestContext) -> (bool, bool, bool) {
    cx.update(|_, cx| {
        let p = page.read(cx);
        (p.picker, p.side, p.other)
    })
}

fn press(cx: &mut VisualTestContext, on: &'static str) {
    let at = cx.debug_bounds(on).expect(on).center();
    cx.simulate_click(at, Modifiers::default());
    frames(cx);
}

#[gpui_kit::test]
fn a_press_inside_any_part_keeps_it_and_outside_closes_it(cx: &mut TestAppContext) {
    let (page, cx) = open(cx);
    show(&page, cx, |p| p.picker = true);
    show(&page, cx, |p| p.side = true);
    press(cx, "picker");
    assert_eq!(state(&page, cx), (true, false, false), "a press on the picker closes only its side list");
    show(&page, cx, |p| p.side = true);
    press(cx, "side");
    assert_eq!(state(&page, cx), (true, true, false), "the side list counts as inside");
    press(cx, "under");
    assert_eq!(state(&page, cx), (false, false, false));
    cx.update(|_, cx| assert_eq!(page.read(cx).under, 1, "the press still acts"));
}

#[gpui_kit::test]
fn the_opening_button_toggles(cx: &mut TestAppContext) {
    let (page, cx) = open(cx);
    press(cx, "trigger");
    assert_eq!(state(&page, cx).0, true);
    press(cx, "trigger");
    assert_eq!(state(&page, cx).0, false, "not closed and opened again");
}

#[gpui_kit::test]
fn escape_goes_one_layer_at_a_time(cx: &mut TestAppContext) {
    let (page, cx) = open(cx);
    show(&page, cx, |p| p.picker = true);
    show(&page, cx, |p| p.side = true);
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert_eq!(state(&page, cx), (true, false, false));
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert_eq!(state(&page, cx), (false, false, false));
}

#[gpui_kit::test]
fn leaving_the_window_closes_everything(cx: &mut TestAppContext) {
    let (page, cx) = open(cx);
    show(&page, cx, |p| p.picker = true);
    show(&page, cx, |p| p.side = true);
    cx.deactivate_window();
    frames(cx);
    assert_eq!(state(&page, cx), (false, false, false));
}

#[gpui_kit::test]
fn only_one_is_open_at_a_time(cx: &mut TestAppContext) {
    let (page, cx) = open(cx);
    show(&page, cx, |p| p.picker = true);
    show(&page, cx, |p| p.other = true);
    assert_eq!(state(&page, cx), (false, false, true));
}

struct Menu;

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use ui::menu::DropdownMenu as _;
        div().size_full().child(
            div().debug_selector(|| "opener".into()).child(
                ui::button("open", "Menu", ui::ButtonKind::Ghost, cx)
                    .dropdown_menu(|menu, _, _| menu.item(ui::menu::item("One"))),
            ),
        )
    }
}

fn in_a_menu(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.context_stack().iter().any(|c| c.contains("PopupMenu")))
}

#[gpui_kit::test]
fn a_kit_menu_closes_when_the_window_is_left(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Menu);
        Root::new(page, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    frames(cx);
    press(cx, "opener");
    assert!(in_a_menu(cx), "the menu is open and has the keyboard");
    cx.deactivate_window();
    frames(cx);
    assert!(!in_a_menu(cx));
}

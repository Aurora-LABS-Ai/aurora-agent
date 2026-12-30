//! The product switcher with real keys and clicks.

use std::cell::RefCell;
use std::rc::Rc;

use aurora_chat_surface::{Surface, SurfaceSwitcher, Switch};
use aurora_theme::Density;
use gpui_kit::{px, size, Entity, Modifiers, TestAppContext, VisualTestContext};

type Said = Rc<RefCell<Vec<Surface>>>;

fn open(cx: &mut TestAppContext) -> (Entity<SurfaceSwitcher>, Said, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let (switcher, cx) = cx.add_window_view(|_, cx| SurfaceSwitcher::new(Surface::Build, cx));
    let said = Said::default();
    let into = said.clone();
    cx.update(|_, cx| {
        cx.subscribe(&switcher, move |_, Switch(to): &Switch, _| into.borrow_mut().push(*to)).detach();
    });
    cx.run_until_parked();
    (switcher, said, cx)
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on screen")).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// Each product's line stays one line, and the menu stays in the window.
#[gpui_kit::test]
fn each_description_is_drawn_on_one_line(cx: &mut TestAppContext) {
    one_line_each(cx, Density::Normal);
}

/// "Compact" shrinks spacing, not words.
#[gpui_kit::test]
fn and_still_on_one_line_at_compact_spacing(cx: &mut TestAppContext) {
    one_line_each(cx, Density::Compact);
}

fn one_line_each(cx: &mut TestAppContext, spacing: Density) {
    let (_, _, cx) = open(cx);
    cx.update(|_, cx| {
        let mut settings = aurora_theme::get(cx).settings.clone();
        settings.spacing = spacing;
        aurora_theme::apply(cx, &settings);
    });
    cx.simulate_resize(size(px(760.), px(600.)));
    click(cx, "surface-button");
    let one_line = cx.update(|_, cx| {
        aurora_theme::get(cx).roles.get(aurora_theme::Role::Help).size * 2.
    });
    let menu = cx.debug_bounds("surface-menu").expect("the menu");
    for name in ["surface-tagline-0", "surface-tagline-1"] {
        let line = cx.debug_bounds(name).expect("the description");
        assert!(line.size.height < one_line, "{name} broke into lines: {line:?}");
        assert!(line.right() <= menu.right(), "{name} leaves the menu: {line:?} {menu:?}");
    }
    assert!(menu.right() <= px(760.), "{menu:?}");
}

/// The one table of text: a larger `Name` grows the product's name and not the
/// sentence under it.
#[gpui_kit::test]
fn a_larger_name_role_grows_names_and_nothing_else(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx);
    click(cx, "surface-button");
    let height = |cx: &mut VisualTestContext, at: &'static str| {
        cx.debug_bounds(at).expect(at).size.height
    };
    let (name, line) = (height(cx, "surface-name-0"), height(cx, "surface-tagline-0"));
    cx.update(|window, cx| {
        let mut spec = aurora_theme::get(cx).roles.get(aurora_theme::Role::Name).clone();
        spec.size = px(30.);
        cx.global_mut::<aurora_theme::Theme>()
            .roles
            .set(aurora_theme::Role::Name, spec);
        window.refresh();
    });
    cx.run_until_parked();
    assert!(height(cx, "surface-name-0") > name * 1.5, "a name follows its role");
    assert_eq!(height(cx, "surface-tagline-0"), line, "a sentence does not");
}

#[gpui_kit::test]
fn a_click_or_the_keys_switch_and_the_same_product_says_nothing(cx: &mut TestAppContext) {
    let (_, said, cx) = open(cx);
    click(cx, "surface-button");
    click(cx, "surface-row-1");
    assert!(said.borrow().is_empty(), "Build is already shown");
    assert!(cx.debug_bounds("surface-menu").is_none());

    click(cx, "surface-button");
    click(cx, "surface-row-0");
    assert_eq!(*said.borrow(), [Surface::Chat]);

    click(cx, "surface-button");
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(*said.borrow(), [Surface::Chat, Surface::Build]);

    click(cx, "surface-button");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("surface-menu").is_none());
    assert_eq!(said.borrow().len(), 2);
}

//! A tooltip for anything that is not a Kit button (which takes `.tooltip(text)`
//! itself): `div().id("x").tooltip(aurora_ui::tooltip("Copy"))`.
//!
//! A long text (a whole command, a path) wraps in a box of one width. Left to
//! itself the Kit draws it as one line, across the window and out of it. A Kit
//! button builds its own tooltip and offers no width, so a sentence given to
//! one goes through [`tooltip_lines`].

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;

/// The most lines one shows; the rest ends in an ellipsis.
const MOST_LINES: usize = 10;
/// About as many letters as fit in `theme::TOOLTIP_WIDTH`.
const LINE_CHARS: usize = 40;

pub fn tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| {
        if just_pressed(window.mouse_position(), cx) {
            return cx.new(|_| Nothing).into();
        }
        tooltip_view(text.clone(), window, cx)
    }
}

/// Where the last press was, until the pointer has gone somewhere else. Who has
/// just pressed a thing knows it: its tooltip would only lie over the next one.
#[derive(Default)]
struct Pressed(Option<Point<Pixels>>);

impl Global for Pressed {}

struct Nothing;

impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn just_pressed(at: Point<Pixels>, cx: &App) -> bool {
    let near = theme::get(cx).control.md.height;
    cx.try_global::<Pressed>()
        .and_then(|pressed| pressed.0)
        .is_some_and(|was| (was.x - at.x).abs() < near && (was.y - at.y).abs() < near)
}

/// Put on the window's outermost element, so that a press closes its tooltip
/// for good and not only until the pointer moves by a hair.
pub fn quiet_after_press<E: InteractiveElement>(root: E) -> E {
    root.capture_any_mouse_down(|event, _, cx| {
        cx.default_global::<Pressed>().0 = Some(event.position);
    })
    .on_mouse_move(|event, _, cx| {
        let left = cx.try_global::<Pressed>().is_some_and(|pressed| pressed.0.is_some())
            && !just_pressed(event.position, cx);
        if left {
            cx.default_global::<Pressed>().0 = None;
        }
    })
}

/// The same, already built: for a place that asks for the view.
pub fn tooltip_view(text: SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    let t = theme::get(cx);
    Tooltip::element(move |_, _| {
        div()
            .debug_selector(|| "tooltip-text".into())
            .max_w(theme::TOOLTIP_WIDTH)
            .whitespace_normal()
            .line_clamp(MOST_LINES)
            .text_ellipsis()
            .child(text.clone())
    })
    .bg(t.color.tooltip_bg)
    .text_color(t.color.tooltip_text)
    .border_color(t.color.tooltip_line)
    .rounded(t.radius.md)
    .text_role(Role::Help, cx)
    .font_features(theme::font_features())
    .build(window, cx)
}

/// `text` broken into lines a tooltip has room for, for a Kit button's
/// `.tooltip(..)`: between words, and inside one longer than a line (a path).
/// A short text stays as it is.
pub fn tooltip_lines(text: &str) -> SharedString {
    if text.chars().count() <= LINE_CHARS {
        return SharedString::from(text.to_string());
    }
    let mut lines = String::with_capacity(text.len() + text.len() / LINE_CHARS);
    let mut used = 0;
    for word in text.split_whitespace() {
        if used > 0 {
            if used + 1 + word.chars().count() > LINE_CHARS {
                lines.push('\n');
                used = 0;
            } else {
                lines.push(' ');
                used += 1;
            }
        }
        for letter in word.chars() {
            if used == LINE_CHARS {
                lines.push('\n');
                used = 0;
            }
            lines.push(letter);
            used += 1;
        }
    }
    lines.into()
}

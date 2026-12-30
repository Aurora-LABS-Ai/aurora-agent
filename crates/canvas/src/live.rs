//! Where a page that runs will go. Web pages, React canvases and Mermaid
//! diagrams need a web engine, which this package does not have. The browser
//! package fills the place with [`set_live_page`]; until then it is a card
//! that says so.

use std::rc::Rc;

use aurora_theme::{self as theme, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;

use crate::model::Kind;

/// What a web engine needs to draw one.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub chat: String,
    pub artifact: String,
    pub version: String,
    pub title: String,
    pub kind: Kind,
    pub source: String,
}

type Hook = Rc<dyn Fn(&Page, &mut Window, &mut App) -> Option<AnyElement>>;

struct LiveHook {
    kinds: &'static [Kind],
    draw: Hook,
}

impl Global for LiveHook {}

/// Draw pages of these `kinds` with `hook`. `None` from it keeps the card.
pub fn set_live_page(
    kinds: &'static [Kind],
    hook: impl Fn(&Page, &mut Window, &mut App) -> Option<AnyElement> + 'static,
    cx: &mut App,
) {
    cx.set_global(LiveHook { kinds, draw: Rc::new(hook) });
}

/// Whether a page of this kind is drawn here, and not only named on a card.
pub(crate) fn draws(kind: Kind, cx: &App) -> bool {
    cx.try_global::<LiveHook>().is_some_and(|hook| hook.kinds.contains(&kind))
}

fn needs(kind: Kind) -> &'static str {
    match kind {
        Kind::Mermaid => "This diagram is drawn by a web engine, which this window does not have yet. Today's Aurora shows it.",
        Kind::React => "This is a live canvas. It runs in a web engine, which this window does not have yet. Today's Aurora shows it.",
        _ => "This is a web page. It needs a web engine, which this window does not have yet. Today's Aurora shows it.",
    }
}

/// The place where the page goes. The title and kind are written by whoever
/// holds it, just above. `show_code` is the card's one way out.
pub(crate) fn live_page(
    page: &Page,
    show_code: Box<dyn Fn(&mut Window, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let hook = draws(page.kind, cx).then(|| cx.global::<LiveHook>().draw.clone());
    if let Some(drawn) = hook.and_then(|hook| hook(page, window, cx)) {
        return drawn;
    }
    let button = ui::button("show-code", "Show code", ui::ButtonKind::Secondary, cx)
        .on_click(move |_, window, cx| show_code(window, cx));
    let t = theme::get(cx);
    div()
        .debug_selector(|| "live-card".into())
        .flex()
        .flex_col()
        .items_start()
        .gap(t.space.s2)
        .p(t.space.s4)
        .rounded(t.radius.lg)
        .bg(t.color.quiet)
        .child(
            div()
                // Full width, so the words wrap inside the card.
                .w_full()
                .flex()
                .items_start()
                .gap(t.space.s2)
                .child(
                    div()
                        .flex_none()
                        .text_color(t.color.text_muted)
                        .child(ui::icon(page.kind.icon()).size(theme::icon::MD)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_role(aurora_theme::Role::Help, cx)
                        .text_color(t.color.text_muted)
                        .child(needs(page.kind)),
                ),
        )
        .child(button)
        .into_any_element()
}

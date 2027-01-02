//! The edge between a panel and the chat card, dragged to size the panel.
//!
//! What people see there is the card's border, a gap away from the edge itself,
//! so the edge can be taken hold of from that border on. Only its own strip
//! lights up under the pointer.

use std::{cell::Cell, marker::PhantomData};

use aurora_theme as theme;
use gpui_kit::{
    div, prelude::FluentBuilder as _, App, AppContext as _, EmptyView, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _, Window,
};

/// Which side of the edge the card is on.
#[derive(Clone, Copy, PartialEq)]
pub enum CardSide {
    Left,
    Right,
}

/// What is dragged: where in the edge it was taken hold of, so that the panel
/// does not jump to the pointer. `T` tells one edge's drag from another's.
struct Held<T> {
    at: Cell<Pixels>,
    of: PhantomData<T>,
}

/// A strip to put between the panel and the card's padding (`space.s2`).
/// `moved` is told where the strip's left side should be, in the window.
pub fn drag_edge<T: 'static>(
    id: &'static str,
    card: CardSide,
    moved: impl Fn(Pixels, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let t = theme::get(cx);
    let (strip, lit) = (t.space.s1, t.color.border_strong);
    // Over the padding and the card's border.
    let reach = t.space.s2 + theme::stroke::THICK;
    let before_strip = if card == CardSide::Left { reach } else { Pixels::ZERO };
    let held = Held::<T> { at: Cell::new(Pixels::ZERO), of: PhantomData };
    div().relative().flex_none().h_full().w(strip).child(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .group(id)
            .absolute()
            .top_0()
            .left(-before_strip)
            .h_full()
            .w(strip + reach)
            .flex()
            .when(card == CardSide::Left, |area| area.justify_end())
            .cursor_col_resize()
            .on_drag(held, move |held, at, _, cx| {
                // A quick first move can already be past the edge.
                held.at.set(at.x.max(Pixels::ZERO).min(strip + reach));
                cx.new(|_| EmptyView)
            })
            .on_drag_move::<Held<T>>(move |event, window, cx| {
                let left = event.event.position.x - event.drag(cx).at.get();
                moved(left + before_strip, window, cx);
            })
            .child(div().h_full().w(strip).group_hover(id, move |line| line.bg(lit))),
    )
}

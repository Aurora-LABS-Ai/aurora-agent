//! One row of things that may not fit: tabs, pills, a wide set of chips.
//!
//! `scroll_row("shells").children(pills).show(active, stamp).on(color.rail)`
//!
//! When everything fits it is a plain row. When it does not, an arrow appears
//! at the side there is more, with a soft fade under it; the plain wheel moves
//! the row and, at its end, moves the page; it can be dragged; and the chosen
//! or focused child is always brought fully into view.

use std::cell::Cell;
use std::hash::{Hash, Hasher};

use aurora_theme as theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::clip::Clip;
use crate::{icon_button, Name};

#[derive(IntoElement)]
pub struct ScrollRow {
    id: ElementId,
    children: Vec<AnyElement>,
    gap: Option<Pixels>,
    show: Option<(usize, u64)>,
    on: Option<Hsla>,
    handle: Option<ScrollHandle>,
    /// The children are dragged themselves (dock tabs): no drag-to-scroll.
    held: bool,
}

pub fn scroll_row(id: impl Into<ElementId>) -> ScrollRow {
    ScrollRow {
        id: id.into(),
        children: Vec::new(),
        gap: None,
        show: None,
        on: None,
        handle: None,
        held: false,
    }
}

impl ScrollRow {
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = Some(gap);
        self
    }

    /// The child to bring into view: when the row is first drawn, and again
    /// whenever the index or `stamp` (say, a hash of the labels) changes.
    pub fn show(mut self, index: usize, stamp: impl Hash) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        stamp.hash(&mut hasher);
        self.show = Some((index, hasher.finish()));
        self
    }

    /// The colour the row sits on, for the fade. The conversation's by default.
    pub fn on(mut self, color: Hsla) -> Self {
        self.on = Some(color);
        self
    }

    /// For children that are dragged themselves: dragging never scrolls the
    /// row, and one held at an end brings more of the row to it.
    pub fn children_drag(mut self) -> Self {
        self.held = true;
        self
    }

    /// The caller's own handle, when it also moves or reads the row.
    pub fn track(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }
}

impl ParentElement for ScrollRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

#[derive(Default)]
struct State {
    handle: ScrollHandle,
    /// Whether the children are wider than the row, as last laid out.
    over: Cell<bool>,
    shown: Cell<Option<(usize, u64, usize)>>,
    /// How wide the row was at its last layout.
    wide: Cell<Pixels>,
    /// The child to bring into view after the next layout.
    want: Cell<Option<usize>>,
    focused: Cell<Option<usize>>,
    focus: Vec<FocusHandle>,
    /// Where a drag began: the pointer and the offset; and whether it moved.
    drag: Cell<Option<(Pixels, Pixels)>>,
    dragged: Cell<bool>,
}

/// How far the row moves each frame while something is held at its end.
const HELD: Pixels = px(8.0); // theme-exempt: a scrolling speed, not a size
/// A pointer that has moved this far is dragging, not clicking.
const DRAG_AFTER: Pixels = px(4.0); // theme-exempt: a pointer threshold, not a size
/// What an arrow and its fade take at one end of a row this wide, and the
/// button and fade they are made of. A narrow row gets small ones, or the two
/// arrows would be all there is of it.
fn ends(wide: Pixels, cx: &App) -> (theme::ControlSize, Pixels) {
    let t = theme::get(cx);
    let narrow = wide > px(0.0) && wide <theme::MENU_WIDTH * 0.8; // theme-exempt: not yet laid out
    if narrow {
        (t.control.xs, t.space.s1)
    } else {
        (t.control.sm, t.space.s4)
    }
}

/// The widest a child can be and still be whole in an overflowing row this
/// wide. `arrows` is how many ends have more beyond them: one for the first or
/// the last child, two for any other.
pub fn scroll_row_room(wide: Pixels, arrows: usize, cx: &App) -> Pixels {
    let (control, fade) = ends(wide, cx);
    wide - (control.height + fade) * arrows as f32
}

/// One press of an arrow: the first child cut off on that side comes in whole,
/// so none is ever stepped over.
fn step(handle: &ScrollHandle, left: bool, clear: Pixels, count: usize) {
    let view = handle.bounds();
    let x = handle.offset().x;
    let mut children = (0..count).filter_map(|at| handle.bounds_for_item(at));
    let next = if left {
        // The last one that starts out of sight: its end goes to the end.
        children
            .filter(|child| child.left() + x < view.left() + clear)
            .last()
            .map(|child| view.right() - child.right() - clear)
    } else {
        // The first one that ends out of sight: its start goes to the start.
        children
            .find(|child| child.right() + x > view.right() - clear)
            .map(|child| view.left() - child.left() + clear)
    };
    // A child wider than the view cannot come in whole: move a view's worth.
    let next = next.filter(|next| if left { *next > x } else { *next < x });
    let by = view.size.width;
    move_to(handle, next.unwrap_or(if left { x + by } else { x - by }));
}

/// Brings a child wholly into view, clear of what covers the ends. A child
/// wider than that shows from its start.
fn into_view(handle: &ScrollHandle, at: usize, clear: Pixels) -> bool {
    let Some(child) = handle.bounds_for_item(at) else {
        return false;
    };
    let view = handle.bounds();
    let mut x = handle.offset().x;
    if child.right() + x > view.right() - clear {
        x = view.right() - clear - child.right();
    }
    if child.left() + x < view.left() + clear {
        x = view.left() + clear - child.left();
    }
    move_to(handle, x)
}

fn move_to(handle: &ScrollHandle, x: Pixels) -> bool {
    let at = handle.offset();
    let x = x.clamp(-handle.max_offset().x, px(0.0)); // theme-exempt: an offset
    let moved = x != at.x;
    handle.set_offset(point(x, at.y));
    moved
}

impl RenderOnce for ScrollRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let drags = !self.held;
        let count = self.children.len();
        let state = window.use_keyed_state((self.id.clone(), "row"), cx, |_, _| State::default());
        state.update(cx, |state, cx| {
            while state.focus.len() < count {
                state.focus.push(cx.focus_handle().tab_stop(false));
            }
        });
        let (control, fade) = ends(state.read(cx).wide.get(), cx);
        let t = theme::get(cx);
        let space = t.space;
        let base = self.on.unwrap_or(t.color.conversation);
        let (handle, over, focus) = {
            let state = state.read(cx);
            (
                self.handle.clone().unwrap_or_else(|| state.handle.clone()),
                state.over.get(),
                state.focus.clone(),
            )
        };
        // The chosen child, then the one the keyboard is on. It is brought in
        // once it has a place, after layout.
        let focused = focus
            .iter()
            .take(count)
            .position(|h| h.contains_focused(window, cx));
        // An arrow and the fade beside it hide this much of each end.
        let clear = control.height + fade;
        {
            let state = state.read(cx);
            if let Some((index, stamp)) = self.show {
                let now = Some((index, stamp, count));
                if state.shown.get() != now {
                    state.shown.set(now);
                    state.want.set(Some(index));
                }
            }
            if focused != state.focused.get() {
                state.focused.set(focused);
                if focused.is_some() {
                    state.want.set(focused);
                }
            }
        }

        let arrow = |left: bool, cx: &App| {
            let there = if left {
                handle.offset().x < px(-0.5) // theme-exempt: rounding
            } else {
                handle.offset().x > -handle.max_offset().x + px(0.5) // theme-exempt: rounding
            };
            let (name, label, mark) = if left {
                (Name::ChevronLeft, "Show earlier", "row-back")
            } else {
                (Name::ChevronRight, "Show more", "row-more")
            };
            let scroll = handle.clone();
            // Over the row, on its colour: the row never shifts to make room.
            there.then(|| {
                div()
                    .debug_selector(move || mark.into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .when(left, |this| this.left_0())
                    .when(!left, |this| this.right_0())
                    .flex()
                    .items_center()
                    .occlude()
                    .child(
                        icon_button(mark, name, label, control, cx)
                            .tab_stop(false)
                            .on_click(move |_, window, _| {
                                step(&scroll, left, clear, count);
                                window.refresh();
                            }),
                    )
            })
        };
        let back = over.then(|| arrow(true, cx)).flatten();
        let more = over.then(|| arrow(false, cx)).flatten();

        let mut viewport = div()
            .id(id.clone())
            .debug_selector(|| "row-view".into())
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            // Room for a dot or a focus ring at either end, taken from outside
            // the row so its first child stays in line with what is under it.
            .px(space.half)
            .mx(-space.half)
            .gap(self.gap.unwrap_or(space.s1))
            .overflow_x_scroll()
            .track_scroll(&handle)
            .children(self.children.into_iter().enumerate().map(|(at, child)| {
                div().flex_none().track_focus(&focus[at]).child(child)
            }));
        // The wheel is handled below, so it can be handed on at the ends.
        viewport.style().restrict_scroll_to_axis = Some(true);
        let wheel = handle.clone();
        let viewport = viewport.on_scroll(move |event, window, cx| {
            let by = event.delta.pixel_delta(window.line_height());
            if by.x != px(0.0) || event.modifiers.control {
                return;
            }
            if move_to(&wheel, wheel.offset().x + by.y) {
                cx.stop_propagation();
                window.refresh();
            }
        });

        // After layout: does it overflow, and where is there more to see.
        let watch = {
            let (handle, state) = (handle.clone(), state.clone());
            canvas(
                |_, _, _| (),
                move |_, _, window, cx| {
                    // The row lies under its arrows, so its own range says it all.
                    let now = handle.max_offset().x > px(0.5); // theme-exempt: rounding
                    let state = state.read(cx);
                    // A narrower or wider row brings the chosen child back in.
                    let wide = handle.bounds().size.width;
                    if state.wide.replace(wide) != wide {
                        state.shown.set(None);
                        window.request_animation_frame();
                    }
                    if now != state.over.get() {
                        state.over.set(now);
                        // The row got narrower or wider: look again.
                        state.shown.set(None);
                        window.request_animation_frame();
                    } else if let Some(at) = state.want.take() {
                        let ends = if now { clear } else { px(0.0) }; // theme-exempt: an offset
                        if into_view(&handle, at, ends) {
                            window.request_animation_frame();
                        }
                    }
                    if !now {
                        return;
                    }
                    let inner = handle.bounds();
                    // A child held at an end brings more of the row to it.
                    if !drags && cx.has_active_drag() {
                        let pointer = window.mouse_position();
                        let toward = if pointer.x < inner.left() + clear {
                            HELD
                        } else if pointer.x > inner.right() - clear {
                            -HELD
                        } else {
                            px(0.0) // theme-exempt: an offset
                        };
                        let beside = pointer.y >= inner.top() && pointer.y <= inner.bottom();
                        if beside && move_to(&handle, handle.offset().x + toward) {
                            window.request_animation_frame();
                        }
                    }
                    let wide = (fade * 1.5).min(inner.size.width);
                    let clear = base.opacity(0.0);
                    let at = handle.offset().x;
                    for (there, x, from, to) in [
                        // Each fade starts where its arrow ends.
                        (at < px(-0.5), inner.left() + control.height, base, clear), // theme-exempt: rounding
                        (
                            at > -handle.max_offset().x + px(0.5), // theme-exempt: rounding
                            inner.right() - control.height - wide,
                            clear,
                            base,
                        ),
                    ] {
                        if there {
                            let edge = Bounds::new(point(x, inner.top()), size(wide, inner.size.height));
                            window.paint_quad(fill(
                                edge,
                                linear_gradient(
                                    90.0,
                                    linear_color_stop(from, 0.0),
                                    linear_color_stop(to, 1.0),
                                ),
                            ));
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
        };

        let down = state.clone();
        let start = handle.clone();
        let moved = state.clone();
        let drag = handle.clone();
        let up = state.clone();
        div()
            .id((id, "frame"))
            .relative()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                let state = down.read(cx);
                state.dragged.set(false);
                // A row that all fits swallows nothing, and nor does one whose
                // children are dragged themselves.
                let row = drags && state.over.get();
                state.drag.set(row.then(|| (event.position.x, start.offset().x)));
            })
            .on_mouse_move(move |event, window, cx| {
                let state = moved.read(cx);
                let Some((from, offset)) = state.drag.get() else {
                    return;
                };
                if event.pressed_button != Some(MouseButton::Left) {
                    state.drag.set(None);
                    return;
                }
                let by = event.position.x - from;
                if by.abs() > DRAG_AFTER {
                    state.dragged.set(true);
                }
                if state.dragged.get() && move_to(&drag, offset + by) {
                    window.refresh();
                }
            })
            // A drag that ends on a tab is not a click on it.
            .capture_any_mouse_up(move |_, _, cx| {
                let state = up.read(cx);
                state.drag.set(None);
                if state.dragged.replace(false) {
                    cx.stop_propagation();
                }
            })
            // Nothing of the row is drawn under an arrow.
            .child({
                let handle = handle.clone();
                let arrow = control.height;
                // The viewport reaches `space.half` past the frame on each side.
                let past = space.half;
                Clip {
                    child: viewport.into_any_element(),
                    insets: move || {
                        if !over {
                            return (px(0.0), px(0.0)); // theme-exempt: nothing to hide
                        }
                        let at = handle.offset().x;
                        let gone = |there: bool| if there { arrow + past } else { px(0.0) }; // theme-exempt: an inset
                        (
                            gone(at < px(-0.5)), // theme-exempt: rounding
                            gone(at > -handle.max_offset().x + px(0.5)), // theme-exempt: rounding
                        )
                    },
                }
            })
            .child(watch)
            .children(back)
            .children(more)
    }
}

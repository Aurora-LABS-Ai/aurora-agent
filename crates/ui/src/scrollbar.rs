//! The one scrollbar: up and down, and sideways, shown whenever there is more,
//! thin and quiet, firmer under the pointer, dragged with the mouse. It lies
//! over the list and takes no width from it.
//!
//! ```ignore
//! div().relative().flex_1().min_h_0()
//!     .child(the_list)                      // tracks `handle`
//!     .child(ui::scroll_bars("chats", &handle))
//! ```
//!
//! The handle may be a `ScrollHandle`, a `UniformListScrollHandle` or a
//! `ListState`. Never beside the Kit's own bar: one of the two goes.

use std::cell::Cell;

use aurora_theme as theme;
use gpui_kit::*;

/// What a list can say about itself. Offsets run from zero downwards.
pub trait ScrollPlace: Clone + 'static {
    fn view(&self) -> Bounds<Pixels>;
    /// How much is out of view, each way.
    fn more(&self) -> Point<Pixels>;
    fn offset(&self) -> Point<Pixels>;
    fn set(&self, offset: Point<Pixels>);
    fn drag(&self, _held: bool) {}
}

impl ScrollPlace for ScrollHandle {
    fn view(&self) -> Bounds<Pixels> {
        self.bounds()
    }
    fn more(&self) -> Point<Pixels> {
        let more = self.max_offset();
        point(more.x, more.y)
    }
    fn offset(&self) -> Point<Pixels> {
        ScrollHandle::offset(self)
    }
    fn set(&self, offset: Point<Pixels>) {
        self.set_offset(offset);
    }
}

impl ScrollPlace for UniformListScrollHandle {
    fn view(&self) -> Bounds<Pixels> {
        self.0.borrow().base_handle.bounds()
    }
    fn more(&self) -> Point<Pixels> {
        ScrollPlace::more(&self.0.borrow().base_handle)
    }
    fn offset(&self) -> Point<Pixels> {
        ScrollHandle::offset(&self.0.borrow().base_handle)
    }
    fn set(&self, offset: Point<Pixels>) {
        self.0.borrow().base_handle.set_offset(offset);
    }
}

impl ScrollPlace for ListState {
    fn view(&self) -> Bounds<Pixels> {
        self.viewport_bounds()
    }
    fn more(&self) -> Point<Pixels> {
        self.max_offset_for_scrollbar()
    }
    fn offset(&self) -> Point<Pixels> {
        self.scroll_px_offset_for_scrollbar()
    }
    fn set(&self, offset: Point<Pixels>) {
        self.set_offset_from_scrollbar(offset);
    }
    fn drag(&self, held: bool) {
        if held {
            self.scrollbar_drag_started();
        } else {
            self.scrollbar_drag_ended();
        }
    }
}

#[derive(Default)]
struct State {
    /// The thumb held, and where the pointer and the offset were.
    held: Cell<Option<(Thumb, Point<Pixels>, Point<Pixels>)>>,
    over: Cell<Option<bool>>,
    /// What the list said at the last drawing.
    seen: Cell<Option<(Bounds<Pixels>, Point<Pixels>, Point<Pixels>)>>,
}

#[derive(IntoElement)]
pub struct ScrollBars<H: ScrollPlace> {
    id: ElementId,
    place: H,
    down_only: bool,
}

pub fn scroll_bars<H: ScrollPlace>(id: impl Into<ElementId>, place: &H) -> ScrollBars<H> {
    ScrollBars {
        id: id.into(),
        place: place.clone(),
        down_only: false,
    }
}

#[cfg(test)]
mod tests {
    // By name: `super::*` carries a `test` macro that recurses.
    use super::{thumbs, ScrollPlace, Sizes};
    use gpui_kit::{point, px, size, Bounds, Pixels, Point};

    /// What an empty list with side padding says of itself.
    #[derive(Clone)]
    struct Padded;

    impl ScrollPlace for Padded {
        fn view(&self) -> Bounds<Pixels> {
            Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.))) // theme-exempt: test viewport
        }
        fn more(&self) -> Point<Pixels> {
            point(px(16.), px(0.)) // theme-exempt: test padding
        }
        fn offset(&self) -> Point<Pixels> {
            point(px(0.), px(0.))
        }
        fn set(&self, _: Point<Pixels>) {}
    }

    #[test]
    fn a_list_that_only_goes_down_draws_no_bar_along_its_foot() {
        let sizes = Sizes {
            thick: px(6.), // theme-exempt: test thumb geometry
            edge: px(2.), // theme-exempt: test thumb geometry
            least: px(48.), // theme-exempt: test thumb geometry
        };
        assert_eq!(thumbs(&Padded, &sizes, false).len(), 1, "sideways rows keep theirs");
        assert!(thumbs(&Padded, &sizes, true).is_empty());
    }
}

/// The room a list keeps at its right, so the bar that lies over it lies on no
/// text: the thumb's strip and a little air.
pub fn scroll_gutter(cx: &App) -> Pixels {
    let space = theme::get(cx).space;
    space.s1h + space.half * 2.0 + space.s1
}

/// `list`, which already scrolls up and down and tracks `place`, with the bar
/// over it. Size the result as the list itself would be sized (`flex_1`,
/// `w_full`). Never a bar along the foot: an empty list with side padding says
/// it has that much more sideways.
pub fn with_scroll_bars<H: ScrollPlace>(
    id: impl Into<ElementId>,
    list: impl IntoElement,
    place: &H,
) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(list)
        .child(ScrollBars {
            down_only: true,
            ..scroll_bars(id, place)
        })
}

/// A list that keeps its own place: give it rows and a height or a limit.
#[derive(IntoElement)]
pub struct ScrollList {
    id: ElementId,
    list: Div,
}

pub fn scroll_list(id: impl Into<ElementId>, list: Div) -> ScrollList {
    ScrollList {
        id: id.into(),
        list,
    }
}

impl RenderOnce for ScrollList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let kept = window.use_keyed_state((self.id.clone(), "place"), cx, |_, _| {
            ScrollHandle::default()
        });
        let place = kept.read(cx).clone();
        let gutter = scroll_gutter(cx);
        let list = self
            .list
            .id(self.id.clone())
            .pr(gutter)
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&place);
        with_scroll_bars((self.id, "bar"), list, &place)
    }
}

/// One thumb: the strip that takes the pointer, what is drawn, and how far the
/// content moves for each pixel the thumb does.
#[derive(Clone, Copy)]
struct Thumb {
    across: bool,
    grab: Bounds<Pixels>,
    drawn: Bounds<Pixels>,
    ratio: f32,
}

#[derive(Clone, Copy)]
struct Sizes {
    thick: Pixels,
    edge: Pixels,
    least: Pixels,
}

fn thumbs(place: &impl ScrollPlace, sizes: &Sizes, down_only: bool) -> Vec<Thumb> {
    let view = place.view();
    let (more, at) = (place.more(), place.offset());
    let mut out = Vec::new();
    for across in [false, true] {
        if across && down_only {
            continue;
        }
        let (more, at, long) = if across {
            (more.x, at.x, view.size.width)
        } else {
            (more.y, at.y, view.size.height)
        };
        if more < px(1.0) || long <= sizes.least { // theme-exempt: less than a pixel out of view
            continue;
        }
        let track = long - sizes.edge * 2.0;
        let length = (track * (long / (long + more))).max(sizes.least);
        let free = track - length;
        if free <= px(0.0) {
            continue; // theme-exempt above: no room to move
        }
        let start = sizes.edge + free * (-at / more).clamp(0.0, 1.0);
        let wide = sizes.thick + sizes.edge * 2.0;
        let (grab, drawn) = if across {
            let y = view.bottom() - wide;
            (
                Bounds::new(point(view.left() + start, y), size(length, wide)),
                Bounds::new(point(view.left() + start, y + sizes.edge), size(length, sizes.thick)),
            )
        } else {
            let x = view.right() - wide;
            (
                Bounds::new(point(x, view.top() + start), size(wide, length)),
                Bounds::new(point(x + sizes.edge, view.top() + start), size(sizes.thick, length)),
            )
        };
        out.push(Thumb {
            across,
            grab,
            drawn,
            ratio: more / free,
        });
    }
    out
}

impl<H: ScrollPlace> RenderOnce for ScrollBars<H> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, _| State::default());
        let t = theme::get(cx);
        let sizes = Sizes {
            thick: t.space.s1h,
            edge: t.space.half,
            least: t.space.s6 * 2.0,
        };
        let (quiet, firm) = (t.color.text.opacity(0.24), t.color.text.opacity(0.45)); // theme-exempt: the thumb, from the text colour
        // Half the thumb: a raw quad is not clamped the way an element is.
        let round = sizes.thick / 2.0;
        let place = self.place;
        let found = place.clone();
        let down_only = self.down_only;
        canvas(
            move |_, window, _| {
                thumbs(&found, &sizes, down_only)
                    .into_iter()
                    .map(|thumb| {
                        // A press on the thumb is not a press on the row under it.
                        let hitbox = window.insert_hitbox(thumb.grab, HitboxBehavior::BlockMouse);
                        (thumb, hitbox)
                    })
                    .collect::<Vec<_>>()
            },
            move |_, thumbs, window, cx| {
                let kept = state.read(cx);
                // A list learns its own length as it is laid out, which may be
                // after this drawing: while that changes, draw once more.
                let now = Some((place.view(), place.more(), place.offset()));
                if kept.seen.replace(now) != now {
                    window.request_animation_frame();
                }
                let pointer = window.mouse_position();
                for (thumb, hitbox) in &thumbs {
                    let held = kept.held.get().is_some_and(|(t, _, _)| t.across == thumb.across);
                    let color = if held || hitbox.is_hovered(window) { firm } else { quiet };
                    window.paint_quad(fill(thumb.drawn, color).corner_radii(round));
                }
                kept.over.set(
                    thumbs
                        .iter()
                        .find(|(thumb, _)| thumb.grab.contains(&pointer))
                        .map(|(thumb, _)| thumb.across),
                );
                let (down, grabbed) = (state.clone(), place.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                        return;
                    }
                    for (thumb, hitbox) in &thumbs {
                        if hitbox.is_hovered(window) {
                            down.read(cx).held.set(Some((*thumb, event.position, grabbed.offset())));
                            grabbed.drag(true);
                            cx.stop_propagation();
                            window.refresh();
                        }
                    }
                });
                let (moved, dragged) = (state.clone(), place.clone());
                let reach = sizes.thick + sizes.edge * 2.0;
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let kept = moved.read(cx);
                    let Some((thumb, from, start)) = kept.held.get() else {
                        // Firmer under the pointer: draw again when that changes.
                        let over = [false, true].into_iter().find(|across| {
                            let view = dragged.view();
                            let near = if *across { view.bottom() - event.position.y } else { view.right() - event.position.x };
                            view.contains(&event.position) && near < reach
                        });
                        if over != kept.over.get() {
                            kept.over.set(over);
                            window.refresh();
                        }
                        return;
                    };
                    if event.pressed_button != Some(MouseButton::Left) {
                        kept.held.set(None);
                        dragged.drag(false);
                        window.refresh();
                        return;
                    }
                    let by = event.position - from;
                    let mut to = start;
                    let more = dragged.more();
                    if thumb.across {
                        to.x = (start.x - by.x * thumb.ratio).clamp(-more.x, px(0.0)); // theme-exempt: an offset
                    } else {
                        to.y = (start.y - by.y * thumb.ratio).clamp(-more.y, px(0.0)); // theme-exempt: an offset
                    }
                    dragged.set(to);
                    window.refresh();
                });
                let (up, let_go) = (state.clone(), place.clone());
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && up.read(cx).held.take().is_some() {
                        let_go.drag(false);
                        window.refresh();
                    }
                });
            },
        )
        .absolute()
        .size_full()
        .top_0()
        .left_0()
    }
}

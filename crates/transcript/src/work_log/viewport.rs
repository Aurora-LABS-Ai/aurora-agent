//! A scrolling box whose rows' position has one owner, `follow::Scroll`. The
//! rows are laid out, the box's height and their offset are decided, and they
//! are drawn there, all in the same frame: nothing is corrected afterwards.
//!
//! Used for a card's body and for an opened result, so both follow one wheel
//! rule: the innermost box that can still move takes it, at either end it goes
//! on outward.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use aurora_theme as theme;
use gpui_kit::*;

use super::follow::{self, Frame, Scroll};

pub(crate) struct Child {
    /// The step's id: how an opened one is found to be kept in view.
    pub id: String,
    pub element: AnyElement,
}

/// A card opening or closing, from what was on screen when it was clicked.
#[derive(Clone, Copy)]
pub(crate) struct Fold {
    pub height: f32,
    pub offset: f32,
    /// How far along it is, eased.
    pub along: f32,
}

pub(crate) type TakeOver = Rc<dyn Fn(&mut Window, &mut App)>;

/// Inside the row that opened a result: notes where the row was drawn, so the
/// page is moved by its real place, whatever stands between it and the result.
pub(crate) fn note_row(scroll: &Rc<RefCell<Scroll>>) -> impl IntoElement {
    let scroll = scroll.clone();
    canvas(
        move |bounds, _, _| scroll.borrow_mut().row = f32::from(bounds.origin.y),
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(crate) struct Viewport {
    /// The card's rows, then whatever is written under the card while it runs:
    /// one stack, so a line stays where it is when the card takes it.
    pub children: Vec<Child>,
    /// How many of the children are the card's own.
    pub own: usize,
    /// The hairline down the right of the card's own rows.
    pub line: Hsla,
    /// The same line down the left, where no spine stands.
    pub both_sides: bool,
    pub scroll: Rc<RefCell<Scroll>>,
    /// The box's width; its rows get it less the padding and the gutter.
    pub width: Pixels,
    pub limit: Pixels,
    pub padding: Edges<Pixels>,
    pub gap: Pixels,
    /// The reader may scroll it. A closed running card's window may not.
    pub wheel: bool,
    /// The one height change under way.
    pub fold: Option<Fold>,
    /// It is folding away.
    pub closed: bool,
    /// The colour its cut-off edges fade into.
    pub backdrop: Hsla,
    /// Called when the reader scrolls it: the chat stops following.
    pub take_over: Option<TakeOver>,
}

pub(crate) struct Laid {
    frame: Frame,
    /// Top of each child from the top of the rows.
    tops: Vec<Pixels>,
    content: f32,
    /// Where the card's own rows end, from the top of the rows.
    own_end: Pixels,
}

impl Viewport {
    /// Dragging the thumb, and scrolling when a selection is dragged past an
    /// edge.
    fn listen_for_drags(
        &self,
        bounds: Bounds<Pixels>,
        laid: &Laid,
        hitbox: &Hitbox,
        window: &mut Window,
    ) {
        let frame = laid.frame;
        let content = laid.content;
        let thumb = (frame.height * frame.height / content.max(1.0)).max(theme::THUMB_MIN);
        let travel = (frame.height - thumb).max(1.0);
        let reach = content - frame.height;
        let top = bounds.origin.y;
        let gutter = bounds.right() - self.padding.right;

        let scroll = self.scroll.clone();
        let take_over = self.take_over.clone();
        let hovered = hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !hovered.is_hovered(window)
            {
                return;
            }
            let mut scroll = scroll.borrow_mut();
            if reach > 1.0 && event.position.x >= gutter {
                let at = travel * (scroll.offset() / reach).clamp(0.0, 1.0);
                let down = f32::from(event.position.y - top);
                // Pressed beside the thumb: it comes to the pointer.
                let grab = if down >= at && down <= at + thumb {
                    down - at
                } else {
                    thumb / 2.0
                };
                scroll.grab = Some(grab);
                scroll.jump((down - grab) / travel * reach, window.scale_factor());
                drop(scroll);
                cx.stop_propagation();
                if let Some(take_over) = &take_over {
                    take_over(window, cx);
                }
                window.refresh();
            } else {
                scroll.selecting = true;
            }
        });

        let scroll = self.scroll.clone();
        let take_over = self.take_over.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || event.pressed_button != Some(MouseButton::Left) {
                return;
            }
            let mut scroll = scroll.borrow_mut();
            if let Some(grab) = scroll.grab {
                let down = f32::from(event.position.y - top);
                scroll.jump((down - grab) / travel * reach, window.scale_factor());
                window.refresh();
            } else if scroll.selecting && reach > 1.0 {
                let above = f32::from(top - event.position.y).max(0.0);
                let below = f32::from(event.position.y - bounds.bottom()).max(0.0);
                scroll.edge = ((below - above) / 4.0).clamp(-24.0, 24.0);
                if scroll.edge != 0.0 {
                    scroll.set_following(false, window.scale_factor());
                    drop(scroll);
                    if let Some(take_over) = &take_over {
                        take_over(window, cx);
                    }
                    window.refresh();
                }
            }
        });

        let scroll = self.scroll.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| {
            let mut scroll = scroll.borrow_mut();
            scroll.grab = None;
            scroll.selecting = false;
            scroll.edge = 0.0;
        });
    }
}

impl Element for Viewport {
    type RequestLayoutState = Laid;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Laid) {
        let inner = self.width - self.padding.left - self.padding.right;
        let room = size(AvailableSpace::Definite(inner), AvailableSpace::MinContent);
        let mut tops = Vec::with_capacity(self.children.len());
        let mut at = self.padding.top;
        let mut scroll = self.scroll.borrow_mut();
        let mut own_end = px(0.0);
        let now = Instant::now();
        let opened = scroll.revealing(now).map(str::to_string);
        let mut opened_at = None;
        for (number, child) in self.children.iter_mut().enumerate() {
            let height = child.element.layout_as_root(room, window, cx).height;
            if number > 0 {
                at += self.gap;
            }
            tops.push(at);
            if opened.as_ref() == Some(&child.id) {
                opened_at = Some((f32::from(at), f32::from(at + height)));
            }
            at += height;
            if number + 1 == self.own {
                own_end = at;
            }
        }
        if self.own == self.children.len() {
            own_end = at + self.padding.bottom;
        }
        let content = f32::from(at + self.padding.bottom);
        scroll.below = if self.own < self.children.len() {
            content - f32::from(own_end)
        } else {
            0.0
        };
        if let Some((top, bottom)) = opened_at {
            scroll.keep_in_view(top, bottom, content, f32::from(self.limit));
        }
        let mut frame = scroll.frame(
            content,
            f32::from(self.limit),
            !theme::get(cx).reduce_motion && self.fold.is_none(),
            window.scale_factor(),
            now,
        );
        if let Some(fold) = self.fold {
            // Height and rows move together from where they are to where they
            // end, so nothing hops as it starts.
            let scale = window.scale_factor();
            let between = |from: f32, to: f32| {
                follow::to_device_pixels(from + (to - from) * fold.along, scale)
            };
            let height = if self.closed { 0.0 } else { frame.height };
            // A card folding away keeps its rows where they are.
            let offset = if self.closed { fold.offset } else { frame.offset };
            frame.height = between(fold.height, height);
            frame.offset = between(fold.offset, offset);
        }
        scroll.drawn = frame.height;
        scroll.drawn_offset = frame.offset;
        drop(scroll);
        if frame.moving {
            window.request_animation_frame();
        }
        let mut style = Style::default();
        style.size.width = self.width.into();
        style.size.height = px(frame.height).into();
        style.flex_shrink = 0.0;
        let id = window.request_layout(style, [], cx);
        (
            id,
            Laid {
                frame,
                tops,
                content,
                own_end,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        {
            let mut scroll = self.scroll.borrow_mut();
            scroll.top = f32::from(bounds.origin.y);
            scroll.bottom = f32::from(bounds.bottom());
        }
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let origin = point(
            bounds.origin.x + self.padding.left,
            bounds.origin.y - px(laid.frame.offset),
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (child, top) in self.children.iter_mut().zip(&laid.tops) {
                child
                    .element
                    .prepaint_at(point(origin.x, origin.y + *top), window, cx);
            }
        });
        hitbox
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Registered before the rows paint, so a box inside them hears the
        // wheel first.
        if self.wheel {
            let scroll = self.scroll.clone();
            let hitbox = hitbox.clone();
            let take_over = self.take_over.clone();
            let line = window.line_height();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.modifiers.control
                    || !hitbox.should_handle_scroll(window)
                {
                    return;
                }
                let delta = event.delta.pixel_delta(line);
                // A sideways gesture belongs to the code under the pointer.
                if delta.x.abs() > delta.y.abs() {
                    return;
                }
                let used = scroll
                    .borrow_mut()
                    .wheel(-f32::from(delta.y), window.scale_factor());
                if used {
                    cx.stop_propagation();
                    if let Some(take_over) = &take_over {
                        take_over(window, cx);
                    }
                    window.refresh();
                }
            });
        }
        if self.wheel {
            self.listen_for_drags(bounds, laid, hitbox, window);
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for child in &mut self.children {
                child.element.paint(window, cx);
            }
            let frame = laid.frame;
            // Today's line down the right side of the card's own rows, fading
            // out at both ends. The left one is the spine's.
            let end = (laid.own_end - px(frame.offset)).clamp(px(0.0), bounds.size.height);
            let part = end * 0.18;
            let right = bounds.right() - theme::stroke::HAIRLINE;
            let left = self.both_sides.then_some(bounds.origin.x);
            let none = self.line.opacity(0.0);
            let shade = |angle: f32| {
                linear_gradient(
                    angle,
                    linear_color_stop(none, 0.0),
                    linear_color_stop(self.line, 1.0),
                )
            };
            for x in std::iter::once(right).chain(left) {
                let strip = |from: Pixels, height: Pixels| {
                    Bounds::new(
                        point(x, bounds.origin.y + from),
                        size(theme::stroke::HAIRLINE, height),
                    )
                };
                window.paint_quad(fill(strip(px(0.0), part), shade(180.0)));
                window.paint_quad(fill(strip(part, end - part * 2.0), self.line));
                window.paint_quad(fill(strip(end - part, part), shade(0.0)));
            }
            // While it folds the edge is only a cut: a fade would wash out the
            // row it passes.
            let fade = if self.fold.is_some() {
                px(0.0)
            } else {
                theme::EDGE_FADE.min(bounds.size.height)
            };
            let clear = self.backdrop.opacity(0.0);
            if frame.offset > 1.0 {
                let top = Bounds::new(bounds.origin, size(bounds.size.width, fade));
                window.paint_quad(fill(
                    top,
                    linear_gradient(
                        180.0,
                        linear_color_stop(self.backdrop, 0.0),
                        linear_color_stop(clear, 1.0),
                    ),
                ));
            }
            // Never over the line being written under the card.
            let writing = {
                let scroll = self.scroll.borrow();
                scroll.below > 0.0 && scroll.is_following()
            };
            if !writing && laid.content - frame.offset - frame.height > 1.0 {
                let bottom = Bounds::new(
                    point(bounds.origin.x, bounds.bottom() - fade),
                    size(bounds.size.width, fade),
                );
                window.paint_quad(fill(
                    bottom,
                    linear_gradient(
                        0.0,
                        linear_color_stop(self.backdrop, 0.0),
                        linear_color_stop(clear, 1.0),
                    ),
                ));
            }
        });
        // A hairline thumb in the reserved gutter, so nothing re-wraps.
        let frame = laid.frame;
        if self.wheel && self.fold.is_none() && laid.content > frame.height + 1.0 && frame.height > 0.0
        {
            let t = theme::get(cx);
            let thumb = (frame.height * frame.height / laid.content).max(theme::THUMB_MIN);
            let travel = frame.height - thumb;
            let at = travel * (frame.offset / (laid.content - frame.height)).clamp(0.0, 1.0);
            let width = t.space.half;
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(bounds.right() - width * 2.0, bounds.origin.y + px(at)),
                        size(width, px(thumb)),
                    ),
                    t.color.scroll_thumb_hover,
                )
                .corner_radii(t.radius.pill),
            );
        }
    }
}

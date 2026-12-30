//! The floating card of a chip: hovering peeks, clicking pins it open until a
//! second click, a click elsewhere or Escape.
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) struct Popup {
    pinned: bool,
    peek: bool,
    over_chip: bool,
    over_card: bool,
    /// Open by itself for a moment, after the agent changed what it shows.
    flash: Option<Task<()>>,
    grace: Option<Task<()>>,
    focus: FocusHandle,
}

pub(super) trait HasPopup: 'static + Sized {
    fn popup(&mut self) -> &mut Popup;
    /// The card opened or closed.
    fn shown(&mut self, _cx: &mut Context<Self>) {}
}

impl Popup {
    pub fn new(cx: &mut App) -> Self {
        Self {
            pinned: false,
            peek: false,
            over_chip: false,
            over_card: false,
            flash: None,
            grace: None,
            focus: cx.focus_handle(),
        }
    }

    pub fn open(&self) -> bool {
        self.pinned || self.peek || self.flash.is_some()
    }

    pub fn close(&mut self) {
        self.pinned = false;
        self.peek = false;
        self.flash = None;
        self.grace = None;
    }

    pub fn pin(&mut self) {
        self.pinned = true;
    }

    pub fn flash<T: HasPopup>(&mut self, cx: &mut Context<T>) {
        self.flash = Some(cx.spawn(async move |this, cx| {
            // Long enough to read five items. A hover or a pin outlives it.
            cx.background_executor().timer(theme::motion::REVEAL).await;
            let _ = this.update(cx, |this, cx| {
                this.popup().flash = None;
                this.shown(cx);
                cx.notify();
            });
        }));
    }

    fn hover<T: HasPopup>(this: &mut T, chip: bool, over: bool, peeks: bool, cx: &mut Context<T>) {
        let popup = this.popup();
        if chip {
            popup.over_chip = over;
        } else {
            popup.over_card = over;
        }
        if over {
            popup.grace = None;
            if peeks {
                popup.peek = true;
            }
        } else if popup.peek {
            // The pointer crosses a gap between chip and card: wait for it.
            popup.grace = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(theme::motion::BASE).await;
                let _ = this.update(cx, |this, cx| {
                    let popup = this.popup();
                    if !popup.over_chip && !popup.over_card {
                        popup.peek = false;
                    }
                    this.shown(cx);
                    cx.notify();
                });
            }));
        }
        this.shown(cx);
        cx.notify();
    }
}

/// `chip` with `card` above or below it while open. `above` for a chip at the
/// bottom of the window.
pub(super) fn popup<T: HasPopup>(
    this: &mut T,
    id: &'static str,
    chip: gpui_kit::component::button::Button,
    tip: impl Into<SharedString>,
    card: impl FnOnce(&mut T, &mut Context<T>) -> AnyElement,
    above: bool,
    peeks: bool,
    cx: &mut Context<T>,
) -> AnyElement {
    let t = theme::get(cx);
    let (gap, popover, border, radius, shadow) = (
        t.space.s2,
        t.color.popover,
        t.color.border,
        t.radius.lg,
        t.shadow.control.clone(),
    );
    let open = this.popup().open();
    let focus = this.popup().focus.clone();
    // Over an open card the tooltip would sit on its title.
    let tip: SharedString = tip.into();
    let chip = if open { chip } else { chip.tooltip(tip) };
    let chip = chip.on_click(cx.listener(|this, _, window, cx| {
        let popup = this.popup();
        if popup.pinned {
            popup.close();
        } else {
            popup.pinned = true;
            popup.focus.focus(window, cx);
        }
        this.shown(cx);
        cx.notify();
    }));
    let card = open.then(|| {
        let body = card(this, cx);
        div()
            .id((id, 1usize))
            .debug_selector(move || format!("{id}-card"))
            .occlude()
            .track_focus(&focus)
            .flex()
            .flex_col()
            .w(theme::RAIL_MAX_WIDTH)
            .max_h(theme::BLOCK_MAX_HEIGHT)
            .bg(popover)
            .border(theme::stroke::HAIRLINE)
            .border_color(border)
            .rounded(radius)
            .shadow(shadow)
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                Popup::hover(this, false, *over, false, cx)
            }))
            .child(body)
    });
    // Outside press, leaving the window, Escape and another card all close it.
    let weak = cx.weak_entity();
    let card = card.map(|card| {
        ui::floating(id, move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.popup().close();
                this.shown(cx);
                cx.notify();
            });
        })
        .child(card)
    });
    div()
        .relative()
        .flex_none()
        .child(
            div()
                .id((id, 0usize))
                .debug_selector(move || id.to_string())
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    Popup::hover(this, true, *over, peeks, cx)
                }))
                .child(ui::floating_part(id, chip)),
        )
        .when_some(card, |root, card| {
            let holder = div().absolute().right_0();
            let holder = if above {
                holder.top_0().mt(-gap)
            } else {
                holder.bottom_0().mb(-gap)
            };
            let corner = if above {
                Anchor::BottomRight
            } else {
                Anchor::TopRight
            };
            root.child(holder.child(
                deferred(anchored().anchor(corner).snap_to_window().child(card)).with_priority(1),
            ))
        })
        .into_any_element()
}

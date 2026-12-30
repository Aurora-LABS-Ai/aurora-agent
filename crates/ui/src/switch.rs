//! The on / off switch. One on-colour (the accent); what it means is written
//! beside it, never carried by the colour.

use aurora_theme as theme;
use gpui_kit::base::motion::{transition, Transition};
use gpui_kit::base::Switch;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

type Change = Box<dyn Fn(bool, &mut Window, &mut App) + 'static>;

/// `switch("auto", on).label("Auto-approve").on_change(|on, _, cx| ..)`
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    on: bool,
    disabled: bool,
    label: SharedString,
    change: Option<Change>,
}

/// `label` names the switch for screen readers; show the words beside it in
/// the row.
pub fn switch(id: impl Into<ElementId>, on: bool, label: impl Into<SharedString>) -> Toggle {
    Toggle {
        id: id.into(),
        on,
        disabled: false,
        label: label.into(),
        change: None,
    }
}

impl Toggle {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, change: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.change = Some(Box::new(change));
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::get(cx);
        let color = t.color;
        let knob_color = match (self.on, t.appearance.is_dark()) {
            (true, _) => color.on_accent,
            (false, true) => color.text,
            // Ink on a pale track weighs more than a switch that is on.
            (false, false) => color.popover,
        };
        let inset = t.space.half;
        let height = t.control.xs.height;
        let knob = height - inset * 2.0;
        let width = knob * 2.0 + inset * 2.0;
        let full = theme::duration(cx, theme::motion::BASE);
        let at = transition(
            (self.id.clone(), "knob"),
            if self.on { knob } else { px(0.0) },
            Transition::new(full).ease(|t| theme::motion::SPRING.at(t)),
            window,
            cx,
        );
        let change = self.change;

        Switch::new(self.id)
            .checked(self.on)
            .disabled(self.disabled)
            .accessibility_label(self.label)
            .relative()
            .flex_none()
            .w(width)
            .h(height)
            .rounded(t_radius_pill(cx))
            .bg(if self.on { color.accent } else { color.field_on })
            .border(theme::stroke::HAIRLINE)
            .border_color(color.transparent)
            .focus_visible(move |s| s.border_color(color.focus))
            .when(self.disabled, |s| {
                s.opacity(theme::opacity::DIM).cursor_not_allowed()
            })
            .when_some(change.filter(|_| !self.disabled), |s, change| {
                s.cursor_pointer()
                    .on_change(move |next, _, window, cx| change(next, window, cx))
            })
            .child(
                div()
                    .absolute()
                    // The 1px border is inside the box, so the knob is inset by
                    // one less.
                    .top(inset - theme::stroke::HAIRLINE)
                    .left(inset - theme::stroke::HAIRLINE + at)
                    .size(knob)
                    .rounded(t_radius_pill(cx))
                    .bg(knob_color)
                    .shadow(theme::get(cx).shadow.thumb.clone()),
            )
    }
}

fn t_radius_pill(cx: &App) -> Pixels {
    theme::get(cx).radius.pill
}

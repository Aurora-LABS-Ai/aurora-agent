//! The one slider: the Kit's behaviour (drag, click on the track, arrow keys,
//! screen reader) with Aurora's track and thumb, and the value written beside
//! it. Not the Kit's styled slider, which rings the thumb.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::base::{Slider, SliderIndicator, SliderThumb, SliderTrack};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};

/// `slider(&state, "Corners", "1.5×")`. The state is
/// `cx.new(|_| SliderState::new().min(0.0).max(2.0).step(0.1).default_value(1.0))`;
/// subscribe to [`SliderEvent`].
#[derive(IntoElement)]
pub struct ValueSlider {
    state: Entity<SliderState>,
    label: SharedString,
    value: SharedString,
    disabled: bool,
}

pub fn slider(
    state: &Entity<SliderState>,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> ValueSlider {
    ValueSlider {
        state: state.clone(),
        label: label.into(),
        value: value.into(),
        disabled: false,
    }
}

impl ValueSlider {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for ValueSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state(
                ("slider-focus", self.state.entity_id()),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let keyboard = focus.is_focused(window) && window.last_input_was_keyboard();
        let t = theme::get(cx);
        let color = t.color;
        let disabled = self.disabled;
        let filled = self.state.read(cx).percentage().end;
        let thumb = theme::icon::LG;
        let line = t.space.s1;

        let knob = SliderThumb::new(&self.state)
            .disabled(disabled)
            .absolute()
            .top((line - thumb) / 2.0)
            .left(relative(filled))
            .ml(thumb / -2.0)
            .size(thumb)
            .rounded(t.radius.pill)
            .bg(color.on_accent)
            .border(theme::stroke::THICK)
            .border_color(if keyboard { color.solid } else { color.accent })
            .shadow(t.shadow.thumb.clone());

        let track = SliderTrack::new(&self.state)
            .disabled(disabled)
            .flex()
            .items_center()
            .w_full()
            .h(t.control.xs.height)
            .child(
                SliderIndicator::new(&self.state)
                    .relative()
                    .w_full()
                    .h(line)
                    .rounded(t.radius.pill)
                    .bg(color.border_strong)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .h_full()
                            .w(relative(filled))
                            .rounded(t.radius.pill)
                            .bg(color.accent),
                    )
                    .child(knob),
            );

        div()
            .flex()
            .items_center()
            .gap(t.space.s3)
            .when(disabled, |d| d.opacity(theme::opacity::DIM))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .min_w(t.control.xl.height)
                    .text_role(Role::Quiet, cx)
                    .text_color(color.text_muted)
                    .child(self.value),
            )
            .child(
                // A press gives the slider the arrow keys, as a range input does.
                div()
                    .w(theme::MENU_WIDTH)
                    .when(!disabled, |d| {
                        let focus = focus.clone();
                        d.capture_any_mouse_down(move |_, window, cx| focus.focus(window, cx))
                    })
                    .child(
                    Slider::new(&self.state)
                        .disabled(disabled)
                        .accessibility_label(self.label)
                        .when(!disabled, |s| {
                            s.track_focus(&focus.clone().tab_index(0).tab_stop(true))
                        })
                        .flex()
                        .w_full()
                        .items_center()
                        .child(track),
                    ),
            )
    }
}

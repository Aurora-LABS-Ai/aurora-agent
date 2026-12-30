//! The small arrow of something that opens: it points right, and turns down as
//! it opens. Turned around half way it goes back from where it is.

use aurora_theme as theme;
use gpui_kit::base::motion::{transition, Transition};
use gpui_kit::*;

use crate::{icon, Name};

/// `ui::chevron("files", open).size(..).text_color(..)`. `id` names what it
/// belongs to, one arrow each.
#[derive(IntoElement)]
pub struct Chevron {
    id: ElementId,
    open: bool,
    size: Pixels,
    color: Option<Hsla>,
}

pub fn chevron(id: impl Into<ElementId>, open: bool) -> Chevron {
    Chevron { id: id.into(), open, size: theme::icon::SM, color: None }
}

impl Chevron {
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    /// The text's colour without it.
    pub fn text_color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Chevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let turn = transition(
            (self.id, "turn"),
            if self.open { 1.0_f32 } else { 0.0 },
            Transition::new(theme::duration(cx, theme::motion::BASE)).ease(|t| theme::motion::OUT.at(t)),
            window,
            cx,
        );
        let arrow = icon(Name::ChevronRight)
            .size(self.size)
            .flex_none()
            .rotate(radians(turn * std::f32::consts::FRAC_PI_2));
        match self.color {
            Some(color) => arrow.text_color(color),
            None => arrow,
        }
    }
}

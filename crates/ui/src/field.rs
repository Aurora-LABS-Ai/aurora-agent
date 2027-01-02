//! Text, password, number, search and many-line fields: the Kit's editing
//! (selection, undo, IME, context menu) in a flat, quiet fill. With the
//! theme's outlines off there is no line and focus steps the fill; with them
//! on, one thin line, the same at rest and focused. Never a ring or shadow.
//!
//! A field's text lives in a state entity the view keeps:
//!
//! ```ignore
//! let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
//! cx.subscribe(&name, |this, name, e: &InputEvent, cx| { .. });
//! ui::field(&name)                       // text
//! ui::password(&key)                     // state made with `.masked(true)`
//! ui::search(&query)                     // magnifier and a clear button
//! ui::number(&n)                         // state made with `.min(..).max(..).step(..)`
//! ui::text_area(&notes)                  // a `TextareaState`
//! ```

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::component::input::{Input, NumberInput, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{icon, Name};

pub use gpui_kit::component::input::{InputEvent, InputState, TextareaState};

enum Kind {
    Text(Entity<InputState>),
    Password(Entity<InputState>),
    Search(Entity<InputState>),
    Number(Entity<InputState>),
    Area(Entity<TextareaState>),
}

#[derive(IntoElement)]
pub struct Field {
    kind: Kind,
    width: Option<Pixels>,
    full: bool,
    disabled: bool,
    invalid: bool,
    reveal: bool,
    bare: bool,
}

fn new(kind: Kind) -> Field {
    Field {
        kind,
        width: None,
        full: false,
        disabled: false,
        invalid: false,
        reveal: false,
        bare: false,
    }
}

pub fn field(state: &Entity<InputState>) -> Field {
    new(Kind::Text(state.clone()))
}

/// The value is hidden while the state is masked. Nothing here ever shows it
/// unless [`Field::revealable`] is asked for.
pub fn password(state: &Entity<InputState>) -> Field {
    new(Kind::Password(state.clone()))
}

pub fn search(state: &Entity<InputState>) -> Field {
    new(Kind::Search(state.clone()))
}

pub fn number(state: &Entity<InputState>) -> Field {
    new(Kind::Number(state.clone()))
}

pub fn text_area(state: &Entity<TextareaState>) -> Field {
    new(Kind::Area(state.clone()))
}

impl Field {
    /// As wide as what holds it.
    pub fn full(mut self) -> Self {
        self.full = true;
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A red edge. Say what is wrong under it with [`crate::inline_error`].
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// The words alone, as wide as their place and in its text: what holds the
    /// field is its box. For a [`text_area`] that stands where plain words did.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// A password with an eye button that shows what is typed.
    pub fn revealable(mut self) -> Self {
        self.reveal = true;
        self
    }
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = match &self.kind {
            Kind::Text(s) | Kind::Password(s) | Kind::Search(s) | Kind::Number(s) => {
                s.focus_handle(cx).contains_focused(window, cx)
            }
            Kind::Area(s) => s.focus_handle(cx).contains_focused(window, cx),
        };
        let t = theme::get(cx);
        let color = t.color;
        let area = matches!(self.kind, Kind::Area(_));
        // Focus changes no line: the caret shows where you are, and with
        // outlines off the fill steps once.
        let line = if self.invalid {
            color.removed
        } else {
            color.input_line
        };
        let disabled = self.disabled;

        let inner = match &self.kind {
            Kind::Text(s) => Input::new(s)
                .appearance(false)
                .disabled(disabled)
                .into_any_element(),
            Kind::Password(s) => {
                let input = Input::new(s).appearance(false).disabled(disabled);
                if self.reveal {
                    input.mask_toggle().into_any_element()
                } else {
                    input.into_any_element()
                }
            }
            Kind::Search(s) => Input::new(s)
                .appearance(false)
                .cleanable(true)
                .prefix(
                    icon(Name::Search)
                        .size(theme::icon::LG)
                        .text_color(color.text_subtle),
                )
                .disabled(disabled)
                .into_any_element(),
            Kind::Number(s) => NumberInput::new(s).appearance(false).into_any_element(),
            Kind::Area(s) => Textarea::new(s)
                .appearance(false)
                .disabled(disabled)
                .into_any_element(),
        };

        if self.bare {
            // The Kit's editor keeps its own room beside the words, whatever its
            // style says: taken back, they start where plain words do.
            let room = gpui_kit::component::Size::Medium.input_px();
            return div().w_full().child(div().mx(-room).child(inner));
        }
        let search = matches!(self.kind, Kind::Search(_));

        div()
            // So a test can measure the box that is drawn, not what holds it.
            .when(search, |d| d.debug_selector(|| "ui-search".to_string()))
            .flex()
            .items_center()
            .when(!area, |d| d.h(t.control.lg.height))
            .when(area, |d| d.py(t.space.s1))
            .w(self.width.unwrap_or(theme::MENU_WIDTH))
            .when(self.full, |d| d.w_full())
            .max_w_full()
            .rounded(t.control.md.radius)
            .border(theme::stroke::HAIRLINE)
            .border_color(line)
            // The same fill as at rest while outlines show its edge.
            .bg(if focused { color.field_focus } else { color.field })
            .text_role(Role::Name, cx)
            .text_color(color.text)
            .when(disabled, |d| {
                d.opacity(theme::opacity::DIM).cursor_not_allowed()
            })
            .child(div().flex_1().min_w_0().child(inner))
    }
}

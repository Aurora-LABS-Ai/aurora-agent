//! Tick box and radio buttons.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::base::{Checkbox, Radio, RadioGroup};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{icon, Name};

type Change = Box<dyn Fn(bool, &mut Window, &mut App) + 'static>;
type Pick = std::rc::Rc<dyn Fn(SharedString, &mut Window, &mut App) + 'static>;

/// `tick_box("remember", on, "Remember my choice").on_change(..)`
#[derive(IntoElement)]
pub struct TickBox {
    id: ElementId,
    on: bool,
    disabled: bool,
    row: bool,
    label: SharedString,
    change: Option<Change>,
}

pub fn tick_box(id: impl Into<ElementId>, on: bool, label: impl Into<SharedString>) -> TickBox {
    TickBox {
        id: id.into(),
        on,
        disabled: false,
        row: false,
        label: label.into(),
        change: None,
    }
}

impl TickBox {
    /// A whole row to click: as wide as what holds it, with a hover fill, the
    /// box beside the first line of a label that may wrap.
    pub fn row(mut self) -> Self {
        self.row = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, change: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.change = Some(Box::new(change));
        self
    }
}

impl RenderOnce for TickBox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::get(cx);
        let color = t.color;
        let change = self.change;
        let mark = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(theme::icon::LG)
            .rounded(t.radius.xs)
            .border(theme::stroke::HAIRLINE)
            .border_color(if self.on {
                color.accent
            } else {
                color.outline_strong
            })
            .bg(if self.on { color.accent } else { color.field })
            .when(self.on, |m| {
                m.text_color(color.on_accent)
                    .child(icon(Name::CheckBold).size(theme::icon::SM))
            });

        let row = self.row;
        let (hover, press) = (color.hover, color.press);

        Checkbox::new(self.id)
            .checked(self.on)
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .flex()
            .items_center()
            .gap(t.space.s2)
            .py(t.space.half)
            .rounded(t.radius.sm)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.transparent)
            .focus_visible(move |s| s.border_color(color.focus))
            .text_role(Role::Name, cx)
            .text_color(color.text)
            .when(self.disabled, |s| {
                s.opacity(theme::opacity::DIM).cursor_not_allowed()
            })
            .when_some(change.filter(|_| !self.disabled), |s, change| {
                s.cursor_pointer()
                    .on_change(move |next, _, window, cx| {
                        change(next == gpui_kit::base::CheckboxState::Checked, window, cx)
                    })
            })
            .when(row, |s| {
                s.w_full()
                    .items_start()
                    .gap(t.space.s2h)
                    .px(t.space.s2)
                    .py(t.space.s1h)
                    .line_height(relative(theme::LINE_TABLE))
                    .when(!self.disabled, |s| {
                        s.hover(move |h| h.bg(hover)).active(move |a| a.bg(press))
                    })
            })
            .child(div().when(row, |d| d.mt(t.space.half / 2.0)).child(mark))
            .child(div().when(row, |d| d.flex_1().min_w_0()).child(self.label))
    }
}

/// One of several, listed downward. Arrow keys move and choose.
#[derive(IntoElement)]
pub struct Radios {
    id: ElementId,
    options: Vec<(SharedString, SharedString)>,
    chosen: SharedString,
    disabled: bool,
    pick: Option<Pick>,
}

/// `radios("when", [("always", "Always"), ("never", "Never")], "always")`
pub fn radios<V: Into<SharedString>, L: Into<SharedString>>(
    id: impl Into<ElementId>,
    options: impl IntoIterator<Item = (V, L)>,
    chosen: impl Into<SharedString>,
) -> Radios {
    Radios {
        id: id.into(),
        options: options
            .into_iter()
            .map(|(v, l)| (v.into(), l.into()))
            .collect(),
        chosen: chosen.into(),
        disabled: false,
        pick: None,
    }
}

impl Radios {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(
        mut self,
        pick: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.pick = Some(std::rc::Rc::new(pick));
        self
    }
}

impl RenderOnce for Radios {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::get(cx);
        let color = t.color;
        let count = self.options.len();
        let disabled = self.disabled;
        let base = self.id.clone();

        let rows = self.options.into_iter().enumerate().map(|(at, (value, label))| {
            let on = value == self.chosen;
            let pick = self.pick.clone();
            let dot = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(theme::icon::LG)
                .rounded(t.radius.pill)
                .border(theme::stroke::HAIRLINE)
                .border_color(if on { color.accent } else { color.outline_strong })
                .bg(color.field)
                .when(on, |d| {
                    d.child(
                        div()
                            .size(theme::icon::LG / 2.0)
                            .rounded(t.radius.pill)
                            .bg(color.accent),
                    )
                });
            Radio::new((base.clone(), SharedString::from(at.to_string())))
                .checked(on)
                .disabled(disabled)
                .set_position(at + 1, count)
                .accessibility_label(label.clone())
                .flex()
                .items_center()
                .gap(t.space.s2)
                .py(t.space.half)
                .rounded(t.radius.sm)
                .border(theme::stroke::HAIRLINE)
                .border_color(color.transparent)
                .focus_visible(move |s| s.border_color(color.focus))
                .text_role(Role::Name, cx)
                .text_color(color.text)
                .when(disabled, |s| {
                    s.opacity(theme::opacity::DIM).cursor_not_allowed()
                })
                .when_some(pick.filter(|_| !disabled), |s, pick| {
                    s.cursor_pointer()
                        .on_change(move |_, _, window, cx| pick(value.clone(), window, cx))
                })
                .child(dot)
                .child(label)
        });

        RadioGroup::new(self.id)
            .flex()
            .flex_col()
            .items_start()
            .gap(t.space.s1)
            .children(rows.collect::<Vec<_>>())
    }
}

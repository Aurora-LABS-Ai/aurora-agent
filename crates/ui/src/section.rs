//! A settings page's building blocks: a section with a card of rows, a row
//! (name and hint on the left, control on the right), and a plain card.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// A card on its own: content that is not rows.
pub fn card(cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .rounded(t.radius.lg)
        .border(theme::stroke::HAIRLINE)
        .border_color(t.color.card_line)
        .bg(t.color.card)
        .shadow(t.shadow.card.clone())
        .overflow_hidden()
}

/// `section("Typography", cx).description("..").row(row(..)).row(row(..))`
#[derive(IntoElement)]
pub struct Section {
    title: SharedString,
    description: Option<SharedString>,
    badge: Option<AnyElement>,
    rows: Vec<AnyElement>,
}

pub fn section(title: impl Into<SharedString>) -> Section {
    Section {
        title: title.into(),
        description: None,
        badge: None,
        rows: Vec::new(),
    }
}

impl Section {
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn badge(mut self, badge: impl IntoElement) -> Self {
        self.badge = Some(badge.into_any_element());
        self
    }

    pub fn row(mut self, row: impl IntoElement) -> Self {
        self.rows.push(row.into_any_element());
        self
    }

    pub fn rows(mut self, rows: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.rows
            .extend(rows.into_iter().map(IntoElement::into_any_element));
        self
    }
}

impl RenderOnce for Section {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::get(cx);
        let line = t.color.border;
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(t.space.s3)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_role(Role::Group, cx)
                            .text_color(t.color.text)
                            .child(self.title),
                    )
                    .when_some(self.description, |d, text| {
                        d.child(
                            div()
                                .mt(t.space.half)
                                .text_role(Role::Help, cx)
                                .text_color(t.color.text_subtle)
                                .child(text),
                        )
                    }),
            )
            .children(self.badge);
        let rows = self.rows.into_iter().enumerate().map(|(at, row)| {
            div()
                .when(at > 0, |d| {
                    d.border_t(theme::stroke::HAIRLINE).border_color(line)
                })
                .child(row)
        });
        div()
            .flex()
            .flex_col()
            .gap(t.space.s3)
            .child(head)
            .child(card(cx).children(rows))
    }
}

/// `row("Reduce motion").hint("..").control(switch(..))`
#[derive(IntoElement)]
pub struct Row {
    label: SharedString,
    hint: Option<SharedString>,
    control: Option<AnyElement>,
    below: Option<AnyElement>,
    disabled: Option<SharedString>,
    nested: bool,
    stacked: bool,
    one_line: bool,
}

pub fn row(label: impl Into<SharedString>) -> Row {
    Row {
        label: label.into(),
        hint: None,
        control: None,
        below: None,
        disabled: None,
        nested: false,
        stacked: false,
        one_line: false,
    }
}

impl Row {
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    /// Something under the row: an error, a list, a longer control.
    pub fn below(mut self, below: impl IntoElement) -> Self {
        self.below = Some(below.into_any_element());
        self
    }

    /// Locked by something else: the name greys out and the reason is written
    /// under it. Disable the control itself too.
    pub fn disabled(mut self, reason: impl Into<SharedString>) -> Self {
        self.disabled = Some(reason.into());
        self
    }

    /// A detail of the row above, set in one step.
    pub fn nested(mut self, nested: bool) -> Self {
        self.nested = nested;
        self
    }

    /// The name is something a person made up and may be very long: one line
    /// with "…", the whole name on pointing at it.
    pub fn one_line(mut self) -> Self {
        self.one_line = true;
        self
    }

    /// The control goes under the words, for a wide control.
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }
}

impl RenderOnce for Row {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::get(cx);
        let locked = self.disabled.is_some();
        let quiet = |text: SharedString| {
            div()
                .mt(t.space.half)
                .text_role(Role::Help, cx)
                .text_color(t.color.text_subtle)
                .child(text)
        };
        let words = div()
            .flex()
            .flex_col()
            .min_w_0()
            // Less than this and a name breaks mid-word: the control goes
            // under them instead. Not from the spacing scale.
            .flex_basis(theme::MENU_WIDTH * 0.75)
            .flex_grow(1.0)
            .child({
                let name = div()
                    .text_role(Role::Strong, cx)
                    .text_color(if locked {
                        t.color.text_subtle
                    } else {
                        t.color.text
                    });
                if self.one_line {
                    let whole = self.label.clone();
                    name.id(ElementId::Name(self.label.clone()))
                        .min_w_0()
                        .line_height(relative(theme::LINE_CLIP))
                        .truncate()
                        .tooltip(crate::tooltip(whole))
                        .child(self.label)
                        .into_any_element()
                } else {
                    name.child(self.label).into_any_element()
                }
            })
            .children(self.hint.map(quiet))
            .children(self.disabled.map(quiet));
        // 32 between the words and the control.
        let line = div().flex().gap(t.space.s6 + t.space.s2);
        // Stacked, the words are as wide as the row and only as tall as they
        // are: a column would take their basis for a height.
        let (line, words) = if self.stacked {
            (line.flex_col().items_start().gap(t.space.s2), words.flex_auto().flex_none())
        } else {
            (
                line.flex_wrap().gap_y(t.space.s2).items_center().justify_between(),
                words,
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space.s2)
            .py(t.space.s4)
            .px(t.space.s5)
            .when(self.nested, |d| d.pl(t.space.s6 + t.space.s2))
            .child(
                line.child(words).children(
                    self.control
                        .map(|c| div().flex().flex_none().items_center().child(c)),
                ),
            )
            .children(self.below)
    }
}

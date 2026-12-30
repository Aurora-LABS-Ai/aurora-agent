//! The segmented control: a few words side by side, one chosen, with one pill
//! that travels to the choice. Arrow keys move and choose.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::base::motion::{transition, Transition};
use gpui_kit::base::{ElementExt as _, Radio, RadioGroup};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

type Pick = std::rc::Rc<dyn Fn(SharedString, &mut Window, &mut App) + 'static>;

#[derive(Default)]
struct Measured {
    track: Bounds<Pixels>,
    options: Vec<Bounds<Pixels>>,
}

#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    label: SharedString,
    options: Vec<(SharedString, SharedString)>,
    chosen: SharedString,
    disabled: bool,
    pick: Option<Pick>,
    word_colors: Vec<Option<Hsla>>,
}

/// `segmented("mode", "Mode", [("dark", "Dark"), ("light", "Light")], "dark")`
pub fn segmented<V: Into<SharedString>, L: Into<SharedString>>(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    options: impl IntoIterator<Item = (V, L)>,
    chosen: impl Into<SharedString>,
) -> Segmented {
    Segmented {
        id: id.into(),
        label: label.into(),
        options: options
            .into_iter()
            .map(|(v, l)| (v.into(), l.into()))
            .collect(),
        chosen: chosen.into(),
        disabled: false,
        pick: None,
        word_colors: Vec::new(),
    }
}

impl Segmented {
    /// A colour for each option's word, in order; `None` keeps the usual one.
    /// The caller takes them from the theme. The chosen word keeps its hue,
    /// drawn towards the text so it stays readable on the pill.
    pub fn word_colors(mut self, colors: impl IntoIterator<Item = Option<Hsla>>) -> Self {
        self.word_colors = colors.into_iter().collect();
        self
    }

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

/// Redraw on the next frame when a measurement changed: a change made while
/// drawing is otherwise dropped.
fn store(
    measured: &Entity<Measured>,
    window: &mut Window,
    cx: &mut App,
    write: impl FnOnce(&mut Measured) -> bool,
) {
    if measured.update(cx, |m, _| write(m)) {
        let id = measured.entity_id();
        window.on_next_frame(move |_, cx| cx.notify(id));
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let measured =
            window.use_keyed_state((self.id.clone(), "measured"), cx, |_, _| Measured::default());
        let t = theme::get(cx);
        let color = t.color;
        let gap = t.space.half;
        let pad = t.space.half + theme::stroke::HAIRLINE;
        let count = self.options.len();
        let disabled = self.disabled;
        let chosen_at = self.options.iter().position(|(v, _)| *v == self.chosen);
        let inner = t.radius.md - pad;
        let inner = if inner < t.radius.xxs { t.radius.xxs } else { inner };
        let shadow = t.shadow.control.clone();
        let (height, radius, option_pad) = (t.control.sm.height, t.radius.md, t.space.s3);

        // Where the pill goes, relative to the track's inside edge.
        let target = {
            let m = measured.read(cx);
            chosen_at
                .and_then(|at| m.options.get(at))
                .filter(|b| b.size.width > px(0.0))
                .map(|b| (b.origin.x - m.track.origin.x, b.size.width))
        };
        let pill = target.map(|(x, width)| {
            let motion = Transition::new(theme::duration(cx, theme::motion::SLOW))
                .ease(|t| theme::motion::STANDARD.at(t));
            let x = transition(
                (self.id.clone(), "pill-x"),
                x,
                motion.clone(),
                window,
                cx,
            );
            let width = transition((self.id.clone(), "pill-w"), width, motion, window, cx);
            div()
                .absolute()
                .top(t_half(cx))
                .bottom(t_half(cx))
                .left(x - theme::stroke::HAIRLINE)
                .w(width)
                .rounded(inner)
                .bg(color.field_on)
                .shadow(shadow.clone())
        });

        let base = self.id.clone();
        let chosen = self.chosen.clone();
        let pick = self.pick;
        let word_colors = self.word_colors;
        let options = self
            .options
            .into_iter()
            .enumerate()
            .map(|(at, (value, label))| {
                let on = value == chosen;
                let pick = pick.clone();
                let measured = measured.clone();
                let word = word_colors.get(at).copied().flatten();
                Radio::new((base.clone(), SharedString::from(at.to_string())))
                    .checked(on)
                    .disabled(disabled)
                    .set_position(at + 1, count)
                    .accessibility_label(label.clone())
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(height)
                    .px(option_pad)
                    .rounded(inner)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(color.transparent)
                    .focus_visible(move |s| s.border_color(color.focus))
                    .text_role(Role::Strong, cx)
                    .whitespace_nowrap()
                    .text_color(match word {
                        // On the pill the colour alone is too faint (2:1 in
                        // light), so the chosen word takes some of the text.
                        Some(word) if on => color.text.blend(word.opacity(theme::opacity::DIM)),
                        Some(word) => word,
                        None if on => color.text,
                        None => color.text_subtle,
                    })
                    // Hover changes the words only: the pill is the one fill.
                    .when(!disabled && !(on && word.is_some()), |s| {
                        s.hover(move |s| s.text_color(word.unwrap_or(color.text)))
                    })
                    .when_some(pick.filter(|_| !disabled), |s, pick| {
                        s.cursor_pointer()
                            .on_change(move |_, _, window, cx| pick(value.clone(), window, cx))
                    })
                    .child(label)
                    .on_prepaint(move |bounds, window, cx| {
                        store(&measured, window, cx, |m| {
                            if m.options.len() <= at {
                                m.options.resize(at + 1, Bounds::default());
                            }
                            let changed = m.options[at] != bounds;
                            m.options[at] = bounds;
                            changed
                        })
                    })
            })
            .collect::<Vec<_>>();

        let track = measured.clone();
        RadioGroup::new(self.id)
            .axis(Axis::Horizontal)
            .relative()
            .flex()
            .flex_none()
            .gap(gap)
            .p(gap)
            .rounded(radius)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.transparent)
            .bg(color.field)
            .aria_label(self.label)
            .when(disabled, |s| {
                s.opacity(theme::opacity::DIM).cursor_not_allowed()
            })
            .children(pill)
            .children(options)
            .on_prepaint(move |bounds, window, cx| {
                store(&track, window, cx, |m| {
                    let changed = m.track != bounds;
                    m.track = bounds;
                    changed
                })
            })
    }
}

fn t_half(cx: &App) -> Pixels {
    theme::get(cx).space.half
}

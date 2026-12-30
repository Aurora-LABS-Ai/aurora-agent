//! The Look page: the native theme's own settings (`theme::Settings`). Every
//! change shows at once and is saved; each row resets on its own.

use std::path::PathBuf;

use aurora_theme::{self as theme, TextRole as _};
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::*;

use crate::block::Block;
use crate::file_icons::IconChoice;
use crate::tool_icon_choice::ToolIconChoice;
use crate::store::Store;

type Side = theme::Appearance;
type Change = Box<dyn Fn(&mut theme::Settings)>;

#[derive(Clone, Copy, PartialEq)]
enum Channel {
    Background,
    Text,
    Accent,
}

const CHANNELS: [(Channel, &str, &str); 3] = [
    (Channel::Background, "Background", "surface canvas colour"),
    (Channel::Text, "Text", "ink foreground colour"),
    (Channel::Accent, "Accent", "highlight link colour"),
];

#[derive(Clone, Copy, PartialEq)]
enum Measure {
    Contrast,
    UiSize,
    CodeSize,
    ChatSize,
    ChatLine,
    Roundness,
}

const MEASURES: [Measure; 6] = [
    Measure::Contrast,
    Measure::UiSize,
    Measure::CodeSize,
    Measure::ChatSize,
    Measure::ChatLine,
    Measure::Roundness,
];

impl Measure {
    fn range(self) -> (f32, f32, f32) {
        let step = |(low, high): (f32, f32), step| (low, high, step);
        match self {
            Measure::Contrast => (0.0, 100.0, 1.0),
            Measure::UiSize => step(theme::UI_SIZE_LIMITS, 1.0),
            Measure::CodeSize => step(theme::CODE_SIZE_LIMITS, 1.0),
            Measure::ChatSize => step(theme::CHAT_SIZE_LIMITS, 1.0),
            Measure::ChatLine => step(theme::CHAT_LINE_LIMITS, 0.05),
            Measure::Roundness => step(theme::ROUNDNESS_LIMITS, 0.1),
        }
    }

    fn get(self, s: &theme::Settings, side: Side) -> f32 {
        match self {
            Measure::Contrast => choice(s, side).contrast,
            Measure::UiSize => s.ui_size,
            Measure::CodeSize => s.code_size,
            Measure::ChatSize => s.chat_size,
            Measure::ChatLine => s.chat_line,
            Measure::Roundness => s.roundness,
        }
    }

    fn set(self, s: &mut theme::Settings, side: Side, value: f32) {
        match self {
            Measure::Contrast => choice_mut(s, side).contrast = value,
            Measure::UiSize => s.ui_size = value,
            Measure::CodeSize => s.code_size = value,
            Measure::ChatSize => s.chat_size = value,
            Measure::ChatLine => s.chat_line = value,
            Measure::Roundness => s.roundness = value,
        }
    }

    fn shown(self, value: f32) -> String {
        match self {
            Measure::Contrast => format!("{value:.0}"),
            Measure::ChatLine => format!("{value:.2}"),
            Measure::Roundness => format!("{value:.1}×"),
            _ => format!("{value:.0} px"),
        }
    }
}

fn choice(s: &theme::Settings, side: Side) -> theme::ColorChoice {
    if side.is_dark() {
        s.dark
    } else {
        s.light
    }
}

fn choice_mut(s: &mut theme::Settings, side: Side) -> &mut theme::ColorChoice {
    if side.is_dark() {
        &mut s.dark
    } else {
        &mut s.light
    }
}

fn channel(c: theme::ColorChoice, channel: Channel) -> theme::Rgb {
    match channel {
        Channel::Background => c.background,
        Channel::Text => c.text,
        Channel::Accent => c.accent,
    }
}

fn channel_mut(c: &mut theme::ColorChoice, channel: Channel) -> &mut theme::Rgb {
    match channel {
        Channel::Background => &mut c.background,
        Channel::Text => &mut c.text,
        Channel::Accent => &mut c.accent,
    }
}

fn shown(c: theme::Rgb) -> Hsla {
    let part = |v: u8| f32::from(v) / 255.0;
    Rgba {
        r: part(c.r),
        g: part(c.g),
        b: part(c.b),
        a: 1.0,
    }
    .into()
}

fn picked(c: Hsla) -> theme::Rgb {
    let c = Rgba::from(c);
    let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    theme::Rgb {
        r: part(c.r),
        g: part(c.g),
        b: part(c.b),
    }
}

/// Why the theme kept a stock colour instead of the chosen one.
fn refusal(side: Side, asked: theme::ColorChoice, kept: theme::ColorChoice) -> Option<String> {
    let mode = if side.is_dark() { "dark" } else { "light" };
    if asked.background != kept.background {
        Some(format!(
            "That background is not {mode} enough for the {mode} look, so the stock one is used."
        ))
    } else if asked.text != kept.text {
        Some("That text colour would be hard to read on this background, so the stock one is used.".into())
    } else if asked.accent != kept.accent {
        Some("That accent is too close to the background, so the stock one is used.".into())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{refusal, theme, Side};

    #[test]
    fn an_unreadable_colour_is_refused_with_the_reason() {
        let asked = |edit: fn(&mut theme::ColorChoice)| {
            let mut settings = theme::Settings::default();
            edit(&mut settings.dark);
            let kept = settings.limited();
            refusal(Side::Dark, settings.dark, kept.dark)
        };
        assert_eq!(asked(|_| {}), None);
        let white = |c: &mut theme::ColorChoice| c.background = c.text;
        assert!(asked(white).is_some_and(|why| why.contains("not dark enough")));
        let hidden = |c: &mut theme::ColorChoice| c.text = c.background;
        assert!(asked(hidden).is_some_and(|why| why.contains("hard to read")));
        let faint = |c: &mut theme::ColorChoice| c.accent = c.background;
        assert!(asked(faint).is_some_and(|why| why.contains("too close")));
    }
}

pub(crate) struct LookPage {
    /// "File icons", the one row here that is a shared setting.
    pub(crate) icons: IconChoice,
    /// "Tool icons", shared with today's Aurora as well.
    pub(crate) tool_icons: ToolIconChoice,
    /// Where `native-theme.json` is kept. `None`: nothing is saved.
    folder: Option<PathBuf>,
    side: Side,
    pickers: Vec<Entity<ColorPickerState>>,
    sliders: Vec<Entity<ui::SliderState>>,
    ui_font: Entity<ui::SelectState<ui::Choices>>,
    code_font: Entity<ui::SelectState<ui::Choices>>,
    /// Why the last change was not kept or not saved.
    problem: Option<SharedString>,
}

/// Every font on this PC and every font the app registered.
fn fonts(current: &str, cx: &App) -> Vec<ui::Choice> {
    let mut names: Vec<String> = cx
        .text_system()
        .all_font_names()
        .into_iter()
        // "@" is Windows' sideways twin of a font, "." its hidden ones.
        .filter(|n| !n.starts_with('@') && !n.starts_with('.'))
        .collect();
    if !names.iter().any(|n| n == current) {
        names.insert(0, current.to_string());
    }
    names
        .into_iter()
        // ".SystemUIFont" is GPUI's name for "whatever Windows uses".
        .map(|n| {
            let label = if n.starts_with('.') {
                "System font".to_string()
            } else {
                n.clone()
            };
            ui::Choice::new(n, label)
        })
        .collect()
}

impl LookPage {
    pub fn new(folder: Option<PathBuf>, store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tool_icons = ToolIconChoice::new(
            store.clone(),
            |page: &mut Self| &mut page.tool_icons,
            window,
            cx,
        );
        let icons = IconChoice::new(store, |page: &mut Self| &mut page.icons, window, cx);
        let settings = theme::get(cx).settings.clone();
        let side = theme::get(cx).appearance;

        let pickers = CHANNELS
            .iter()
            .map(|(which, ..)| {
                let which = *which;
                let value = shown(channel(choice(&settings, side), which));
                let state =
                    cx.new(|cx| ColorPickerState::new(window, cx).default_value(value));
                cx.subscribe(&state, move |this, _, event: &ColorPickerEvent, cx| {
                    let ColorPickerEvent::Change(Some(color)) = event else {
                        return;
                    };
                    let (side, color) = (this.side, picked(*color));
                    this.change(cx, move |s| {
                        *channel_mut(choice_mut(s, side), which) = color;
                    });
                })
                .detach();
                state
            })
            .collect();

        let sliders = MEASURES
            .iter()
            .map(|&measure| {
                let (low, high, step) = measure.range();
                let value = measure.get(&settings, side);
                let state = cx.new(|_| {
                    ui::SliderState::new()
                        .min(low)
                        .max(high)
                        .step(step)
                        .default_value(value)
                });
                cx.subscribe(&state, move |this, _, event: &ui::SliderEvent, cx| {
                    // The look follows the drag; the file is written when it ends.
                    let (value, ended) = match event {
                        ui::SliderEvent::Change(v) => (v.end(), false),
                        ui::SliderEvent::Release(v) => (v.end(), true),
                    };
                    let side = this.side;
                    this.apply(cx, ended, move |s| measure.set(s, side, value));
                })
                .detach();
                state
            })
            .collect();

        let font = |current: &str, is_code: bool, window: &mut Window, cx: &mut Context<Self>| {
            let state = ui::select_state(fonts(current, cx), current, true, window, cx);
            cx.subscribe(
                &state,
                move |this, _, event: &ui::SelectEvent<ui::Choices>, cx| {
                    let ui::SelectEvent::Confirm(Some(name)) = event else {
                        return;
                    };
                    let name = name.to_string();
                    this.change(cx, move |s| {
                        if is_code {
                            s.code_font = name.clone();
                        } else {
                            s.ui_font = name.clone();
                        }
                    });
                },
            )
            .detach();
            state
        };
        let ui_font = font(&settings.ui_font, false, window, cx);
        let code_font = font(&settings.code_font, true, window, cx);

        cx.observe_global_in::<theme::Theme>(window, |this, window, cx| this.sync(window, cx))
            .detach();

        Self {
            icons,
            tool_icons,
            folder,
            side,
            pickers,
            sliders,
            ui_font,
            code_font,
            problem: None,
        }
    }

    /// Bring every control to what the theme now holds.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = theme::get(cx).settings.clone();
        let side = self.side;
        for ((which, ..), state) in CHANNELS.iter().zip(&self.pickers) {
            let value = shown(channel(choice(&s, side), *which));
            state.update(cx, |state, cx| {
                if state.value().map(picked) != Some(picked(value)) {
                    state.set_value(value, window, cx);
                }
            });
        }
        for (measure, state) in MEASURES.iter().zip(&self.sliders) {
            let value = measure.get(&s, side);
            state.update(cx, |state, cx| {
                if state.value().end() != value {
                    state.set_value(value, window, cx);
                }
            });
        }
        for (state, name) in [(&self.ui_font, s.ui_font), (&self.code_font, s.code_font)] {
            let name = SharedString::from(name);
            state.update(cx, |state, cx| {
                if state.selected_value() != Some(&name) {
                    state.set_selected_value(&name, window, cx);
                }
            });
        }
        cx.notify();
    }

    fn change(&mut self, cx: &mut Context<Self>, edit: impl Fn(&mut theme::Settings)) {
        self.apply(cx, true, edit);
    }

    fn apply(
        &mut self,
        cx: &mut Context<Self>,
        save: bool,
        edit: impl Fn(&mut theme::Settings),
    ) {
        let mut asked = theme::get(cx).settings.clone();
        edit(&mut asked);
        let kept = asked.limited();
        self.problem = refusal(Side::Dark, asked.dark, kept.dark)
            .or_else(|| refusal(Side::Light, asked.light, kept.light))
            .map(Into::into);
        theme::apply(cx, &kept);
        if let (true, Some(folder)) = (save, &self.folder) {
            if let Err(error) = kept.save(folder) {
                self.problem = Some(format!("Could not save the look: {error}").into());
            }
        }
        cx.notify();
    }

    fn show_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.side = side;
        self.sync(window, cx);
    }

    fn reset_button(
        &self,
        id: &'static str,
        name: &str,
        changed: bool,
        reset: Change,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let size = theme::get(cx).control.sm;
        ui::icon_button(
            SharedString::from(format!("reset-{id}")),
            ui::Name::Reset,
            format!("Reset {name}"),
            size,
            cx,
        )
        .disabled(!changed)
        .on_click(cx.listener(move |this, _, _, cx| this.change(cx, &reset)))
    }

    /// The control with its reset beside it. The reset keeps its place when
    /// there is nothing to reset.
    fn with_reset(
        &self,
        control: impl IntoElement,
        id: &'static str,
        name: &str,
        changed: bool,
        reset: impl Fn(&mut theme::Settings) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let gap = theme::get(cx).space.s2;
        div()
            .flex()
            .items_center()
            .gap(gap)
            .child(control)
            .child(self.reset_button(id, name, changed, Box::new(reset), cx))
    }

    fn measure_row(
        &self,
        measure: Measure,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> ui::Row {
        let side = self.side;
        let s = &theme::get(cx).settings;
        let value = measure.get(s, side);
        let stock = measure.get(&theme::Settings::default(), side);
        let at = MEASURES.iter().position(|m| *m == measure).unwrap_or(0);
        let slider = ui::slider(&self.sliders[at], label, measure.shown(value));
        let control = self.with_reset(
            slider,
            id,
            label,
            value != stock,
            move |s| measure.set(s, side, stock),
            cx,
        );
        ui::row(label).control(control)
    }

    pub fn blocks(&mut self, cx: &mut Context<Self>) -> Vec<Block> {
        let s = theme::get(cx).settings.clone();
        let stock = theme::Settings::default();
        let side = self.side;

        // ── Window ──
        let mode = ui::segmented(
            "mode",
            "Mode",
            [("dark", "Dark"), ("light", "Light"), ("system", "Follow Windows")],
            match s.mode {
                theme::Mode::Dark => "dark",
                theme::Mode::Light => "light",
                theme::Mode::System => "system",
            },
        )
        .on_change({
            let view = cx.entity();
            move |value, window, cx| {
                view.update(cx, |this, cx| {
                    this.change(cx, |s| {
                        s.mode = match value.as_ref() {
                            "light" => theme::Mode::Light,
                            "system" => theme::Mode::System,
                            _ => theme::Mode::Dark,
                        }
                    });
                    // Show the colours of the look now on screen.
                    let side = theme::get(cx).appearance;
                    this.show_side(side, window, cx);
                });
            }
        });
        let spacing = ui::segmented(
            "spacing",
            "Spacing",
            [("compact", "Compact"), ("normal", "Normal"), ("roomy", "Roomy")],
            match s.spacing {
                theme::Density::Compact => "compact",
                theme::Density::Normal => "normal",
                theme::Density::Roomy => "roomy",
            },
        )
        .on_change({
            let view = cx.entity();
            move |value, _, cx| {
                view.update(cx, |this, cx| {
                    this.change(cx, |s| {
                        s.spacing = match value.as_ref() {
                            "compact" => theme::Density::Compact,
                            "roomy" => theme::Density::Roomy,
                            _ => theme::Density::Normal,
                        }
                    });
                });
            }
        });
        let motion = ui::segmented(
            "motion",
            "Motion",
            [("system", "Follow Windows"), ("on", "Less"), ("off", "Full")],
            match s.reduce_motion {
                theme::ReduceMotion::System => "system",
                theme::ReduceMotion::On => "on",
                theme::ReduceMotion::Off => "off",
            },
        )
        .on_change({
            let view = cx.entity();
            move |value, _, cx| {
                view.update(cx, |this, cx| {
                    this.change(cx, |s| {
                        s.reduce_motion = match value.as_ref() {
                            "on" => theme::ReduceMotion::On,
                            "off" => theme::ReduceMotion::Off,
                            _ => theme::ReduceMotion::System,
                        }
                    });
                });
            }
        });
        let boxed = ui::switch("inline-code", s.inline_code_box, "Box around inline code")
            .on_change({
                let view = cx.entity();
                move |on, _, cx| {
                    view.update(cx, |this, cx| {
                        this.change(cx, move |s| s.inline_code_box = on);
                    });
                }
            });
        let outlined = ui::switch("outlines", s.outlines, "Outlines").on_change({
            let view = cx.entity();
            move |on, _, cx| {
                view.update(cx, |this, cx| {
                    this.change(cx, move |s| s.outlines = on);
                });
            }
        });
        let reset = |setting| move |s: &mut theme::Settings| s.reset(setting);

        let window_block = Block::new("Window")
            .line(
                "Mode dark light theme follow Windows",
                ui::row("Mode").control(self.with_reset(
                    mode,
                    "mode",
                    "mode",
                    s.mode != stock.mode,
                    reset(theme::Setting::Mode),
                    cx,
                )),
            )
            .line(
                "Spacing compact normal roomy density",
                ui::row("Spacing").control(self.with_reset(
                    spacing,
                    "spacing",
                    "spacing",
                    s.spacing != stock.spacing,
                    reset(theme::Setting::Spacing),
                    cx,
                )),
            )
            .line(
                "Corners radius roundness square round",
                self.measure_row(Measure::Roundness, "corners", "Corners", cx),
            )
            .line(
                "Outlines lines borders around cards fields buttons",
                ui::row("Outlines")
                    .hint("A line around cards, fields and buttons.")
                    .control(self.with_reset(
                        outlined,
                        "outlines",
                        "outlines",
                        s.outlines != stock.outlines,
                        reset(theme::Setting::Outlines),
                        cx,
                    )),
            )
            .line(
                "Motion reduce animation",
                ui::row("Motion").control(self.with_reset(
                    motion,
                    "motion",
                    "motion",
                    s.reduce_motion != stock.reduce_motion,
                    reset(theme::Setting::Motion),
                    cx,
                )),
            )
            .row(self.icons.row(cx), cx)
            .row(self.tool_icons.row(cx), cx);

        // ── Colours ──
        let sides = ui::segmented(
            "side",
            "Colours of",
            [("dark", "Dark"), ("light", "Light")],
            if side.is_dark() { "dark" } else { "light" },
        )
        .on_change({
            let view = cx.entity();
            move |value, window, cx| {
                let side = if value.as_ref() == "light" {
                    Side::Light
                } else {
                    Side::Dark
                };
                view.update(cx, |this, cx| this.show_side(side, window, cx));
            }
        });
        let mut colours = Block::new("Colours").line(
            "Colours of the dark light look",
            ui::row("Colours of")
                .hint("Dark and light keep their own.")
                .control(sides),
        );
        for ((which, label, words), state) in CHANNELS.iter().zip(&self.pickers) {
            let which = *which;
            let value = channel(choice(&s, side), which);
            let standard = channel(theme::ColorChoice::stock(side), which);
            let code = format!("#{:02x}{:02x}{:02x}", value.r, value.g, value.b);
            let muted = theme::get(cx).color.text_muted;
            let gap = theme::get(cx).space.s2;
            let picker = div()
                .flex()
                .items_center()
                .gap(gap)
                .child(
                    div()
                        .text_role(aurora_theme::Role::Code, cx)
                        .text_color(muted)
                        .child(code),
                )
                .child(ColorPicker::new(state).accessibility_label(*label));
            let control = self.with_reset(
                picker,
                label,
                label,
                value != standard,
                move |s| *channel_mut(choice_mut(s, side), which) = standard,
                cx,
            );
            colours = colours.line(format!("{label} {words}"), ui::row(*label).control(control));
        }
        colours = colours.line(
            "Contrast lines borders",
            self.measure_row(Measure::Contrast, "contrast", "Contrast", cx),
        );

        // ── Text ──
        let font_row = |this: &Self,
                        state: &Entity<ui::SelectState<ui::Choices>>,
                        id: &'static str,
                        label: &'static str,
                        changed: bool,
                        setting: theme::Setting,
                        cx: &mut Context<Self>| {
            let select = ui::select(state).width(theme::MENU_WIDTH * 1.2);
            ui::row(label).control(this.with_reset(
                select,
                id,
                label,
                changed,
                move |s| s.reset(setting),
                cx,
            ))
        };
        let text = Block::new("Text")
            .line(
                "Interface font typeface",
                font_row(
                    self,
                    &self.ui_font,
                    "ui-font",
                    "Interface font",
                    s.ui_font != stock.ui_font,
                    theme::Setting::UiFont,
                    cx,
                ),
            )
            .line(
                "Interface text size",
                self.measure_row(Measure::UiSize, "ui-size", "Interface size", cx),
            )
            .line(
                "Code font monospace typeface",
                font_row(
                    self,
                    &self.code_font,
                    "code-font",
                    "Code font",
                    s.code_font != stock.code_font,
                    theme::Setting::CodeFont,
                    cx,
                ),
            )
            .line(
                "Code text size",
                self.measure_row(Measure::CodeSize, "code-size", "Code size", cx),
            )
            .line(
                "Chat message text size",
                self.measure_row(Measure::ChatSize, "chat-size", "Chat text size", cx),
            )
            .line(
                "Chat line height spacing message",
                self.measure_row(Measure::ChatLine, "chat-line", "Chat line height", cx),
            )
            .line(
                "Box around inline code highlight",
                ui::row("Box around inline code")
                    .hint("Off, only its font differs.")
                    .control(self.with_reset(
                        boxed,
                        "inline-code",
                        "box around inline code",
                        s.inline_code_box != stock.inline_code_box,
                        reset(theme::Setting::InlineCode),
                        cx,
                    )),
            );

        vec![window_block, colours, text]
    }

    /// Why the last change was not kept or not saved.
    pub fn problem(&self) -> Option<SharedString> {
        self.problem.clone()
    }

    /// Everything back to stock, after asking. For the page header.
    pub fn reset_all(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let changed = theme::get(cx).settings != theme::Settings::default()
            || self.tool_icons.is_changed(cx);
        let view = cx.entity();
        ui::button("reset-all", "Reset all", ui::ButtonKind::Secondary, cx)
            .disabled(!changed)
            .on_click(move |_, window, cx| {
                let view = view.clone();
                ui::confirm(
                    window,
                    cx,
                    ui::Confirm {
                        title: "Reset the whole look?".into(),
                        message:
                            "Colours, fonts, sizes, corners, spacing, motion and tool icons go back to how Aurora ships."
                                .into(),
                        action: "Reset".into(),
                        destructive: false,
                    },
                    move |_, cx| {
                        view.update(cx, |this, cx| {
                            this.change(cx, |s| *s = theme::Settings::default());
                            this.tool_icons.reset(cx);
                        });
                    },
                );
            })
    }
}

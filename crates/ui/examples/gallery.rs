//! Every shared control in every state, with made-up data.
//!
//! `cargo run --example gallery -- [--light] [--compact | --roomy] [--page N]`
//! Pages: 1 buttons and switches, 2 fields, 3 settings
//! rows, tabs and states, 4 selects, sliders and badges. `--dialog` opens the confirmation, `--toast` a toast,
//! `--focus` puts the cursor in the text field.

use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;

#[derive(Clone)]
struct Options {
    light: bool,
    compact: bool,
    roomy: bool,
    dialog: bool,
    toast: bool,
    focus: bool,
    page: usize,
    quiet: bool,
}

struct Gallery {
    page: SharedString,
    on: bool,
    ticked: bool,
    radio: SharedString,
    mode: SharedString,
    text: Entity<ui::InputState>,
    wrong: Entity<ui::InputState>,
    locked: Entity<ui::InputState>,
    empty: Entity<ui::InputState>,
    key: Entity<ui::InputState>,
    query: Entity<ui::InputState>,
    count: Entity<ui::InputState>,
    notes: Entity<ui::TextareaState>,
    model: Entity<ui::SelectState<ui::Choices>>,
    model_locked: Entity<ui::SelectState<ui::Choices>>,
    corners: Entity<ui::SliderState>,
}

impl Gallery {
    fn new(page: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| ui::InputState::new(window, cx).default_value("Aurora"));
        let wrong = cx.new(|cx| ui::InputState::new(window, cx).default_value("Aurora"));
        let locked = cx.new(|cx| ui::InputState::new(window, cx).default_value("Aurora"));
        let empty = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Project name"));
        let key = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .default_value("made-up-not-a-key")
                .masked(true)
        });
        let query = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search settings"));
        let count = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .default_value("5")
                .min(1.0)
                .max(20.0)
                .step(1.0)
        });
        let notes = cx.new(|cx| {
            ui::TextareaState::new(window, cx)
                .rows(3)
                .default_value("Many lines of text.\nThe second line.")
        });
        // One state per select drawn: two sharing one would both open.
        let mut models = || {
            ui::select_state(
                [
                    ui::Choice::new("fast", "A quick model").meta("128K"),
                    ui::Choice::new("big", "A large model").meta("1M"),
                    ui::Choice::new("local", "A model on this PC").meta("32K"),
                ],
                "big",
                true,
                window,
                cx,
            )
        };
        let (model, model_locked) = (models(), models());
        let corners = cx.new(|_| {
            ui::SliderState::new()
                .min(0.0)
                .max(2.0)
                .step(0.1)
                .default_value(1.0)
        });
        cx.subscribe(&corners, |_, _, _: &ui::SliderEvent, cx| cx.notify())
            .detach();
        Self {
            page: page.to_string().into(),
            on: true,
            ticked: true,
            radio: "ask".into(),
            mode: "dark".into(),
            text,
            wrong,
            locked,
            empty,
            key,
            query,
            count,
            notes,
            model,
            model_locked,
            corners,
        }
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use ui::ButtonKind as K;
        let kinds = [
            ("Primary", K::Primary),
            ("Secondary", K::Secondary),
            ("Ghost", K::Ghost),
            ("Remove", K::Danger),
            ("Delete", K::Destructive),
            ("Done", K::Success),
        ];
        let line = |state: &str, cx: &mut Context<Self>| {
            let space = theme::get(cx).space;
            let buttons = kinds.map(|(label, kind)| {
                let button = ui::button(
                    SharedString::from(format!("{label}-{state}")),
                    label,
                    kind,
                    cx,
                );
                match state {
                    "Busy" => button.loading(true),
                    "Disabled" => button.disabled(true),
                    _ => button,
                }
            });
            div().flex().gap(space.s2).children(buttons)
        };
        let rest = line("Rest", cx);
        let busy = line("Busy", cx);
        let disabled = line("Disabled", cx);
        let t = theme::get(cx);
        // Three sizes, sharing one centre line.
        let icons = div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .child(ui::icon_button("copy", ui::Name::Copy, "Copy", t.control.sm, cx))
            .child(ui::icon_button("edit", ui::Name::Pencil, "Rename", t.control.md, cx))
            .child(ui::icon_button("more", ui::Name::More, "More", t.control.lg, cx));
        use ui::menu::{ContextMenuExt as _, DropdownMenu as _};
        let fill = |menu: ui::menu::PopupMenu| {
            menu.item(ui::menu::act(ui::Name::Pencil, "Rename"))
                .item(ui::menu::item("Selected").checked(true))
                .item(ui::menu::item("Unavailable").disabled(true))
                .separator()
                .item(ui::menu::danger_item("Delete"))
        };
        let menus = div()
            .flex()
            .items_center()
            .gap(t.space.s3)
            .child(
                ui::button("menu", "Menu", K::Secondary, cx)
                    .dropdown_menu(move |menu, _, _| fill(menu)),
            )
            .child(
                div()
                    .id("right-click")
                    .text_size(t.roles.get(theme::Role::Quiet).size)
                    .text_color(t.color.text_muted)
                    .child("Right-click these words")
                    .context_menu(move |menu, _, _| fill(menu)),
            );
        vec![
            ui::section("Buttons")
                .description("Resting, busy and disabled.")
                .row(ui::row("Resting").stacked().control(rest))
                .row(ui::row("Busy").stacked().control(busy))
                .row(ui::row("Disabled").stacked().control(disabled))
                .row(ui::row("Icon only").control(icons))
                .row(ui::row("Menus").control(menus))
                .into_any_element(),
            ui::section("Switches, tick boxes, choices")
                .row(
                    ui::row("Switch").hint("On and off.").control(
                        ui::switch("switch", self.on, "Switch").on_change(cx.listener_value(
                            |this, on| this.on = on,
                        )),
                    ),
                )
                .row(
                    ui::row("Switch, off")
                        .control(ui::switch("switch-off", false, "Off switch")),
                )
                .row(
                    ui::row("Locked")
                        .disabled("Turn on the switch above first.")
                        .control(ui::switch("locked", true, "Locked").disabled(true)),
                )
                .row(
                    ui::row("Tick box").control(
                        div()
                            .flex()
                            .gap(t.space.s4)
                            .child(
                                ui::tick_box("tick", self.ticked, "Remember").on_change(
                                    cx.listener_value(|this, on| this.ticked = on),
                                ),
                            )
                            .child(ui::tick_box("tick-off", false, "Not ticked"))
                            .child(ui::tick_box("tick-locked", true, "Locked").disabled(true)),
                    ),
                )
                .row(
                    ui::row("Radio buttons").stacked().control(
                        ui::radios(
                            "radios",
                            [("auto", "Auto"), ("ask", "Ask"), ("deny", "Deny")],
                            self.radio.clone(),
                        )
                        .on_change(cx.listener_value(|this, value| this.radio = value)),
                    ),
                )
                .into_any_element(),
        ]
    }

    fn fields(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            ui::section("Fields")
                .row(ui::row("Text").control(ui::field(&self.text)))
                .row(ui::row("Empty").control(ui::field(&self.empty)))
                .row(
                    ui::row("Wrong")
                        .control(ui::field(&self.wrong).invalid(true))
                        .below(ui::inline_error("That name is already used.", cx)),
                )
                .row(ui::row("Locked").control(ui::field(&self.locked).disabled(true)))
                .row(ui::row("Password").control(ui::password(&self.key)))
                .row(ui::row("Password, can be shown").control(ui::password(&self.key).revealable()))
                .row(ui::row("Number").control(ui::number(&self.count)))
                .row(ui::row("Search").control(ui::search(&self.query)))
                .row(
                    ui::row("Many lines")
                        .stacked()
                        .control(ui::text_area(&self.notes).width(theme::COLUMN_WIDTH / 2.0)),
                )
                .into_any_element(),
        ]
    }

    fn selects(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let corners = self.corners.read(cx).value();
        let corners = format!("{:.1}×", corners.end());
        let t = theme::get(cx);
        vec![
            ui::section("Select and slider")
                .row(
                    ui::row("Segmented").control(
                        ui::segmented(
                            "mode",
                            "Mode",
                            [("dark", "Dark"), ("light", "Light"), ("system", "Follow Windows")],
                            self.mode.clone(),
                        )
                        .on_change(cx.listener_value(|this, value| this.mode = value)),
                    ),
                )
                .row(ui::row("Segmented, locked").control(
                    ui::segmented("locked-mode", "Locked", [("a", "Auto"), ("b", "Ask")], "b")
                        .disabled(true),
                ))
                .row(ui::row("Segmented, coloured words").control({
                    let effort = theme::get(cx).color.effort;
                    ui::segmented(
                        "effort",
                        "Reasoning level",
                        [("low", "Low"), ("medium", "Medium"), ("high", "High"), ("x", "X-High"), ("max", "Max")],
                        "high",
                    )
                    .word_colors(effort.map(Some))
                }))
                .row(ui::row("Model").control(ui::select(&self.model).width(theme::MENU_WIDTH * 1.2)))
                .row(ui::row("Model, locked").control(ui::select(&self.model_locked).disabled(true)))
                .row(ui::row("Corners").control(ui::slider(&self.corners, "Corners", corners)))
                .row(
                    ui::row("Corners, locked")
                        .control(ui::slider(&self.corners, "Corners", "1.0×").disabled(true)),
                )
                .row(
                    ui::row("Progress").control(
                        div()
                            .w(theme::MENU_WIDTH)
                            .child(ui::progress("progress", "Indexing", 0.62, cx)),
                    ),
                )
                .row(
                    ui::row("Badges").control(
                        div()
                            .flex()
                            .gap(t.space.s2)
                            .child(ui::badge("Coming soon", ui::Tone::Neutral, cx))
                            .child(ui::badge("Ready", ui::Tone::Success, cx))
                            .child(ui::badge("Needs a key", ui::Tone::Warning, cx))
                            .child(ui::badge("Failed", ui::Tone::Danger, cx)),
                    ),
                )
                .into_any_element(),
        ]
    }

    fn states(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let action = ui::button("add", "Add a server", ui::ButtonKind::Primary, cx)
            .into_any_element();
        let ask = ui::button("ask", "Delete chat…", ui::ButtonKind::Danger, cx)
            .on_click(|_, window, cx| ask(window, cx));
        let tell = ui::button("tell", "Show a toast", ui::ButtonKind::Secondary, cx)
            .on_click(|_, window, cx| ui::toast(window, cx, ui::Tone::Success, "Saved."));
        vec![
            ui::band("This page only shows what is saved for now; changes are switched off in this window.", cx)
                .into_any_element(),
            ui::section("Settings rows")
                .description("A section, its card and its rows.")
                .badge(ui::badge("Ready", ui::Tone::Success, cx))
                .row(
                    ui::row("Reduce motion")
                        .hint("Stops the glides and the sliding lists. A longer hint wraps onto a second line under the name and never pushes the control off the card.")
                        .control(ui::switch("motion", false, "Reduce motion")),
                )
                .row(
                    ui::row("A detail of the row above")
                        .nested(true)
                        .control(ui::switch("detail", true, "Detail")),
                )
                .row(ui::row("Asks first").control(ask))
                .row(ui::row("Toast").control(tell))
                .into_any_element(),
            ui::card(cx)
                .child(ui::empty_state(
                    "No servers yet",
                    "A server gives the agent more tools.",
                    Some(action),
                    cx,
                ))
                .into_any_element(),
            div()
                .child(ui::inline_error(
                    "Could not save the setting: the database is locked by another program.",
                    cx,
                ))
                .into_any_element(),
        ]
    }
}

fn ask(window: &mut Window, cx: &mut App) {
    ui::confirm(
        window,
        cx,
        ui::Confirm {
            title: "Delete this chat?".into(),
            message: "The chat and its files are removed from this PC. This cannot be undone."
                .into(),
            action: "Delete".into(),
            destructive: true,
        },
        |window, cx| ui::toast(window, cx, ui::Tone::Neutral, "Deleted (made up)."),
    );
}

/// `cx.listener` for a control that reports its new value.
trait ValueListener<V: 'static>: Sized {
    fn listener_value<T: 'static>(
        &self,
        set: impl Fn(&mut V, T) + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static;
}

impl<V: 'static> ValueListener<V> for Context<'_, V> {
    fn listener_value<T: 'static>(
        &self,
        set: impl Fn(&mut V, T) + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let view = self.entity().downgrade();
        move |value, _, cx| {
            let gone = view.update(cx, |view, cx| {
                set(view, value);
                cx.notify();
            });
            if let Err(error) = gone {
                eprintln!("gallery: the view is gone: {error}");
            }
        }
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.page.as_ref() {
            "2" => self.fields(cx),
            "3" => self.states(cx),
            "4" => self.selects(cx),
            _ => self.buttons(cx),
        };
        let strip = ui::tabs(
            "pages",
            [("1", "Buttons"), ("2", "Fields"), ("3", "Rows and states"), ("4", "Selects")],
            self.page.clone(),
        )
        .on_change(cx.listener_value(|this, page| this.page = page));
        let t = theme::get(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .bg(t.color.conversation)
            .text_color(t.color.text)
            .font_family(t.ui_font.clone())
            .child(
                div()
                    .w_full()
                    .max_w(theme::COLUMN_WIDTH)
                    .px(t.space.s4)
                    .pt(t.space.s2)
                    .child(strip),
            )
            .child(
                div()
                    .id("page")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .gap(t.space.s6)
                            .w_full()
                            .max_w(theme::COLUMN_WIDTH)
                            .p(t.space.s4)
                            .children(content),
                    ),
            )
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let options = Options {
        light: has("--light"),
        compact: has("--compact"),
        roomy: has("--roomy"),
        dialog: has("--dialog"),
        toast: has("--toast"),
        focus: has("--focus"),
        quiet: has("--quiet"),
        page: args
            .iter()
            .position(|a| a == "--page")
            .and_then(|at| args.get(at + 1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(1),
    };

    gpui_kit::application()
        .with_assets(ui::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply(
                cx,
                &theme::Settings {
                    mode: if options.light {
                        theme::Mode::Light
                    } else {
                        theme::Mode::Dark
                    },
                    spacing: if options.compact {
                        theme::Density::Compact
                    } else if options.roomy {
                        theme::Density::Roomy
                    } else {
                        theme::Density::Normal
                    },
                    outlines: std::env::args().any(|a| a == "--outlines"),
                    ..theme::Settings::default()
                },
            );
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let window_options = WindowOptions {
                // `--quiet` opens without taking the keyboard from whatever
                // the person at this PC is doing (for captures).
                focus: !options.quiet,
                window_bounds: Some(if std::env::args().any(|a| a == "--away") {
                    WindowBounds::Windowed(Bounds::new(
                        point(theme::WINDOW_WIDTH * -4.0, theme::WINDOW_HEIGHT * 0.0),
                        size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_HEIGHT),
                    ))
                } else {
                    WindowBounds::centered(
                    None,
                    size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_HEIGHT),
                    cx,
                    )
                }),
                titlebar: Some(TitlebarOptions {
                    title: Some("Aurora controls".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let quiet = options.quiet;
            let opened = gpui_kit::open_window(window_options, cx, move |window, cx| {
                let view = cx.new(|cx| Gallery::new(options.page, window, cx));
                if options.focus {
                    let text = view.read(cx).text.clone();
                    text.focus_handle(cx).focus(window, cx);
                }
                let options = options.clone();
                window.defer(cx, move |window, cx| {
                    if options.dialog {
                        ask(window, cx);
                    }
                    if options.toast {
                        ui::toast(window, cx, ui::Tone::Danger, "Could not save: disk full.");
                    }
                });
                view
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the gallery did not open: {error:#}");
                }
            })
            .detach();
            if !quiet {
                cx.activate(true);
            }
        });
}

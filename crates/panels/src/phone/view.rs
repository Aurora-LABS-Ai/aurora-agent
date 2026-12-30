//! What the Phone tab draws around the picture: the header, the rail of the
//! phone's buttons, and what stands in their place when there is no phone.

use aurora_theme::{Role, TextRole};
use super::{Boot, Phone, Stream};
use aurora_theme as theme;
use aurora_ui::{
    self as ui,
    menu::{self, DropdownMenu as _},
};
use gpui_kit::component::{Disableable as _, Selectable as _};
use gpui_kit::*;
use serde_json::json;

/// Hardware first, then the two tools, then Android's navigation at the
/// bottom, nearest where a phone has it.
const RAIL: [&[(&str, ui::Name, &str)]; 3] = [
    &[
        ("power", ui::Name::PhonePower, "Power (lock or wake)"),
        ("volume_up", ui::Name::PhoneVolumeUp, "Volume up"),
        ("volume_down", ui::Name::PhoneVolumeDown, "Volume down"),
    ],
    &[
        ("rotate", ui::Name::PhoneRotate, "Rotate"),
        ("screenshot", ui::Name::BrowserScreenshot, "Screenshot to your message"),
    ],
    &[
        ("back", ui::Name::PhoneBack, "Back"),
        ("home", ui::Name::PhoneHome, "Home"),
        ("recents", ui::Name::PhoneRecents, "Recent apps"),
    ],
];

/// A named area a test can find.
fn mark(name: &'static str, child: impl IntoElement) -> Div {
    div().debug_selector(move || name.into()).child(child)
}

impl Phone {
    /// The header's words for the running phone; `None` without one.
    pub fn status(&self) -> Option<&'static str> {
        let phone = self.shown()?;
        Some(if self.agent > 0 {
            "Agent is using the phone"
        } else if self.stream == Stream::Reconnecting {
            "Reconnecting…"
        } else if matches!(self.stream, Stream::Ended(_)) || self.unavailable.is_some() {
            "Not connected"
        } else if phone.fast {
            "Live"
        } else {
            "Slow connection"
        })
    }

    fn header(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let t = theme::get(cx);
        let c = t.color;
        let phone = self.shown()?;
        let status = self.status()?;
        let good = status == "Live";
        let about = if phone.fast {
            "Live picture over the emulator's control channel"
        } else {
            "Started outside Aurora without the control channel: the picture refreshes about twice a second. Restart it here for a live picture."
        };
        let ink = if self.agent > 0 {
            c.accent
        } else if good {
            c.added
        } else {
            c.warning
        };
        let others: Vec<(String, String)> = self
            .state
            .iter()
            .flat_map(|s| &s.running)
            .map(|p| (p.serial.clone(), p.avd_name.clone()))
            .collect();
        let weak = cx.weak_entity();
        let name: AnyElement = if others.len() > 1 {
            let weak = weak.clone();
            let serial = phone.serial.clone();
            ui::button("phone-shown", phone.avd_name.clone(), ui::ButtonKind::Ghost, cx)
                .tooltip("Phone shown")
                .dropdown_menu(move |mut m, _, _| {
                    for (id, avd) in &others {
                        let (weak, id) = (weak.clone(), id.clone());
                        let checked = id == serial;
                        m = m.item(menu::item(format!("{avd} · {id}")).checked(checked).on_click(
                            move |_, _, cx| {
                                let _ = weak.update(cx, |phone, cx| {
                                    phone.serial = Some(id.clone());
                                    phone.follow(cx);
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    m
                })
                .into_any_element()
        } else {
            div()
                .text_role(Role::Strong, cx)
                .truncate()
                .child(phone.avd_name.clone())
                .into_any_element()
        };
        let (serial, avd) = (phone.serial.clone(), phone.avd_name.clone());
        let restart = ui::icon_button(
            "phone-restart",
            ui::Name::More,
            "Restart options",
            t.control.sm,
            cx,
        )
        .disabled(self.stopping)
        .dropdown_menu(move |m, _, _| {
            let (cold, wipe) = (weak.clone(), weak.clone());
            let (s1, a1, s2, a2) = (serial.clone(), avd.clone(), serial.clone(), avd.clone());
            m.item(
                menu::act(ui::Name::Retry, "Restart with a cold boot · keeps apps and data").on_click(
                    move |_, window, cx| {
                        let _ = cold.update(cx, |phone, cx| {
                            phone.begin(a1.clone(), Some(s1.clone()), Boot::Cold, window, cx)
                        });
                    },
                ),
            )
            .separator()
            .item(menu::danger_item("Wipe data and restart…").on_click(move |_, window, cx| {
                let _ = wipe.update(cx, |phone, cx| {
                    phone.ask_wipe(a2.clone(), a2.clone(), Some(s2.clone()), window, cx)
                });
            }))
        });
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space.s2)
                .px(t.space.s2)
                .py(t.space.s1)
                .border_b(theme::stroke::HAIRLINE)
                .border_color(c.border)
                .child(ui::icon(ui::Name::Phone).size(theme::icon::SM))
                .child(div().min_w_0().child(name))
                .child(
                    div()
                        .id("phone-status")
                        .tooltip(ui::tooltip(about))
                        .flex()
                        .items_center()
                        .gap(t.space.s1h)
                        .text_role(Role::Quiet, cx)
                        .text_color(c.text_muted)
                        .child(div().size(t.space.s1h).rounded(t.radius.pill).bg(ink))
                        .child(status),
                )
                .child(div().flex_1())
                .child(restart)
                // Words, not a square: a square read as the rail's Recents and
                // shut the phone down.
                .child(mark(
                    "phone-stop",
                    ui::button(
                        "phone-stop",
                        if self.stopping { "Stopping…" } else { "Stop" },
                        ui::ButtonKind::Ghost,
                        cx,
                    )
                    .tooltip(ui::tooltip_lines("Shut this phone down. It resumes here on the next Start."))
                    .disabled(self.stopping)
                    .on_click(cx.listener(|phone, _, w, cx| phone.stop(w, cx))),
                ))
                .into_any_element(),
        )
    }

    pub(super) fn rail(&self, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        // A press on the rail is not a finger on the phone.
        let mut rail = div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(t.space.s1h / 3.)
            .p(t.space.s1)
            .rounded(t.radius.md)
            .bg(t.color.surface)
            .border(theme::stroke::HAIRLINE)
            .border_color(t.color.border_strong)
            .occlude();
        for (index, group) in RAIL.iter().enumerate() {
            if index > 0 {
                rail = rail.child(
                    div()
                        .w(t.control.sm.height)
                        .h(theme::stroke::HAIRLINE)
                        .my(t.space.s1)
                        .bg(t.color.border),
                );
            }
            for (name, icon, label) in group.iter() {
                let name = *name;
                let off = self.stopping || (name == "screenshot" && self.capturing);
                rail = rail.child(mark(
                    name,
                    ui::icon_button(name, *icon, *label, t.control.md, cx)
                        .disabled(off)
                        .selected(false)
                        .on_click(cx.listener(move |phone, _, w, cx| {
                            if name == "screenshot" {
                                phone.screenshot(w, cx);
                            } else {
                                phone.press(name, w, cx);
                            }
                        })),
                ));
            }
        }
        rail.into_any_element()
    }

    /// One virtual phone that can be started.
    fn row(
        &self,
        avd: &super::Avd,
        stage: Option<&Option<String>>,
        any: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let under = match stage {
            Some(stage) => self.starting_words(&avd.name, stage.as_deref()),
            None => match &avd.target {
                Some(target) => format!("{} · {target}", avd.kind),
                None => avd.kind.clone(),
            },
        };
        let mut row = div()
            .flex()
            .w_full()
            .items_center()
            .gap(t.space.s2)
            .px(t.space.s3)
            .py(t.space.s2)
            .rounded(t.radius.md)
            .bg(c.field)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(avd.display_name.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_role(Role::Quiet, cx)
                            .text_color(c.text_muted)
                            .child(under),
                    ),
            );
        match stage {
            // Offered once the engine has the start: a restart stops the phone
            // first, and that part cannot be undone.
            Some(Some(_)) => {
                let avd = avd.name.clone();
                row = row.child(mark(
                    "phone-cancel",
                    ui::button("phone-cancel", "Cancel", ui::ButtonKind::Secondary, cx).on_click(
                        cx.listener(move |phone, _, w, cx| {
                            phone.tell("phone_panel_cancel_start", json!({"avd": avd}), w, cx)
                        }),
                    ),
                ));
            }
            Some(None) => {}
            None => {
                let name = avd.name.clone();
                row = row.child(mark(
                    "phone-start",
                    ui::button(
                        SharedString::from(format!("start-{}", avd.name)),
                        "Start",
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .disabled(any)
                    .on_click(cx.listener(move |phone, _, w, cx| {
                        phone.begin(name.clone(), None, Boot::Quick, w, cx)
                    })),
                ));
                let weak = cx.weak_entity();
                let (name, shown) = (avd.name.clone(), avd.display_name.clone());
                row = row.child(
                    ui::icon_button(
                        SharedString::from(format!("ways-{}", avd.name)),
                        ui::Name::ChevronDown,
                        format!("More ways to start {}", avd.display_name),
                        t.control.sm,
                        cx,
                    )
                    .disabled(any)
                    .dropdown_menu(move |m, _, _| {
                        let (cold, wipe) = (weak.clone(), weak.clone());
                        let (a1, a2, shown) = (name.clone(), name.clone(), shown.clone());
                        m.item(menu::act(ui::Name::Play, "Cold boot · keeps apps and data").on_click(
                            move |_, w, cx| {
                                let _ = cold.update(cx, |phone, cx| {
                                    phone.begin(a1.clone(), None, Boot::Cold, w, cx)
                                });
                            },
                        ))
                        .separator()
                        .item(menu::danger_item("Wipe data and start…").on_click(move |_, w, cx| {
                            let _ = wipe.update(cx, |phone, cx| {
                                phone.ask_wipe(shown.clone(), a2.clone(), None, w, cx)
                            });
                        }))
                    }),
                );
            }
        }
        row.into_any_element()
    }

    /// The tab when there is no phone to show.
    fn nothing(&self, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        if let Some(why) = &self.load_error {
            return ui::empty_state(
                "Aurora could not read this computer's phones",
                why.clone(),
                Some(
                    ui::button("phone-again", "Try again", ui::ButtonKind::Secondary, cx)
                        .on_click(cx.listener(|phone, _, _, cx| phone.load(cx)))
                        .into_any_element(),
                ),
                cx,
            )
            .into_any_element();
        }
        let Some(state) = &self.state else {
            return ui::empty_state("Looking for phones…", "", None, cx).into_any_element();
        };
        let blocking: Vec<_> = state.missing.iter().filter(|m| m.id != "phone").collect();
        let startable: Vec<_> = state.phones.iter().filter(|p| p.runnable).collect();
        let column = div()
            .id("phone-none")
            .track_scroll(&self.none_scroll)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .overflow_y_scroll()
            .p(t.space.s4)
            .gap(t.space.s2);
        if !blocking.is_empty() {
            return column
                .child(
                    div()
                        .text_role(Role::Strong, cx)
                        .child("The Android setup isn't complete"),
                )
                .children(blocking.iter().map(|m| {
                    div()
                        .w_full()
                        .max_w(theme::COLUMN_WIDTH)
                        .text_color(c.text_muted)
                        .child(format!("{}. {}", m.title, m.fix))
                }))
                .child(mark(
                    "phone-settings",
                    ui::button(
                        "phone-settings",
                        "Open Phone control settings",
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .on_click(cx.listener(|phone, _, w, cx| (phone.hooks.open_settings)(w, cx))),
                ))
                .into_any_element();
        }
        if startable.is_empty() {
            return ui::empty_state(
                "No virtual phone is set up",
                "In Android Studio: Device Manager → Create Virtual Device. It shows up here once made.",
                None,
                cx,
            )
            .into_any_element();
        }
        let starting = self.starting();
        let any = !starting.is_empty();
        column
            .child(
                div()
                    .text_role(Role::Strong, cx)
                    .child("No phone is running"),
            )
            .child(
                div()
                    .text_color(c.text_muted)
                    .child("Start one here. It runs inside Aurora, with no window of its own."),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(theme::COLUMN_WIDTH)
                    .gap(t.space.s1)
                    .children(
                        startable
                            .iter()
                            .map(|avd| self.row(avd, starting.get(&avd.name), any, cx)),
                    ),
            )
            .child(
                div().text_role(Role::Help, cx).text_color(c.text_subtle).child(
                    "Start picks up where the phone left off. If it comes back frozen, use Cold boot.",
                ),
            )
            .into_any_element()
    }

    /// The engine gave the picture up.
    fn ended(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let phone = self.shown()?;
        let Stream::Ended(why) = &self.stream else {
            return None;
        };
        if self.stopping {
            return None;
        }
        let t = theme::get(cx);
        let (serial, avd) = (phone.serial.clone(), phone.avd_name.clone());
        Some(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(t.space.s2)
                .px(t.space.s2)
                .py(t.space.s1h)
                .border_t(theme::stroke::HAIRLINE)
                .border_color(t.color.border)
                .child(
                    div().flex_1().min_w_0().child(
                        why.clone()
                            .unwrap_or_else(|| "The phone stopped sending its picture.".into()),
                    ),
                )
                .child(mark(
                    "phone-retry",
                    ui::button("phone-retry", "Try again", ui::ButtonKind::Secondary, cx)
                        .on_click(cx.listener(|phone, _, _, cx| phone.retry(cx))),
                ))
                .child(
                    ui::button("phone-cold", "Cold boot", ui::ButtonKind::Secondary, cx).on_click(
                        cx.listener(move |phone, _, w, cx| {
                            phone.begin(avd.clone(), Some(serial.clone()), Boot::Cold, w, cx)
                        }),
                    ),
                )
                .into_any_element(),
        )
    }
}

impl Render for Phone {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.shown().is_some() {
            let picture = self.picture_view(window, cx);
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .p(theme::get(cx).space.s2)
                .child(picture)
                .into_any_element()
        } else {
            let page = self.nothing(cx);
            crate::fit("phone-bar", page, &self.none_scroll)
                .flex_1()
                .into_any_element()
        };
        let t = theme::get(cx);
        div()
            .debug_selector(|| "phone".into())
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .bg(t.color.conversation)
            .text_color(t.color.text)
            .text_role(Role::Name, cx)
            .children(self.header(cx))
            .child(body)
            .children(self.ended(cx))
    }
}

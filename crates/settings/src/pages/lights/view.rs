//! What each strip shows now, and the connection: strips, finding them, quiet hours.

use super::*;

impl Lights {
    pub(super) fn now_block(&self, list: &[Value], cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let mut block = Block::new("Now");
        for strip in list {
            let status = self.status_of(strip["id"].as_str().unwrap_or(""));
            let showing = &status["showing"];
            let scene = &status["scene"];
            let colour = showing["colour"]
                .as_str()
                .or_else(|| {
                    (scene["on"] == true)
                        .then(|| scene["colour"].as_str())
                        .flatten()
                })
                .and_then(parse_colour);
            let state = status["state"].as_str().unwrap_or("");
            let caption = if !state.is_empty() && state != "connected" {
                state_words(state).to_string()
            } else if let Some(label) = showing["label"].as_str() {
                match EFFECTS
                    .iter()
                    .find(|(v, _)| showing["effect"] == *v && *v != "solid")
                {
                    Some((_, effect)) => format!("{label} · {effect}"),
                    None => label.to_string(),
                }
            } else if scene.is_null() {
                "Your scene".to_string()
            } else if scene["on"] != true {
                "Your scene · off".to_string()
            } else if scene["colour"].is_string() {
                "Your scene".to_string()
            } else {
                "Your scene · built-in effect".to_string()
            };
            let bar = div()
                .w(theme::MENU_WIDTH)
                .h(t.space.s2)
                .rounded(t.radius.pill)
                .bg(colour.unwrap_or(t.color.border_strong));
            block = block.row(
                setting(strip["name"].as_str().unwrap_or("Strip").to_string())
                    .words("preview ceiling strips now")
                    .hint(caption)
                    .control(bar),
                cx,
            );
        }
        block
    }

    pub(super) fn connection_block(&self, settings: &Value, list: &[Value], cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let page = cx.entity();
        let unavailable = !self.status.is_null() && self.status["available"] == false;
        let toggle = |id: &'static str, name: &'static str, on: bool, off: bool, path: [&'static str; 2]| {
            let page = page.clone();
            ui::switch(id, on, name).disabled(off).on_change(move |on, _, cx| {
                page.update(cx, |this, cx| {
                    this.change(
                        |s| {
                            if path[1].is_empty() {
                                s[path[0]] = json!(on);
                            } else {
                                s[path[0]][path[1]] = json!(on);
                            }
                        },
                        cx,
                    )
                });
            })
        };
        let problem = self.status["problem"].as_str().map(str::to_string);
        let mut block = Block::new("Connection")
            .row(
                setting("Lights")
                    .hint("Off, Aurora lets go of your strips.")
                    .control(toggle(
                        "lights-enabled",
                        "Lights",
                        settings["enabled"] == true,
                        unavailable,
                        ["enabled", ""],
                    ))
                    .problem(self.failure.clone().or(problem)),
                cx,
            );
        for strip in list {
            let id = strip["id"].as_str().unwrap_or("").to_string();
            let name = strip["name"].as_str().unwrap_or("").to_string();
            let status = self.status_of(&id);
            let state = status["state"].as_str().unwrap_or("");
            let mut hint = format!(
                "{} · {}",
                strip["address"].as_str().unwrap_or(""),
                state_words(state)
            );
            if let Some(detail) = status["detail"].as_str().filter(|_| state != "connected") {
                hint.push_str(&format!(" · {detail}"));
            }
            let identify = {
                let (page, id) = (page.clone(), id.clone());
                ui::button(
                    SharedString::from(format!("identify-{id}")),
                    "Identify",
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(state != "connected")
                .on_click(move |_, _, cx| {
                    let id = id.clone();
                    page.update(cx, |this, cx| this.ask("identify", id, cx));
                })
            };
            let remove = {
                let (page, id, name) = (page.clone(), id.clone(), name.clone());
                ui::button(
                    SharedString::from(format!("remove-{id}")),
                    "Remove",
                    ui::ButtonKind::Danger,
                    cx,
                )
                .icon(ui::menu::icon(ui::Name::Trash))
                .on_click(move |_, window, cx| {
                    let (page, id) = (page.clone(), id.clone());
                    ui::confirm(
                        window,
                        cx,
                        ui::Confirm {
                            title: format!("Remove {name}?").into(),
                            message: "Aurora stops driving this strip and forgets its name and its own scene. Find strips adds it again.".into(),
                            action: "Remove strip".into(),
                            destructive: true,
                        },
                        move |_, cx| {
                            let id = id.clone();
                            page.update(cx, |this, cx| {
                                this.names.remove(&id);
                                this.change(
                                    |s| {
                                        if let Some(list) = s["strips"].as_array_mut() {
                                            list.retain(|s| s["id"] != id.as_str());
                                        }
                                    },
                                    cx,
                                );
                            });
                        },
                    );
                })
            };
            block = block.row(
                setting(name)
                    .words("strip bluetooth address rename identify remove")
                    .hint(hint)
                    .control(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(t.space.s2)
                            .children(
                                self.names
                                    .get(&id)
                                    .map(|state| ui::field(state).width(theme::MENU_WIDTH * 0.8)),
                            )
                            .child(identify)
                            .child(remove),
                    )
                    .stacked(),
                cx,
            );
        }
        let pending: Vec<Value> = self
            .found
            .as_ref()
            .map(|found| targets::new_strips(found, list).into_iter().cloned().collect())
            .unwrap_or_default();
        let hint = match (&self.found, pending.len()) {
            (None, _) => "Close the strips' phone app first. Takes about 6 s.".to_string(),
            (Some(_), 0) => "None found. Is it on, and its phone app closed?".to_string(),
            (Some(_), n) => format!("{n} new strip{} heard.", if n == 1 { "" } else { "s" }),
        };
        let scan = {
            let page = page.clone();
            ui::button(
                "lights-scan",
                if self.scanning { "Listening…" } else { "Find strips" },
                ui::ButtonKind::Secondary,
                cx,
            )
            .loading(self.scanning)
            .disabled(unavailable)
            .on_click(move |_, _, cx| page.update(cx, |this, cx| this.scan(cx)))
        };
        block = block.row(
            setting("Find strips")
                .words("scan add strip bluetooth")
                .hint(hint)
                .control(scan),
            cx,
        );
        for (at, found) in pending.iter().enumerate() {
            let mut hint = found["address"].as_str().unwrap_or("").to_string();
            if let Some(signal) = found["rssi"].as_i64() {
                hint.push_str(&format!(" · signal {signal} dBm"));
            }
            let (page, found_strip) = (page.clone(), found.clone());
            let add = ui::button(
                SharedString::from(format!("add-strip-{at}")),
                "Add",
                ui::ButtonKind::Primary,
                cx,
            )
            .on_click(move |_, _, cx| {
                let found = found_strip.clone();
                page.update(cx, |this, cx| {
                    this.change(
                        |s| {
                            let strip = targets::strip_from_found(&found, &strips(s));
                            if let Some(list) = s["strips"].as_array_mut() {
                                list.push(strip);
                            }
                        },
                        cx,
                    )
                });
            });
            block = block.row(
                setting(
                    found["name"]
                        .as_str()
                        .unwrap_or("Unnamed strip")
                        .to_string(),
                )
                .hint(hint)
                .control(add),
                cx,
            );
        }
        let quiet_on = settings["quietHours"]["enabled"] == true;
        let mut hours = div().flex().items_center().gap(t.space.s2);
        for (at, state) in self.quiet.iter().enumerate() {
            if at == 1 {
                hours = hours.child("–");
            }
            hours = hours.child(ui::select(state).width(theme::MENU_WIDTH * 0.5));
        }
        block.row(
            setting("Quiet hours")
                .words("night sleep quiet hours dim")
                .hint("Only Needs you lights up, at half brightness.")
                .control(hours.child(toggle(
                    "lights-quiet",
                    "Quiet hours",
                    quiet_on,
                    false,
                    ["quietHours", "enabled"],
                ))),
            cx,
        )
    }
}

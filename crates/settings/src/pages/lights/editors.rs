//! The colour pickers, name fields and selects, made and kept in step with what is saved.

use super::*;

impl Lights {
    /// Make the pickers, fields and selects the settings need, and show what
    /// is saved in them.
    pub(super) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        for moment in settings["moments"].as_array().into_iter().flatten() {
            let Some((kind, ..)) = MOMENTS.iter().find(|m| moment["kind"] == m.0) else {
                continue;
            };
            let kind = *kind;
            let colour = moment["colour"].as_str().unwrap_or("");
            self.picker(kind, "colour", colour, window, cx);
            if kind == "commandFinished" {
                let colour = moment["failColour"].as_str().unwrap_or(DEFAULT_FAIL_COLOUR);
                self.picker(kind, "failColour", colour, window, cx);
            }
            let effect = moment["effect"].as_str().unwrap_or("solid").to_string();
            let state = self
                .effects
                .entry(kind)
                .or_insert_with(|| {
                    let choices = EFFECTS.map(|(v, l)| ui::Choice::new(v, l));
                    let state = ui::select_state(choices, &effect, false, window, cx);
                    cx.subscribe(&state, move |this, _, e: &ui::SelectEvent<ui::Choices>, cx| {
                        if let ui::SelectEvent::Confirm(Some(value)) = e {
                            this.change_moment(kind, "effect", json!(value.to_string()), cx);
                        }
                    })
                    .detach();
                    state
                })
                .clone();
            let effect = SharedString::from(effect);
            if state.read(cx).selected_value() != Some(&effect) {
                state.update(cx, |s, cx| s.set_selected_value(&effect, window, cx));
            }
        }
        if self.quiet.is_empty() {
            for edge in ["start", "end"] {
                let saved = settings["quietHours"][edge].as_str().unwrap_or("").to_string();
                let state = ui::select_state(half_hours(), &saved, false, window, cx);
                cx.subscribe(&state, move |this, _, e: &ui::SelectEvent<ui::Choices>, cx| {
                    if let ui::SelectEvent::Confirm(Some(value)) = e {
                        let value = value.to_string();
                        this.change(|s| s["quietHours"][edge] = json!(value), cx);
                    }
                })
                .detach();
                self.quiet.push(state);
            }
        }
        for strip in strips(&settings) {
            let Some(id) = strip["id"].as_str().map(str::to_string) else {
                continue;
            };
            if self.names.contains_key(&id) {
                continue;
            }
            let name = strip["name"].as_str().unwrap_or("").to_string();
            let state = cx.new(|cx| ui::InputState::new(window, cx).default_value(name));
            let key = id.clone();
            cx.subscribe_in(&state, window, move |this, state, e: &ui::InputEvent, window, cx| {
                if !matches!(e, ui::InputEvent::Blur | ui::InputEvent::PressEnter { .. }) {
                    return;
                }
                let typed = state.read(cx).value().trim().to_string();
                if typed.is_empty() {
                    // A strip keeps its name.
                    let saved = this
                        .settings
                        .as_ref()
                        .map(strips)
                        .unwrap_or_default()
                        .into_iter()
                        .find(|s| s["id"] == key.as_str())
                        .and_then(|s| s["name"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    state.update(cx, |s, cx| s.set_value(saved, window, cx));
                    return;
                }
                this.change(
                    |s| {
                        if let Some(list) = s["strips"].as_array_mut() {
                            for strip in list.iter_mut().filter(|s| s["id"] == key.as_str()) {
                                strip["name"] = json!(typed);
                            }
                        }
                    },
                    cx,
                );
            })
            .detach();
            self.names.insert(id, state);
        }
    }

    pub(super) fn picker(
        &mut self,
        kind: &'static str,
        field: &'static str,
        saved: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(colour) = parse_colour(saved) else {
            return;
        };
        let state = self
            .pickers
            .entry(format!("{kind}.{field}"))
            .or_insert_with(|| {
                let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(colour));
                cx.subscribe(&state, move |this, _, e: &ColorPickerEvent, cx| {
                    if let ColorPickerEvent::Change(Some(colour)) = e {
                        this.change_moment(kind, field, json!(hex(*colour)), cx);
                    }
                })
                .detach();
                state
            })
            .clone();
        if state.read(cx).value().map(hex).as_deref() != Some(saved) {
            state.update(cx, |s, cx| s.set_value(colour, window, cx));
        }
    }
}

//! Shared controls joined to the store: a switch, a set of choices, a text
//! field, a select, a slider and "Browse", each showing what is saved and
//! writing what is chosen.

use std::rc::Rc;

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::store::{Loc, Store};

/// A switch showing `on`, writing `loc`.
pub(crate) fn toggle(
    store: &Entity<Store>,
    id: &'static str,
    name: &'static str,
    loc: Loc,
    on: bool,
    disabled: bool,
) -> impl IntoElement {
    let store = store.clone();
    ui::switch(id, on, name)
        .disabled(disabled)
        .on_change(move |on, _, cx| {
            store.update(cx, |store, cx| store.set(loc.clone(), json!(on), cx));
        })
}

/// Words side by side. `write` says what choosing one saves.
pub(crate) fn choice(
    store: &Entity<Store>,
    id: &'static str,
    name: &'static str,
    options: &[(&'static str, &'static str)],
    chosen: &str,
    disabled: bool,
    write: impl Fn(&str) -> Vec<(Loc, Value)> + 'static,
) -> ui::Segmented {
    let store = store.clone();
    ui::segmented(id, name, options.iter().copied(), chosen.to_string())
        .disabled(disabled)
        .on_change(move |value, _, cx| {
            store.update(cx, |store, cx| store.set_all(write(&value), cx));
        })
}

/// A text field bound to a saved string.
pub(crate) struct BoundField {
    pub state: Entity<ui::InputState>,
    loc: Loc,
}

impl BoundField {
    pub fn new<V: 'static>(
        store: &Entity<Store>,
        loc: Loc,
        placeholder: &'static str,
        secret: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let text = store.read(cx).text(&loc);
        let state = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(secret)
                .default_value(text)
        });
        let (store, at) = (store.clone(), loc.clone());
        cx.subscribe(&state, move |_, state, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                store.update(cx, |store, cx| {
                    if store.text(&at) != text {
                        store.set(at.clone(), json!(text), cx);
                    }
                });
            }
        })
        .detach();
        Self { state, loc }
    }

    /// Show what is saved (after a read, or a write that was refused).
    pub fn sync<V: 'static>(
        &self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        let text = store.read(cx).text(&self.loc);
        if self.state.read(cx).value().as_ref() != text {
            self.state
                .update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }
}

/// A number typed into a field, kept within its limits when it is saved.
pub(crate) struct BoundNumber {
    pub state: Entity<ui::InputState>,
    read: Rc<dyn Fn(&Store) -> String>,
}

impl BoundNumber {
    /// `read` is the saved value as shown; `write` turns what was typed into
    /// what is saved. An empty or unfinished number saves nothing.
    pub fn new<V: 'static>(
        store: &Entity<Store>,
        read: impl Fn(&Store) -> String + 'static,
        write: impl Fn(i64) -> (Loc, Value) + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let read: Rc<dyn Fn(&Store) -> String> = Rc::new(read);
        let text = read(store.read(cx));
        let state = cx.new(|cx| ui::InputState::new(window, cx).default_value(text));
        let target = store.clone();
        cx.subscribe_in(&state, window, {
            let read = read.clone();
            move |_, state, event: &ui::InputEvent, window, cx| match event {
                ui::InputEvent::Change => {
                    if let Ok(number) = state.read(cx).value().trim().parse::<i64>() {
                        let (loc, value) = write(number);
                        target.update(cx, |store, cx| store.set(loc, value, cx));
                    }
                }
                // Leaving the field shows what was really saved.
                ui::InputEvent::Blur => {
                    let text = read(target.read(cx));
                    state.update(cx, |state, cx| state.set_value(text, window, cx));
                }
                _ => {}
            }
        })
        .detach();
        Self { state, read }
    }

    pub fn sync<V: 'static>(
        &self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        // Not while it is being typed in: the limit applies on leaving.
        if self.state.focus_handle(cx).contains_focused(window, cx) {
            return;
        }
        let text = (self.read)(store.read(cx));
        if self.state.read(cx).value().as_ref() != text {
            self.state
                .update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }
}

/// A drop-down bound to a saved string.
pub(crate) struct BoundSelect {
    pub state: Entity<ui::SelectState<ui::Choices>>,
    read: Rc<dyn Fn(&Store) -> (Vec<ui::Choice>, String)>,
    shown: Vec<ui::Choice>,
}

impl BoundSelect {
    /// `read` gives the choices and the chosen value; `write` what choosing
    /// one saves.
    pub fn new<V: 'static>(
        store: &Entity<Store>,
        searchable: bool,
        read: impl Fn(&Store) -> (Vec<ui::Choice>, String) + 'static,
        write: impl Fn(&str) -> Vec<(Loc, Value)> + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let (choices, chosen) = read(store.read(cx));
        let state = ui::select_state(choices.clone(), &chosen, searchable, window, cx);
        let target = store.clone();
        cx.subscribe(
            &state,
            move |_, _, event: &ui::SelectEvent<ui::Choices>, cx| {
                if let ui::SelectEvent::Confirm(Some(value)) = event {
                    target.update(cx, |store, cx| store.set_all(write(value), cx));
                }
            },
        )
        .detach();
        Self {
            state,
            read: Rc::new(read),
            shown: choices,
        }
    }

    pub fn sync<V: 'static>(
        &mut self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        let (choices, chosen) = (self.read)(store.read(cx));
        let changed = choices != self.shown;
        if changed {
            self.shown = choices.clone();
        }
        if changed {
            ui::Choice::replace(&self.state, choices, window, cx);
        }
        self.state.update(cx, |state, cx| {
            let chosen = SharedString::from(chosen);
            if changed || state.selected_value() != Some(&chosen) {
                state.set_selected_value(&chosen, window, cx);
            }
        });
    }
}

/// A slider bound to a saved number. The number beside it follows the drag; it
/// is saved when the drag ends.
pub(crate) struct BoundSlider {
    pub state: Entity<ui::SliderState>,
    read: Rc<dyn Fn(&Store) -> f32>,
}

impl BoundSlider {
    pub fn new<V: 'static>(
        store: &Entity<Store>,
        (low, high, step): (f32, f32, f32),
        read: impl Fn(&Store) -> f32 + 'static,
        write: impl Fn(f32) -> (Loc, Value) + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let value = read(store.read(cx));
        let state = cx.new(|_| {
            ui::SliderState::new()
                .min(low)
                .max(high)
                .step(step)
                .default_value(value)
        });
        let target = store.clone();
        cx.subscribe(&state, move |_, _, event: &ui::SliderEvent, cx| match event {
            ui::SliderEvent::Change(_) => cx.notify(),
            ui::SliderEvent::Release(value) => {
                let (loc, saved) = write(value.end());
                target.update(cx, |store, cx| store.set(loc, saved, cx));
            }
        })
        .detach();
        let _ = window;
        Self {
            state,
            read: Rc::new(read),
        }
    }

    pub fn value(&self, cx: &App) -> f32 {
        self.state.read(cx).value().end()
    }

    pub fn sync<V: 'static>(
        &self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        let value = (self.read)(store.read(cx));
        if self.value(cx) != value {
            self.state
                .update(cx, |state, cx| state.set_value(value, window, cx));
        }
    }
}

/// What a "Browse" button asks the computer for.
#[derive(Clone, Copy)]
pub(crate) enum Pick {
    Folder,
    File,
}

/// Ask for a folder or a file and save its path.
pub(crate) fn browse(
    store: &Entity<Store>,
    id: &'static str,
    pick: Pick,
    title: &'static str,
    loc: Loc,
    cx: &App,
) -> impl IntoElement {
    let store = store.clone();
    ui::button(id, "Browse", ui::ButtonKind::Secondary, cx)
        .icon(ui::menu::icon(ui::Name::Folder))
        .on_click(move |_, window, cx| {
            let paths = cx.prompt_for_paths(PathPromptOptions {
                files: matches!(pick, Pick::File),
                directories: matches!(pick, Pick::Folder),
                multiple: false,
                prompt: Some(title.into()),
            });
            let (store, loc) = (store.clone(), loc.clone());
            window
                .spawn(cx, async move |cx| match paths.await {
                    Ok(Ok(Some(paths))) => {
                        let Some(path) = paths.first() else { return };
                        let path = path.to_string_lossy().to_string();
                        store.update(cx, |store, cx| store.set(loc, json!(path), cx));
                    }
                    Ok(Err(error)) => {
                        let _ = cx.update(|window, cx| {
                            ui::toast(
                                window,
                                cx,
                                ui::Tone::Danger,
                                format!("Could not open the file window: {error}"),
                            );
                        });
                    }
                    // Cancelled.
                    _ => {}
                })
                .detach();
        })
}

/// A path field with "Browse" beside it.
pub(crate) fn path_row(
    field: &BoundField,
    button: impl IntoElement,
    disabled: bool,
    cx: &App,
) -> Div {
    div()
        .flex()
        .w_full()
        .items_center()
        .gap(theme::get(cx).space.s2)
        .child(
            // Gives way in a narrow window, so the button is never cut off.
            div().flex_1().min_w_0().max_w(theme::MENU_WIDTH * 1.4).child(
                ui::field(&field.state)
                    .width(theme::MENU_WIDTH * 1.4)
                    .disabled(disabled),
            ),
        )
        .child(button)
}

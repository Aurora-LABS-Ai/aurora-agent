//! Preferences → General: the command center shortcut, auto save, the Lights
//! switch, the `aurora` command and Explorer's menu (`system.rs`).
//!
//! Today's tab also has "Open on launch: Editor / Agent window". This window
//! is one of the two and has no other to open, so it is not drawn.

use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;
use serde_json::json;

use super::shortcut;
use super::system::System;
use super::Preferences;
use crate::block::{setting, Block};
use crate::controls;
use crate::store::{Loc, Store, THEME_PREFS};

pub(crate) const SHORTCUT: Loc = Loc::Pref(THEME_PREFS, "commandCenterShortcut");
/// Today's editor has it under its own settings; the files in this window's
/// side panel follow the same value (`editor/src/store/autosave.rs`).
const AUTO_SAVE: Loc = Loc::App("autoSave");

pub(crate) struct General {
    recorder: FocusHandle,
    pub(super) system: System,
}

impl General {
    pub fn new(cx: &mut Context<Preferences>) -> Self {
        Self {
            recorder: cx.focus_handle(),
            system: System::default(),
        }
    }

    pub fn blocks(&mut self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Vec<Block> {
        let s = store.read(cx);
        let locked = s.prefs_locked();
        let ready = s.prefs_loaded() && locked.is_none();
        let current = match s.text(&SHORTCUT) {
            saved if saved.is_empty() => shortcut::DEFAULT.to_string(),
            saved => saved,
        };
        let problem = s.failure(&[SHORTCUT]);
        let lights = s.lights_feature();
        let lights_problem = s.failure(&[Loc::LightsFeature]);

        let handle = self.recorder.clone();
        let target = store.clone();
        let recorder = div()
            .track_focus(&self.recorder)
            .capture_key_down(move |event, window, cx| {
                let stroke = &event.keystroke;
                let m = stroke.modifiers;
                // Plain Tab moves on, or the keyboard could not leave.
                if stroke.key == "tab" && !m.control && !m.alt && !m.platform {
                    return;
                }
                cx.stop_propagation();
                if stroke.key == "escape" {
                    window.blur(cx);
                    return;
                }
                let next = if matches!(stroke.key.as_str(), "backspace" | "delete") {
                    Some(shortcut::DEFAULT.to_string())
                } else {
                    shortcut::from_keystroke(stroke)
                };
                if let Some(next) = next {
                    target.update(cx, |store, cx| store.set(SHORTCUT, json!(next), cx));
                }
            })
            .child(
                ui::button(
                    "record-shortcut",
                    format!("Record  {}", shortcut::shown(&current)),
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(!ready)
                .on_click(move |_, window, cx| handle.focus(window, cx)),
            );

        let mut blocks = vec![Block::new("Command center")
            .tab("general")
            .description(
                "Find chats, projects, settings and actions.",
            )
            .row(
                setting("Open command center")
                    .words("keyboard shortcut")
                    .hint("Press the button, then your keys. Backspace resets it.")
                    .control(recorder)
                    .locked(locked)
                    .problem(problem),
                cx,
            )];

        blocks.push(auto_save_block(store, cx));
        if let Some(on) = lights {
            blocks.push(
                Block::new("Lights")
                    .tab("general")
                    .row(
                        setting("Lights")
                            .words("led rgb strip bluetooth ceiling lights feature")
                            .hint("Your Bluetooth light strips follow what Aurora does.")
                            .control(controls::toggle(
                                store,
                                "lights-feature",
                                "Lights",
                                Loc::LightsFeature,
                                on,
                                false,
                            ))
                            .problem(lights_problem),
                        cx,
                    ),
            );
        }
        blocks.push(self.system.block(store, cx));
        blocks
    }
}

fn auto_save_block(store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
    let s = store.read(cx);
    let saved = s.text(&AUTO_SAVE);
    let mode = match saved.as_str() {
        "afterDelay" | "onFocusChange" | "onWindowChange" => saved.as_str(),
        _ => "off",
    };
    let problem = s.failure(&[AUTO_SAVE]);
    Block::new("Editor")
        .tab("general")
        .row(
            setting("Auto save")
                .words("autosave file save delay editor side panel")
                .hint(match mode {
                    "afterDelay" => "A moment after you stop typing.",
                    "onFocusChange" => "When you go to another tab or program.",
                    "onWindowChange" => "When you go to another program.",
                    _ => "Press Ctrl+S to save. A dot marks unsaved files.",
                })
                .control(controls::choice(
                    store,
                    "auto-save",
                    "When a changed file is saved",
                    &[
                        ("off", "Off"),
                        ("afterDelay", "After typing"),
                        ("onFocusChange", "On leaving the file"),
                        ("onWindowChange", "On leaving Aurora"),
                    ],
                    mode,
                    false,
                    |v| vec![(AUTO_SAVE, json!(v))],
                ))
                .problem(problem),
            cx,
        )
}

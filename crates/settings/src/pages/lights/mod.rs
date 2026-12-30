//! Lights (today's `LightsSettings.tsx`): the strips, which moments light them
//! and in what colour. The engine holds the settings and drives Bluetooth.

mod editors;
mod moments;
mod targets;
mod view;

use std::collections::BTreeMap;

use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::*;
use serde_json::{json, Value};

use crate::block::{setting, Block};
use crate::commands;
use crate::store::Store;

const MOMENTS: [(&str, &str, &str); 6] = [
    ("needsYou", "Needs you", "A question or an approval, until you answer."),
    ("error", "Error", "A turn failed. Shown for 4 s."),
    ("commandFinished", "Command finished", "After 30 s or more. The second colour means it failed."),
    ("done", "Done", "The last turn finished. Shown for 3 s."),
    ("recording", "Recording", "While you dictate."),
    ("working", "Working", "While any chat works."),
];

const EFFECTS: [(&str, &str); 3] = [("solid", "Solid"), ("breathe", "Breathe"), ("flash", "Flash")];
const DEFAULT_FAIL_COLOUR: &str = "#ff5a52"; // theme-exempt: a light strip's colour, sent to the engine

/// "#rrggbb" as a colour, or `None`.
fn parse_colour(text: &str) -> Option<Hsla> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let part = |at: usize| {
        u8::from_str_radix(hex.get(at..at + 2)?, 16)
            .ok()
            .map(|v| f32::from(v) / 255.0)
    };
    Some(
        Rgba {
            r: part(0)?,
            g: part(2)?,
            b: part(4)?,
            a: 1.0,
        }
        .into(),
    )
}

fn hex(colour: Hsla) -> String {
    let c = Rgba::from(colour);
    let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", part(c.r), part(c.g), part(c.b))
}

fn state_words(state: &str) -> &'static str {
    match state {
        "connected" => "Connected",
        "connecting" => "Connecting",
        "unreachable" => "Not reachable",
        "off" => "Off",
        _ => "Starting",
    }
}

fn half_hours() -> Vec<ui::Choice> {
    (0..48)
        .map(|i| {
            let value = format!("{:02}:{}", i / 2, if i % 2 == 1 { "30" } else { "00" });
            ui::Choice::new(value.clone(), value)
        })
        .collect()
}

fn strips(settings: &Value) -> Vec<Value> {
    settings["strips"].as_array().cloned().unwrap_or_default()
}

pub(crate) struct Lights {
    store: Entity<Store>,
    settings: Option<Value>,
    status: Value,
    /// Why the last thing asked for did not happen.
    failure: Option<String>,
    loading: bool,
    scanning: bool,
    found: Option<Vec<Value>>,
    saves: async_channel::Sender<Value>,
    pickers: BTreeMap<String, Entity<ColorPickerState>>,
    names: BTreeMap<String, Entity<ui::InputState>>,
    quiet: Vec<Entity<ui::SelectState<ui::Choices>>>,
    effects: BTreeMap<&'static str, Entity<ui::SelectState<ui::Choices>>>,
    _writer: Task<()>,
}

impl Lights {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let host = store.read(cx).host.clone();
        let (saves, queue) = async_channel::unbounded::<Value>();
        let events = host.events(commands::LIGHTS_CHANGED);
        cx.spawn(async move |this, cx| {
            while let Ok(status) = events.recv().await {
                let applied = this.update(cx, |this: &mut Self, cx| {
                    this.status = status;
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();
        let writer_host = host.clone();
        let writer = cx.spawn(async move |this, cx| {
            while let Ok(mut settings) = queue.recv().await {
                // Only the newest of several quick changes is sent.
                while let Ok(newer) = queue.try_recv() {
                    settings = newer;
                }
                let saved = commands::save_lights(&*writer_host, &settings).await;
                let applied = this.update(cx, |this: &mut Self, cx| match saved {
                    Ok(view) => {
                        this.status = view["status"].clone();
                        cx.notify();
                    }
                    Err(e) => {
                        this.failure = Some(format!("Could not save: {e}"));
                        // Show what is really saved.
                        this.read(cx);
                    }
                });
                if applied.is_err() {
                    break;
                }
            }
        });
        let own = cx.entity();
        cx.observe_in(&own, window, |this, _, window, cx| this.sync(window, cx))
            .detach();
        Self {
            store,
            settings: None,
            status: Value::Null,
            failure: None,
            loading: false,
            scanning: false,
            found: None,
            saves,
            pickers: BTreeMap::new(),
            names: BTreeMap::new(),
            quiet: Vec::new(),
            effects: BTreeMap::new(),
            _writer: writer,
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        let host = self.store.read(cx).host.clone();
        cx.spawn(async move |this, cx| {
            let view = commands::lights(&*host).await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.loading = false;
                match view {
                    Ok(view) => {
                        this.settings = Some(view["settings"].clone());
                        this.status = view["status"].clone();
                    }
                    Err(e) => this.failure = Some(format!("Could not load the lights: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Change the settings: shown at once, saved, the strips follow.
    fn change(&mut self, edit: impl FnOnce(&mut Value), cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        let before = settings.clone();
        edit(settings);
        if *settings != before {
            self.failure = None;
            let _ = self.saves.try_send(settings.clone());
            cx.notify();
        }
    }

    fn change_moment(&mut self, kind: &str, field: &str, value: Value, cx: &mut Context<Self>) {
        self.change(
            |s| {
                if let Some(moments) = s["moments"].as_array_mut() {
                    for moment in moments.iter_mut().filter(|m| m["kind"] == kind) {
                        moment[field] = value.clone();
                    }
                }
            },
            cx,
        );
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        self.failure = None;
        cx.notify();
        let host = self.store.read(cx).host.clone();
        cx.spawn(async move |this, cx| {
            let found = commands::scan_lights(&*host).await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.scanning = false;
                match found {
                    Ok(found) => this.found = Some(found.as_array().cloned().unwrap_or_default()),
                    Err(e) => this.failure = Some(format!("Could not search for strips: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ask(&mut self, what: &'static str, id: String, cx: &mut Context<Self>) {
        self.failure = None;
        let host = self.store.read(cx).host.clone();
        cx.spawn(async move |this, cx| {
            let done = if what == "identify" {
                commands::identify_strip(&*host, &id).await
            } else {
                commands::test_light_moment(&*host, &id).await
            };
            if let Err(e) = done {
                let _ = this.update(cx, |this: &mut Self, cx| {
                    this.failure = Some(format!("Could not {what}: {e}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The choice of strip for a row, when there is more than one.
    fn target_control(
        &self,
        id: &'static str,
        target: &Value,
        list: &[Value],
        write: impl Fn(&mut Value, Value) + 'static,
        cx: &mut Context<Self>,
    ) -> Option<ui::Segmented> {
        if list.len() < 2 {
            return None;
        }
        let options: Vec<(String, String)> = list
            .iter()
            .map(|s| {
                (
                    s["id"].as_str().unwrap_or("").to_string(),
                    s["name"].as_str().unwrap_or("").to_string(),
                )
            })
            .chain([(targets::ALL.to_string(), "All".to_string())])
            .collect();
        let page = cx.entity();
        let write = std::rc::Rc::new(write);
        Some(
            ui::segmented(id, "Which strip", options, targets::picked(target, list)).on_change(
                move |value, _, cx| {
                    let write = write.clone();
                    page.update(cx, |this, cx| {
                        this.change(|s| write(s, targets::target(&value)), cx)
                    });
                },
            ),
        )
    }

    pub fn blocks(&mut self, cx: &mut Context<Self>) -> Vec<Block> {
        if self.settings.is_none() && self.failure.is_none() {
            self.read(cx);
        }
        let Some(settings) = self.settings.clone() else {
            let row = setting("Lights").problem(self.failure.clone());
            let row = if self.failure.is_none() {
                row.hint("Loading…")
            } else {
                row
            };
            return vec![Block::new("Lights").row(row, cx)];
        };
        let list = strips(&settings);
        let mut blocks = Vec::new();
        if !list.is_empty() {
            blocks.push(self.now_block(&list, cx));
        }
        blocks.push(self.connection_block(&settings, &list, cx));
        blocks.push(self.moments_block(&settings, &list, cx));
        blocks.push(self.live_block(&settings, &list, cx));
        blocks
    }

    fn status_of(&self, id: &str) -> Value {
        self.status["strips"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["id"] == id)
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{hex, parse_colour};

    #[test]
    fn colours_go_both_ways() {
        for text in ["#ff5a52", "#000000", "#2f90eb"] { // theme-exempt: test data
            assert_eq!(hex(parse_colour(text).unwrap()), text);
        }
        assert!(parse_colour("red").is_none());
        assert!(parse_colour("#12").is_none());
    }
}

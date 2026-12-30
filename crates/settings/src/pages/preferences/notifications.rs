//! Preferences → Notifications (today's `NotificationSettings.tsx` and
//! `store/settings/notifications.ts`): two moments with the same rows. "Play"
//! asks the window for the tone (`PlayTone`).

use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

use super::{PlayTone, Preferences};
use crate::block::{setting, Block};
use crate::controls::{self, BoundSelect, BoundSlider};
use crate::store::{Loc, Store};

const TAB: &str = "notifications";
const HEADER_FLASH: Loc = Loc::App("notifyOnTurnComplete");
const TONES: [(&str, &str); 3] = [("chime", "Chime"), ("soft", "Soft"), ("ping", "Ping")];
const DEFAULT_VOLUME: f64 = 60.0;

fn part(moment: &'static str, field: &'static str) -> Loc {
    Loc::Part("notifications", vec![moment, field])
}

/// The saved tone, or the moment's own default ("question" is told from
/// "finished" by ear).
fn tone(store: &Store, moment: &'static str) -> &'static str {
    let saved = store.text(&part(moment, "tone"));
    let fallback = if moment == "question" { "ping" } else { "chime" };
    TONES
        .iter()
        .map(|(value, _)| *value)
        .find(|value| *value == saved)
        .unwrap_or(fallback)
}

fn volume(store: &Store, moment: &'static str) -> f32 {
    store
        .number(&part(moment, "volume"), DEFAULT_VOLUME)
        .clamp(0.0, 100.0)
        .round() as f32
}

struct Moment {
    id: &'static str,
    tone: BoundSelect,
    volume: BoundSlider,
}

impl Moment {
    fn new(
        store: &Entity<Store>,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Preferences>,
    ) -> Self {
        let tone = BoundSelect::new(
            store,
            false,
            move |s| {
                (
                    TONES.iter().map(|(v, l)| ui::Choice::new(*v, *l)).collect(),
                    tone(s, id).to_string(),
                )
            },
            move |v| vec![(part(id, "tone"), json!(v))],
            window,
            cx,
        );
        let volume = BoundSlider::new(
            store,
            (0.0, 100.0, 5.0),
            move |s| volume(s, id),
            move |v| (part(id, "volume"), json!(v.round() as i64)),
            window,
            cx,
        );
        Self { id, tone, volume }
    }

    fn rows(
        &self,
        store: &Entity<Store>,
        mut block: Block,
        cx: &mut Context<Preferences>,
    ) -> Block {
        let id = self.id;
        let s = store.read(cx);
        let taskbar = s.flag(&part(id, "taskbar"), true);
        let sound = s.flag(&part(id, "sound"), true);
        let quiet = s.flag(&part(id, "soundOnlyInBackground"), true);
        let p_taskbar = s.failure(&[part(id, "taskbar")]);
        let p_sound = s.failure(&[part(id, "sound")]);
        let p_tone = s.failure(&[part(id, "tone")]);
        let p_volume = s.failure(&[part(id, "volume")]);
        let p_quiet = s.failure(&[part(id, "soundOnlyInBackground")]);
        let finished = id == "finished";

        block = block
            .row(
                setting("Taskbar glow")
                    .words("attention flash taskbar windows")
                    .hint("Until you come back to Aurora.")
                    .control(controls::toggle(
                        store,
                        if finished { "finished-taskbar" } else { "question-taskbar" },
                        "Taskbar glow",
                        part(id, "taskbar"),
                        taskbar,
                        false,
                    ))
                    .problem(p_taskbar),
                cx,
            )
            .row(
                setting("Sound")
                    .words("chime audio notification")
                    .control(controls::toggle(
                        store,
                        if finished { "finished-sound" } else { "question-sound" },
                        "Sound",
                        part(id, "sound"),
                        sound,
                        false,
                    ))
                    .problem(p_sound),
                cx,
            );
        if !sound {
            return block;
        }
        let shown = format!("{:.0}%", self.volume.value(cx));
        let play = {
            let (page, store) = (cx.entity(), store.clone());
            ui::button(
                if finished { "finished-play" } else { "question-play" },
                "Play",
                ui::ButtonKind::Secondary,
                cx,
            )
            .on_click(move |_, _, cx| {
                let s = store.read(cx);
                let played = PlayTone {
                    tone: tone(s, id),
                    volume: volume(s, id) as u8,
                };
                page.update(cx, |_, cx| cx.emit(played));
            })
        };
        block
            .row(
                setting("Tone")
                    .words("sound chime soft ping play")
                    .control(
                        div()
                            .flex()
                            .items_center()
                            .gap(aurora_theme::get(cx).space.s2)
                            .child(ui::select(&self.tone.state).width(aurora_theme::MENU_WIDTH * 0.7))
                            .child(play),
                    )
                    .nested()
                    .problem(p_tone),
                cx,
            )
            .row(
                setting("Volume")
                    .words("sound loudness")
                    .control(ui::slider(&self.volume.state, "Volume", shown))
                    .nested()
                    .problem(p_volume),
                cx,
            )
            .row(
                setting("Only in the background")
                    .words("sound focus quiet")
                    .hint("Silent while Aurora is in front.")
                    .control(controls::toggle(
                        store,
                        if finished { "finished-quiet" } else { "question-quiet" },
                        "Sound only while Aurora is in the background",
                        part(id, "soundOnlyInBackground"),
                        quiet,
                        false,
                    ))
                    .nested()
                    .problem(p_quiet),
                cx,
            )
    }
}

pub(super) struct Notifications {
    finished: Moment,
    question: Moment,
}

impl Notifications {
    pub fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Preferences>) -> Self {
        Self {
            finished: Moment::new(store, "finished", window, cx),
            question: Moment::new(store, "question", window, cx),
        }
    }

    pub fn sync(
        &mut self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Preferences>,
    ) {
        for moment in [&mut self.finished, &mut self.question] {
            moment.tone.sync(store, window, cx);
            moment.volume.sync(store, window, cx);
        }
    }

    pub fn blocks(
        &mut self,
        store: &Entity<Store>,
        cx: &mut Context<Preferences>,
    ) -> Vec<Block> {
        let s = store.read(cx);
        if !s.loaded() {
            return Vec::new();
        }
        let flash = s.get(&HEADER_FLASH) != Value::Bool(false);
        let p_flash = s.failure(&[HEADER_FLASH]);
        let finished = Block::new("Work finished")
            .tab(TAB)
            .row(
                setting("Header flash")
                    .words("notify turn finishes done dot sidebar")
                    .hint("For chats you are not looking at.")
                    .control(controls::toggle(
                        store,
                        "header-flash",
                        "Header flash when work finishes",
                        HEADER_FLASH,
                        flash,
                        false,
                    ))
                    .problem(p_flash),
                cx,
            );
        let question = Block::new("Asks you something")
            .tab(TAB)
            .description("A question, or a tool to approve.");
        vec![
            self.finished.rows(store, finished, cx),
            self.question.rows(store, question, cx),
        ]
    }
}

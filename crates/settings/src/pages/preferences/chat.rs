//! Preferences → Chat: how chats are named, where the live status shows, and
//! how a reply is laid out. The transcript choices are today's window's own
//! preferences, saved in the engine under the same names.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

use super::composer::{choices, CHAT_FORMATS, CHAT_FORMAT_HINT, GGUF, LLAMA_DIR};
use super::Preferences;
use crate::pages::model_options;
use crate::block::{setting, Block};
use crate::controls::{self, BoundField, BoundSelect, BoundSlider, Pick};
use crate::store::{Loc, Store, THEME_PREFS};

const TAB: &str = "chat";

const MODE: Loc = Loc::App("titleMakerMode");
const ENABLED: Loc = Loc::App("titleMakerEnabled");
const BASE_URL: Loc = Loc::App("titleMakerBaseUrl");
const API_KEY: Loc = Loc::App("titleMakerApiKey");
const TITLE_MODEL: Loc = Loc::App("titleMakerModel");
const CLOUD_MODEL: Loc = Loc::App("titleMakerCloudModel");
const LOCAL_MODEL: Loc = Loc::App("titleMakerLocalModel");
const LOCAL_FORMAT: Loc = Loc::App("titleMakerLocalChatFormat");
const PLACE: Loc = Loc::App("liveStatusPlace");
const PLACE_MIRROR: Loc = Loc::App("showActivityInTitle");
const CHAPTERS: Loc = Loc::App("transcriptChapters");

const fn pref(field: &'static str) -> Loc {
    Loc::Pref(THEME_PREFS, field)
}
const SPINE: Loc = pref("transcriptSpine");
const STICKY: Loc = pref("transcriptStickyUser");
const REASONING: Loc = pref("transcriptReasoning");
const SMOOTH: Loc = pref("transcriptSmoothTools");
const LIVE_LINE: Loc = pref("transcriptLiveLine");
const WORK_CARDS: Loc = pref("transcriptWorkCards");
const GLIDE: Loc = pref("transcriptWorkCardGlide");
const GLIDE_MS: Loc = pref("transcriptWorkCardGlideMs");
const TEXT_PACE: Loc = pref("transcriptTextPace");
const RUNS_OPEN: Loc = pref("transcriptToolRunsOpen");
const ACTIONS: Loc = pref("transcriptActionsVisible");
const TIMES: Loc = pref("transcriptTimestamps");
const SUMMARY: Loc = pref("transcriptTurnSummary");
const REPLY_LAYOUT: Loc = pref("transcriptReplyLayout");

const DEFAULT_GLIDE_MS: f32 = 340.0;

/// Where titles come from. A row saved before there was a mode: a title maker
/// that was on was always the cloud one.
pub(super) fn title_mode(store: &Store) -> &'static str {
    match store.text(&MODE).as_str() {
        "off" => "off",
        "local" => "local",
        "cloud" => "cloud",
        _ if store.flag(&ENABLED, false) => "cloud",
        _ => "off",
    }
}

/// Where the live status shows; someone who had turned the old switch off stays
/// off.
pub(super) fn live_status_place(store: &Store) -> &'static str {
    match store.text(&PLACE).as_str() {
        "title" => "title",
        "composer" => "composer",
        "off" => "off",
        _ if store.get(&PLACE_MIRROR) == Value::Bool(false) => "off",
        _ => "title",
    }
}

fn or(saved: String, fallback: &str) -> String {
    if saved.is_empty() {
        fallback.to_string()
    } else {
        saved
    }
}

pub(super) struct Chat {
    local_model: BoundField,
    base_url: BoundField,
    pub(super) model_id: BoundField,
    api_key: BoundField,
    format: BoundSelect,
    cloud: BoundSelect,
    glide: BoundSlider,
    /// "Another model" was chosen for local titles; kept while its path is
    /// still empty.
    own_model: bool,
}

impl Chat {
    pub fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Preferences>) -> Self {
        let field = |loc, placeholder, secret, window: &mut Window, cx: &mut Context<Preferences>| {
            BoundField::new(store, loc, placeholder, secret, window, cx)
        };
        let format = BoundSelect::new(
            store,
            false,
            |s| {
                (
                    choices(&CHAT_FORMATS),
                    super::composer::chat_format(&s.text(&LOCAL_FORMAT)).to_string(),
                )
            },
            |v| vec![(LOCAL_FORMAT, json!(v))],
            window,
            cx,
        );
        let cloud = BoundSelect::new(
            store,
            true,
            |s| {
                let chosen = s.text(&CLOUD_MODEL);
                (
                    model_options(s, "Custom endpoint", "URL, model and key below", &chosen),
                    chosen,
                )
            },
            |v| vec![(CLOUD_MODEL, json!(v))],
            window,
            cx,
        );
        let glide = BoundSlider::new(
            store,
            (150.0, 1000.0, 10.0),
            |s| s.number(&GLIDE_MS, f64::from(DEFAULT_GLIDE_MS)) as f32,
            |v| (GLIDE_MS, json!(v.round() as i64)),
            window,
            cx,
        );
        Self {
            local_model: field(
                LOCAL_MODEL,
                "…\\LFM2.5-230M-Title-Generator-bf16.gguf",
                false,
                window,
                cx,
            ),
            base_url: field(BASE_URL, "https://api.example.com/v1", false, window, cx),
            model_id: field(TITLE_MODEL, "gpt-4o-mini", false, window, cx),
            api_key: field(API_KEY, "sk-…", true, window, cx),
            format,
            cloud,
            glide,
            own_model: !store.read(cx).text(&LOCAL_MODEL).trim().is_empty(),
        }
    }

    pub fn sync(
        &mut self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Preferences>,
    ) {
        for field in [&self.local_model, &self.base_url, &self.model_id, &self.api_key] {
            field.sync(store, window, cx);
        }
        self.format.sync(store, window, cx);
        self.cloud.sync(store, window, cx);
        self.glide.sync(store, window, cx);
        // Settings arriving late turn the choice on, never off.
        if !store.read(cx).text(&LOCAL_MODEL).trim().is_empty() {
            self.own_model = true;
        }
    }

    pub fn blocks(
        &mut self,
        store: &Entity<Store>,
        cx: &mut Context<Preferences>,
    ) -> Vec<Block> {
        if !store.read(cx).loaded() {
            return Vec::new();
        }
        let mut blocks = vec![
            self.titles_block(store, cx),
            self.status_block(store, cx),
        ];
        blocks.push(self.transcript_block(store, cx));
        blocks
    }

    fn titles_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let mode = title_mode(s);
        let own = self.own_model;
        let llama = s.text(&LLAMA_DIR);
        let ready = !llama.trim().is_empty()
            && !s.text(if own { &LOCAL_MODEL } else { &GGUF }).trim().is_empty();
        let cloud_model = s.text(&CLOUD_MODEL);
        let p_mode = s.failure(&[MODE, ENABLED]);
        let p_local = s.failure(&[LOCAL_MODEL]);
        let p_format = s.failure(&[LOCAL_FORMAT]);
        let p_cloud = s.failure(&[CLOUD_MODEL]);
        let p_url = s.failure(&[BASE_URL]);
        let p_id = s.failure(&[TITLE_MODEL]);
        let p_key = s.failure(&[API_KEY]);

        let mut block = Block::new("Chat titles")
            .tab(TAB)
            .row(
                setting("Title source")
                    .words("names off local cloud")
                    .hint("Off, a chat is named by your first message.")
                    .control(controls::choice(
                        store,
                        "title-mode",
                        "Chat title source",
                        &[("off", "Off"), ("local", "Local"), ("cloud", "Cloud")],
                        mode,
                        false,
                        |v| vec![(MODE, json!(v)), (ENABLED, json!(v == "cloud"))],
                    ))
                    .problem(p_mode),
                cx,
            );

        if mode == "local" {
            let target = cx.entity();
            let shared_store = store.clone();
            let which = ui::segmented(
                "title-own",
                "Which local model writes chat titles",
                [("shared", "Prompt refine"), ("own", "Another model")],
                if own { "own" } else { "shared" },
            )
            .on_change(move |v, _, cx| {
                let own = v.as_ref() == "own";
                target.update(cx, |this, cx| {
                    this.chat.own_model = own;
                    cx.notify();
                });
                // Empty means "use the refine model", so switching back clears
                // the path.
                if !own {
                    shared_store.update(cx, |s, cx| s.set(LOCAL_MODEL, json!(""), cx));
                }
            });
            block = block.row(
                setting("Model")
                    .hint("Runs in the llama.cpp folder set under Prompt refine.")
                    .control(which),
                cx,
            );
            if own {
                block = block
                    .row(
                        setting("Title model (.gguf)")
                            .hint("A tiny one is enough.")
                            .control(controls::path_row(
                                &self.local_model,
                                controls::browse(store, "browse-title", Pick::File, "Select a GGUF model for chat titles", LOCAL_MODEL, cx),
                                false,
                                cx,
                            ))
                            .problem(p_local)
                            .stacked(),
                        cx,
                    )
                    .row(
                        setting("Chat format")
                            .hint(CHAT_FORMAT_HINT)
                            .control(ui::select(&self.format.state))
                            .problem(p_format),
                        cx,
                    );
            }
            let hint = if ready {
                "Runs on this PC."
            } else if llama.trim().is_empty() {
                "Set the llama.cpp folder first: Composer, Prompt refine."
            } else if own {
                "Choose the .gguf file to write titles with."
            } else {
                "Set a model first: Composer, Prompt refine."
            };
            block = block.row(
                setting("Status").words("ready needs setup").hint(hint).control(if ready {
                    ui::badge("Ready", ui::Tone::Success, cx)
                } else {
                    ui::badge("Needs setup", ui::Tone::Warning, cx)
                }),
                cx,
            );
        }

        if mode == "cloud" {
            block = block.row(
                setting("Model")
                    .hint(if cloud_model.is_empty() {
                        "For Custom endpoint, fill in the fields below."
                    } else {
                        "One small paid request for each new chat."
                    })
                    .control(ui::select(&self.cloud.state))
                    .problem(p_cloud),
                cx,
            );
            if cloud_model.is_empty() {
                let wide = theme::MENU_WIDTH * 1.4;
                block = block
                    .row(
                        setting("Base URL")
                            .hint("For example https://api.openai.com/v1.")
                            .control(ui::field(&self.base_url.state).width(wide))
                            .problem(p_url),
                        cx,
                    )
                    .row(
                        setting("Model ID")
                            .hint("Exactly as the endpoint names it.")
                            .control(ui::field(&self.model_id.state).width(wide))
                            .problem(p_id),
                        cx,
                    )
                    .row(
                        setting("API key")
                            .hint("Leave empty if your server needs none.")
                            .control(ui::password(&self.api_key.state).revealable().width(wide))
                            .problem(p_key),
                        cx,
                    );
            }
        }
        block
    }

    fn status_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let place = live_status_place(s);
        let problem = s.failure(&[PLACE, PLACE_MIRROR]);
        Block::new("Chat status & cues")
            .tab(TAB)
            .row(
                setting("Live status")
                    .hint("What the agent is doing now, like “Editing view.rs”.")
                    .control(controls::choice(
                        store,
                        "live-status",
                        "Where live status shows",
                        &[("title", "Title"), ("composer", "Under composer"), ("off", "Off")],
                        place,
                        false,
                        |v| vec![(PLACE, json!(v)), (PLACE_MIRROR, json!(v == "title"))],
                    ))
                    .problem(problem),
                cx,
            )
    }

    fn transcript_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let locked = s.prefs_locked().filter(|_| s.prefs_loaded());
        let off = locked.is_some() || !s.prefs_loaded();
        let flag = |loc: &Loc, default| s.flag(loc, default);
        let spine = flag(&SPINE, false);
        let sticky = flag(&STICKY, false);
        let smooth = flag(&SMOOTH, true);
        let live_line = flag(&LIVE_LINE, false);
        let work_cards = flag(&WORK_CARDS, false);
        let runs_open = flag(&RUNS_OPEN, false);
        let actions = flag(&ACTIONS, false);
        let times = flag(&TIMES, false);
        let summary = flag(&SUMMARY, false);
        let layout = flag(&REPLY_LAYOUT, false);
        let chapters = flag(&CHAPTERS, false);
        let reasoning = or(s.text(&REASONING), "live");
        let glide = or(s.text(&GLIDE), "spring");
        let pace = or(s.text(&TEXT_PACE), "eased");
        let still = theme::get(cx).reduce_motion;
        let problem = |loc: &Loc| s.failure(std::slice::from_ref(loc));

        let p = [
            problem(&SPINE),
            problem(&STICKY),
            problem(&REASONING),
            problem(&SMOOTH),
            problem(&LIVE_LINE),
            problem(&WORK_CARDS),
            problem(&GLIDE),
            problem(&GLIDE_MS),
            problem(&TEXT_PACE),
            problem(&RUNS_OPEN),
            problem(&ACTIONS),
            problem(&TIMES),
            problem(&SUMMARY),
            problem(&REPLY_LAYOUT),
            problem(&CHAPTERS),
        ];
        let [p_spine, p_sticky, p_reasoning, p_smooth, p_line, p_cards, p_glide, p_ms, p_pace, p_runs, p_actions, p_times, p_summary, p_layout, p_chapters] =
            p;

        let switch = |id: &'static str, name: &'static str, loc: Loc, on: bool, disabled: bool| {
            controls::toggle(store, id, name, loc, on, disabled || off)
        };

        let mut block = Block::new("Transcript")
            .tab(TAB)
            .row(
                setting("Timeline spine")
                    .hint("A line down the reply that joins its steps.")
                    .control(switch("spine", "Draw a timeline spine down the transcript", SPINE, spine, false))
                    .locked(locked)
                    .problem(p_spine),
                cx,
            )
            .row(
                setting("Keep the question on screen")
                    .words("sticky user message pin")
                    .hint(if work_cards {
                        "Turn off Work cards to use this."
                    } else {
                        "Your message stays on top while the reply scrolls."
                    })
                    .control(switch("sticky", "Pin the user message to the top while its reply scrolls", STICKY, sticky, work_cards))
                    .locked(locked)
                    .problem(p_sticky),
                cx,
            )
            .row(
                setting("Reasoning")
                    .words("thinking auto folded hidden")
                    .hint(match reasoning.as_str() {
                        "hidden" => "The model still thinks; you don't see it.",
                        "folded" => "One line. Click it to read.",
                        _ => "Open while the model thinks, then one line.",
                    })
                    .control(controls::choice(
                        store,
                        "reasoning",
                        "How the model's reasoning is shown",
                        &[("live", "Auto"), ("folded", "Folded"), ("hidden", "Hidden")],
                        &reasoning,
                        off,
                        |v| vec![(REASONING, json!(v))],
                    ))
                    .locked(locked)
                    .problem(p_reasoning),
                cx,
            )
            .row(
                setting("Smooth tool arrival")
                    .hint(if still {
                        "No effect while motion is reduced."
                    } else {
                        "New steps glide in instead of jumping."
                    })
                    .control(switch("smooth", "Open each new tool call's space instead of letting it jump in", SMOOTH, smooth, false))
                    .locked(locked)
                    .problem(p_smooth),
                cx,
            )
            .row(
                setting("One live line for tool calls")
                    .hint("Running tools share one line that changes in place.")
                    .control(switch("live-line", "Show a run of tool calls as one live line while it runs", LIVE_LINE, live_line, false))
                    .locked(locked)
                    .problem(p_line),
                cx,
            )
            .row(
                setting("Work cards")
                    .words("fold work")
                    .hint("Long stretches of work fold into one card.")
                    .control(switch("work-cards", "Fold long stretches of work into one card", WORK_CARDS, work_cards, false))
                    .locked(locked)
                    .problem(p_cards),
                cx,
            );

        if work_cards {
            block = block.row(
                setting("Work card scrolling")
                    .words("glide steady instant smooth")
                    .hint(match glide.as_str() {
                        "spring" => "Steps glide up as new ones arrive.",
                        "steady" => "Steps move up at one even speed.",
                        _ => "Steps jump up at once.",
                    })
                    .control(controls::choice(
                        store,
                        "glide",
                        "How a running work card scrolls",
                        &[("spring", "Glide"), ("steady", "Steady"), ("off", "Instant")],
                        &glide,
                        off || still,
                        |v| vec![(GLIDE, json!(v))],
                    ))
                    .locked(locked.or(still.then_some("Steps appear at once because Reduce motion is on.")))
                    .problem(p_glide),
                cx,
            );
            if glide != "off" {
                let shown = format!("{:.2}s", self.glide.value(cx) / 1000.0);
                block = block.row(
                    setting("Glide length")
                        .hint("Longer is smoother, shorter is quicker.")
                        .control(ui::slider(&self.glide.state, "Glide length", shown).disabled(off || still))
                        .locked(locked.or(still.then_some("Steps appear at once because Reduce motion is on.")))
                        .problem(p_ms),
                    cx,
                );
            }
        }

        block
            .row(
                setting("Text streaming")
                    .words("eased steady instant")
                    .hint(match pace.as_str() {
                        "steady" => "Text flows at one even speed.",
                        "instant" => "Text appears the moment it arrives.",
                        _ => "Text rushes in, then slows down.",
                    })
                    .control(controls::choice(
                        store,
                        "text-pace",
                        "How streamed text is revealed",
                        &[("eased", "Eased"), ("steady", "Steady"), ("instant", "Instant")],
                        &pace,
                        off,
                        |v| vec![(TEXT_PACE, json!(v))],
                    ))
                    .locked(locked)
                    .problem(p_pace),
                cx,
            )
            .row(
                setting("Keep tool runs open")
                    .hint("Three or more finished tools don't fold into one line.")
                    .control(switch("runs-open", "Keep finished tool runs expanded", RUNS_OPEN, runs_open, false))
                    .locked(locked)
                    .problem(p_runs),
                cx,
            )
            .row(
                setting("Always show message actions")
                    .hint("Off, Copy and Retry wait until you point at a message.")
                    .control(switch("actions", "Always show Copy and Retry at full strength", ACTIONS, actions, false))
                    .locked(locked)
                    .problem(p_actions),
                cx,
            )
            .row(
                setting("Show reply times")
                    .words("timestamps")
                    .hint("Like “2:14 PM · Worked 4m”.")
                    .control(switch("times", "Show the time each reply started", TIMES, times, false))
                    .locked(locked)
                    .problem(p_times),
                cx,
            )
            .row(
                setting("Turn summary")
                    .hint("Like “3 files changed · 3 commands”, under each reply.")
                    .control(switch("summary", "Show a summary line under each finished reply", SUMMARY, summary, false))
                    .locked(locked)
                    .problem(p_summary),
                cx,
            )
            .row(
                setting("Reply layout")
                    .words("facts flow note page parts bars key value comparison checklist timeline hierarchy interactive report chart data table filter metrics tree")
                    .hint("Replies can have charts, tables and live parts.")
                    .control(switch("reply-layout", "Let the agent use structured reply layouts", REPLY_LAYOUT, layout, false))
                    .locked(locked)
                    .problem(p_layout),
                cx,
            )
            .row(
                // An app setting, not a theme preference: it changes what the
                // agent is told and which tools it has.
                setting("Chapters")
                    .hint("The agent splits long work into named parts.")
                    .control(controls::toggle(store, "chapters", "Let the agent split long turns into chapters", CHAPTERS, chapters, false))
                    .problem(p_chapters),
                cx,
            )
    }
}

//! Execution mode, context compaction, browser control and sub-agents (today's
//! `AgentGeneralSettings.tsx`; its "Tool loading" had nothing to set).

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

use super::Agent;
use crate::block::{setting, Block};
use crate::controls::{self, BoundSelect, BoundSlider};
use crate::pages::model_options;
use crate::store::{Loc, Store};

const TAB: &str = "general";
const MODE: Loc = Loc::App("agentExecutionMode");
const COMPACT_AT: Loc = Loc::App("compactionThresholdPct");
const DETAIL: Loc = Loc::App("compactionSummaryBudget");
const COMPACT_MODEL: Loc = Loc::App("compactionModel");
const BROWSER: Loc = Loc::App("browserTools");
const SUBAGENTS: Loc = Loc::App("subagentsEnabled");
const SUBAGENT_MODEL: Loc = Loc::App("subagentModel");

/// `(default, low, high, step)`, as `values.ts`.
const THRESHOLD: (f64, f64, f64, f32) = (80.0, 50.0, 95.0, 5.0);
const BUDGET: (f64, f64, f64, f32) = (16_000.0, 4_000.0, 24_000.0, 1_000.0);

/// The saved number inside its limits; nothing saved (or zero) is the default.
fn clamped(store: &Store, loc: &Loc, (fallback, low, high, _): (f64, f64, f64, f32)) -> f32 {
    let saved = store.number(loc, fallback).round();
    let saved = if saved == 0.0 { fallback } else { saved };
    saved.clamp(low, high) as f32
}

fn slider(
    store: &Entity<Store>,
    loc: Loc,
    range: (f64, f64, f64, f32),
    window: &mut Window,
    cx: &mut Context<Agent>,
) -> BoundSlider {
    let read = loc.clone();
    BoundSlider::new(
        store,
        (range.1 as f32, range.2 as f32, range.3),
        move |s| clamped(s, &read, range),
        move |v| (loc.clone(), json!(v.round() as i64)),
        window,
        cx,
    )
}

pub(super) struct Behavior {
    compact_at: BoundSlider,
    detail: BoundSlider,
    compaction_model: BoundSelect,
    subagent_model: BoundSelect,
}

impl Behavior {
    pub fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Agent>) -> Self {
        let compaction_model = BoundSelect::new(
            store,
            true,
            |s| {
                let chosen = s.text(&COMPACT_MODEL);
                (
                    model_options(s, "Same as chat model", "default", &chosen),
                    chosen,
                )
            },
            |v| vec![(COMPACT_MODEL, json!(v))],
            window,
            cx,
        );
        let subagent_model = BoundSelect::new(
            store,
            true,
            |s| {
                let chosen = s.text(&SUBAGENT_MODEL);
                (
                    model_options(s, "Same as chat model", "default", &chosen),
                    chosen,
                )
            },
            // "No pin" is saved as nothing, not as an empty string.
            |v| {
                let value = if v.is_empty() { Value::Null } else { json!(v) };
                vec![(SUBAGENT_MODEL, value)]
            },
            window,
            cx,
        );
        Self {
            compact_at: slider(store, COMPACT_AT, THRESHOLD, window, cx),
            detail: slider(store, DETAIL, BUDGET, window, cx),
            compaction_model,
            subagent_model,
        }
    }

    pub fn sync(&mut self, store: &Entity<Store>, window: &mut Window, cx: &mut Context<Agent>) {
        self.compact_at.sync(store, window, cx);
        self.detail.sync(store, window, cx);
        self.compaction_model.sync(store, window, cx);
        self.subagent_model.sync(store, window, cx);
    }

    pub fn blocks(&self, store: &Entity<Store>, cx: &mut Context<Agent>) -> Vec<Block> {
        let s = store.read(cx);
        let mode = if s.text(&MODE) == "plan" { "plan" } else { "agent" };
        let browser = s.flag(&BROWSER, true);
        let p_mode = s.failure(&[MODE]);
        let p_at = s.failure(&[COMPACT_AT]);
        let p_detail = s.failure(&[DETAIL]);
        let p_model = s.failure(&[COMPACT_MODEL]);
        let p_browser = s.failure(&[BROWSER]);

        let at = format!("{:.0}%", self.compact_at.value(cx));
        let detail = format!("{:.0}k tokens", self.detail.value(cx) / 1000.0);

        vec![
            Block::new("Execution mode")
                .tab(TAB)
                .row(
                    setting("Mode")
                        .words("execution plan agent")
                        .hint("Plan only reads and proposes. It changes no files.")
                        .control(controls::choice(
                            store,
                            "execution-mode",
                            "Execution mode",
                            &[("agent", "Agent"), ("plan", "Plan")],
                            mode,
                            false,
                            |v| vec![(MODE, json!(v))],
                        ))
                        .problem(p_mode),
                    cx,
                ),
            Block::new("Context compaction")
                .tab(TAB)
                .row(
                    setting("Compact at")
                        .words("summarize summary context window full")
                        .hint("Older messages are summarised when the chat is this full.")
                        .control(ui::slider(&self.compact_at.state, "Compaction threshold", at))
                        .problem(p_at),
                    cx,
                )
                .row(
                    setting("Summary detail")
                        .hint("Too short, and the agent forgets what came last.")
                        .control(ui::slider(&self.detail.state, "Compaction summary budget", detail))
                        .problem(p_detail),
                    cx,
                )
                .row(
                    setting("Compaction model")
                        .hint("The chat's own model is usually the cheapest.")
                        .control(ui::select(&self.compaction_model.state).width(theme::MENU_WIDTH * 1.2))
                        .problem(p_model),
                    cx,
                ),
            Block::new("Browser control")
                .tab(TAB)
                .row(
                    setting("Give the agent the browser toolset")
                        .words("browser tools toolset disable enable tokens schemas cost web preview devtools")
                        .hint("It can open pages, click, and read them.")
                        .control(controls::toggle(store, "browser-tools", "Give the agent the browser toolset", BROWSER, browser, false))
                        .problem(p_browser),
                    cx,
                ),
        ]
    }

    /// Sub-agents, after phone control as today.
    pub fn delegation_blocks(&self, store: &Entity<Store>, cx: &mut Context<Agent>) -> Vec<Block> {
        let s = store.read(cx);
        let subagents = s.flag(&SUBAGENTS, false);
        let p_on = s.failure(&[SUBAGENTS]);
        let p_model = s.failure(&[SUBAGENT_MODEL]);
        vec![
            Block::new("Sub-agents")
                .tab(TAB)
                .row(
                    setting("Let the agent start sub-agents")
                        .words("sub-agents subagents sub agent agents delegate hand off background parallel spawn worker child task agents panel")
                        .hint("Helpers that take over parts of a task.")
                        .control(controls::toggle(store, "subagents", "Let the agent start sub-agents", SUBAGENTS, subagents, false))
                        .problem(p_on),
                    cx,
                )
                .row(
                    setting("Sub-agent model")
                        .words("sub-agent subagent model cheaper cheap explore exploration checks default pin")
                        .hint("Used unless the agent picks another one.")
                        .control(ui::select(&self.subagent_model.state).width(theme::MENU_WIDTH * 1.2))
                        .problem(p_model),
                    cx,
                ),
        ]
    }
}

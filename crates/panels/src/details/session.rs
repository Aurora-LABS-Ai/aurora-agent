//! One conversation's numbers: its turns as bars, its tool calls and their
//! outcomes, time, tokens and models.
use aurora_theme::{Role, TextRole};
use super::{failed, format, heading, note, page, pair};
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Turn {
    index: u64,
    duration_ms: f64,
    prompt: String,
    tool_calls: u64,
    failed_calls: u64,
    thinking_ms: f64,
    compacted: bool,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    requests: u64,
    context_tokens: u64,
    cost_usd: Option<f64>,
    estimated: bool,
    model: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Tool {
    name: String,
    calls: u64,
    failed: u64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Model {
    name: String,
    requests: u64,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Stats {
    title: String,
    workspace_root: Option<String>,
    created_at: Option<i64>,
    updated_at: Option<i64>,
    messages: u64,
    turns: u64,
    active_ms: f64,
    span_ms: f64,
    longest_turn_ms: f64,
    thinking_ms: f64,
    compactions: u64,
    tool_calls: u64,
    tool_succeeded: u64,
    tool_failed: u64,
    tool_unresolved: u64,
    tools: Vec<Tool>,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    total_tokens: u64,
    requests: u64,
    estimated_requests: u64,
    cost_usd: Option<f64>,
    cost_reported_requests: u64,
    models: Vec<Model>,
    peak_context_tokens: u64,
    context_window: u64,
    turn_stats: Vec<Turn>,
}

pub struct Session {
    host: Arc<dyn Host>,
    chat: String,
    stats: Option<Stats>,
    error: Option<String>,
    hovered: Option<usize>,
    tools_open: bool,
    scroll: ScrollHandle,
    read: Option<Task<()>>,
}

impl Session {
    pub fn new(host: Arc<dyn Host>, chat: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            host,
            chat,
            stats: None,
            error: None,
            hovered: None,
            tools_open: false,
            scroll: ScrollHandle::new(),
            read: None,
        };
        this.load(cx);
        this
    }

    /// The turn the readout is about: the one pointed at, else the longest.
    pub fn readout_turn(&self) -> Option<u64> {
        let turns = &self.stats.as_ref()?.turn_stats;
        let longest = turns.iter().reduce(|best, turn| {
            if turn.duration_ms > best.duration_ms {
                turn
            } else {
                best
            }
        });
        self.hovered
            .and_then(|i| turns.get(i))
            .or(longest)
            .map(|turn| turn.index)
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (host, chat) = (self.host.clone(), self.chat.clone());
        self.error = None;
        self.stats = None;
        cx.notify();
        self.read = Some(cx.spawn(async move |this, cx| {
            let answer = host
                .call("conversation_stats_get", json!({ "threadId": chat }))
                .await
                .and_then(|v| serde_json::from_value::<Stats>(v).map_err(|e| e.to_string()));
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(stats) => this.stats = Some(stats),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        }));
    }

    /// Turn bars; heights against the tallest.
    fn strip(&self, stats: &Stats, context: bool, cx: &Context<Self>) -> Stateful<Div> {
        let t = theme::get(cx);
        let c = t.color;
        let size = |turn: &Turn| {
            if context {
                turn.context_tokens as f64
            } else {
                turn.duration_ms
            }
        };
        let tallest = stats.turn_stats.iter().map(size).fold(0., f64::max);
        let height = t.control.xl.height;
        let bars = stats
            .turn_stats
            .iter()
            .enumerate()
            .map(|(i, turn)| {
                let share = if tallest > 0. {
                    (size(turn) / tallest) as f32
                } else {
                    0.
                };
                let colour = if !context && turn.failed_calls > 0 {
                    c.removed
                } else if self.hovered == Some(i)
                    || (!context && tallest > 0. && size(turn) == tallest)
                {
                    c.accent
                } else {
                    c.field_on
                };
                let bar = div()
                    .w_full()
                    .h((height * share).max(t.space.half))
                    .rounded(t.radius.xs)
                    .bg(colour)
                    .when(turn.compacted, |d| {
                        d.border_t(theme::stroke::THICK).border_color(c.warning)
                    });
                let column = div()
                    .flex_1()
                    .min_w(t.space.half)
                    .h(height)
                    .flex()
                    .items_end();
                if context {
                    column.child(bar).into_any_element()
                } else {
                    column
                        .id(("turn", i))
                        .debug_selector(move || format!("turn-{i}"))
                        .tab_index(0)
                        .aria_label(SharedString::from(format!(
                            "Turn {}, {}",
                            turn.index,
                            format::turn(turn.duration_ms)
                        )))
                        .focus_visible(|d| d.bg(c.hover))
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            if *over {
                                this.hovered = Some(i);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.hovered = Some(i);
                            cx.notify();
                        }))
                        .child(bar)
                        .into_any_element()
                }
            })
            .collect::<Vec<_>>();
        // Leaving the bars rests the readout on the longest turn again.
        div()
            .id(if context {
                "context-strip"
            } else {
                "turn-strip"
            })
            .flex()
            .flex_none()
            .items_end()
            .gap(t.space.half)
            .w_full()
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !*over && this.hovered.take().is_some() {
                    cx.notify();
                }
            }))
            .children(bars)
    }

    fn readout(&self, turn: &Turn, cx: &App) -> Div {
        let t = theme::get(cx);
        let c = t.color;
        let mut facts = vec![format::plural(turn.tool_calls, "tool call")];
        if turn.failed_calls > 0 {
            facts.push(format!("{} failed", turn.failed_calls));
        }
        if turn.requests > 0 {
            facts.push(format::plural(turn.requests, "request"));
        }
        if turn.thinking_ms > 0. {
            facts.push(format!("{} thinking", format::turn(turn.thinking_ms)));
        }
        if turn.context_tokens > 0 {
            facts.push(format!("{} context", format::tokens(turn.context_tokens)));
        }
        if turn.output_tokens > 0 {
            facts.push(format!("{} out", format::tokens(turn.output_tokens)));
        }
        if turn.cache_read_tokens > 0 {
            facts.push(format!("{} cached", format::tokens(turn.cache_read_tokens)));
        }
        if turn.cache_write_tokens > 0 {
            facts.push(format!(
                "{} written",
                format::tokens(turn.cache_write_tokens)
            ));
        }
        if let Some(cost) = turn.cost_usd {
            facts.push(format::cost(cost));
        }
        if turn.compacted {
            facts.push("compacted here".into());
        }
        if turn.estimated {
            facts.push("estimated".into());
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(t.space.s1)
            .p(t.space.s2)
            .rounded(t.radius.md)
            .bg(c.field)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(t.space.s2)
                    .text_role(Role::Quiet, cx)
                    .child(
                        div()
                                                        .child(format!("Turn {}", turn.index)),
                    )
                    .child(format::turn(turn.duration_ms))
                    .children(
                        turn.model
                            .clone()
                            .map(|m| div().text_color(c.text_muted).child(m)),
                    ),
            )
            .when(!turn.prompt.is_empty(), |d| {
                d.child(div().line_clamp(3).child(turn.prompt.clone()))
            })
            .child(
                div()
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_muted)
                    .child(facts.join(" · ")),
            )
    }

    fn body(&self, stats: &Stats, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = theme::get(cx);
        let c = t.color;
        let now = format::now();
        let mut out: Vec<AnyElement> = Vec::new();
        let sub = [
            stats
                .workspace_root
                .as_deref()
                .and_then(|r| r.rsplit(['/', '\\']).find(|s| !s.is_empty()))
                .map(str::to_owned),
            stats
                .created_at
                .map(|at| format!("started {}", format::ago(at, now))),
            stats
                .updated_at
                .map(|at| format!("last active {}", format::ago(at, now))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        out.push(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .child(
                    div()
                        .text_role(Role::Group, cx)
                                                .child(if stats.title.is_empty() {
                            "New Chat".to_owned()
                        } else {
                            stats.title.clone()
                        }),
                )
                .child(
                    div()
                        .text_role(Role::Quiet, cx)
                        .text_color(c.text_muted)
                        .child(sub),
                )
                .into_any_element(),
        );

        out.push(
            heading(
                format::plural(stats.turns, "turn"),
                "tallest is the longest",
                cx,
            )
            .into_any_element(),
        );
        if stats.turn_stats.is_empty() {
            out.push(
                div()
                    .text_color(c.text_muted)
                    .child("Nothing has run in this conversation yet.")
                    .into_any_element(),
            );
        } else {
            out.push(self.strip(stats, false, cx).into_any_element());
            // What the readout rests on when nothing is pointed at.
            let longest = stats
                .turn_stats
                .iter()
                .fold(&stats.turn_stats[0], |best, turn| {
                    if turn.duration_ms > best.duration_ms {
                        turn
                    } else {
                        best
                    }
                });
            let shown = self
                .hovered
                .and_then(|i| stats.turn_stats.get(i))
                .unwrap_or(longest);
            out.push(self.readout(shown, cx).into_any_element());
            let mut legend = format!(
                "turn · red had a failed call · blue the longest, {}",
                format::turn(longest.duration_ms)
            );
            if stats.compactions > 0 {
                legend.push_str(" · amber edge a compaction");
            }
            out.push(
                div()
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_subtle)
                    .child(legend)
                    .into_any_element(),
            );
            if stats.turn_stats.iter().any(|turn| turn.context_tokens > 0) {
                let mut peak = format!("peak {}", format::tokens(stats.peak_context_tokens));
                if stats.context_window > 0 {
                    peak.push_str(&format!(" of {}", format::tokens(stats.context_window)));
                }
                out.push(heading("Context per turn", peak, cx).into_any_element());
                out.push(self.strip(stats, true, cx).into_any_element());
            }
        }

        out.push(heading(format::plural(stats.tool_calls, "tool call"), "", cx).into_any_element());
        if stats.tool_calls == 0 {
            out.push(
                div()
                    .text_color(c.text_muted)
                    .child("No tools were used.")
                    .into_any_element(),
            );
        } else {
            let share = |n: u64| relative(n as f32 / stats.tool_calls as f32);
            out.push(
                div()
                    .flex()
                    .flex_none()
                    .h(t.space.s1h)
                    .w_full()
                    .overflow_hidden()
                    .rounded(t.radius.pill)
                    .bg(c.field)
                    .child(div().h_full().w(share(stats.tool_succeeded)).bg(c.added))
                    .child(div().h_full().w(share(stats.tool_failed)).bg(c.removed))
                    .child(div().h_full().w(share(stats.tool_unresolved)).bg(c.warning))
                    .into_any_element(),
            );
            let mut line = format!("{} succeeded", stats.tool_succeeded);
            if stats.tool_failed > 0 {
                line.push_str(&format!(" · {} failed", stats.tool_failed));
            }
            if stats.tool_unresolved > 0 {
                line.push_str(&format!(" · {} unresolved", stats.tool_unresolved));
            }
            line.push_str(&format!(" · {} distinct", stats.tools.len()));
            out.push(div().id("tool-line").text_role(Role::Tool, cx).text_color(c.text_muted).child(line)
                .tooltip(ui::tooltip("Unresolved: the result never came back — a cancelled turn, or a dropped stream"))
                .into_any_element());
            let words = format!(
                "{} the {} used",
                if self.tools_open { "Hide" } else { "Show" },
                format::plural(stats.tools.len() as u64, "tool")
            );
            out.push(
                div()
                    .flex_none()
                    .debug_selector(|| "tools-toggle".into())
                    .child(
                        ui::button("tools-toggle", words, ui::ButtonKind::Ghost, cx)
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tools_open = !this.tools_open;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
            if self.tools_open {
                let cell = |words: String| {
                    div()
                        .flex_none()
                        .w(t.control.xl.height)
                        .flex()
                        .justify_end()
                        .child(words)
                };
                let row = |name: String, calls: String, failed: String| {
                    div()
                        .flex()
                        .flex_none()
                        .gap(t.space.s2)
                        .text_role(Role::Quiet, cx)
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .child(cell(calls))
                        .child(cell(failed))
                };
                out.push(
                    row("Tool".into(), "Calls".into(), "Failed".into())
                        .text_color(c.text_subtle)
                        .into_any_element(),
                );
                out.extend(stats.tools.iter().map(|tool| {
                    let failed = if tool.failed > 0 {
                        tool.failed.to_string()
                    } else {
                        "—".into()
                    };
                    row(tool.name.clone(), tool.calls.to_string(), failed).into_any_element()
                }));
            }
        }

        out.push(heading("Work", "", cx).into_any_element());
        let mut work = vec![
            ("Agent working", format::turn(stats.active_ms)),
            ("Longest turn", format::turn(stats.longest_turn_ms)),
        ];
        if stats.thinking_ms > 0. {
            work.push(("Thinking", format::turn(stats.thinking_ms)));
        }
        work.push(("Open for", format::turn(stats.span_ms)));
        work.push(("Messages", stats.messages.to_string()));
        if stats.compactions > 0 {
            work.push(("Compactions", stats.compactions.to_string()));
        }
        out.extend(
            work.into_iter()
                .map(|(name, value)| pair(name, value, None, cx).into_any_element()),
        );

        let estimated = if stats.estimated_requests > 0 {
            format!(
                "{} of {} estimated",
                stats.estimated_requests, stats.requests
            )
        } else {
            String::new()
        };
        out.push(heading("Tokens", estimated, cx).into_any_element());
        let window = |n: u64| {
            if stats.context_window > 0 {
                format!(
                    "{} of {}",
                    format::tokens(n),
                    format::tokens(stats.context_window)
                )
            } else {
                format::tokens(n)
            }
        };
        let figures = [
            ("Input", format::tokens(stats.input_tokens), None),
            ("Output", format::tokens(stats.output_tokens), None),
            ("Total", format::tokens(stats.total_tokens), None),
            (
                "Cache read",
                format::tokens(stats.cache_read_tokens),
                Some(c.added),
            ),
            (
                "Cache written",
                format::tokens(stats.cache_write_tokens),
                None,
            ),
            ("Requests", format::count(stats.requests), None),
            ("Peak context", window(stats.peak_context_tokens), None),
        ];
        out.extend(
            figures
                .into_iter()
                .map(|(name, value, colour)| pair(name, value, colour, cx).into_any_element()),
        );
        // A provider that reports no money is not a free one: no row at all.
        if let Some(cost) = stats.cost_usd {
            let value = if stats.cost_reported_requests < stats.requests {
                format!(
                    "{} (only {} of {} requests reported a cost)",
                    format::cost(cost),
                    stats.cost_reported_requests,
                    stats.requests
                )
            } else {
                format::cost(cost)
            };
            out.push(pair("Cost", value, None, cx).into_any_element());
        }

        if !stats.models.is_empty() {
            out.push(
                heading(
                    if stats.models.len() == 1 {
                        "Model"
                    } else {
                        "Models"
                    },
                    "",
                    cx,
                )
                .into_any_element(),
            );
            out.extend(stats.models.iter().enumerate().map(|(i, m)| {
                let value = format!(
                    "{} · {}",
                    format::plural(m.requests, "request"),
                    format::tokens(m.input_tokens + m.output_tokens)
                );
                let detail = format!(
                    "in {} · out {} · cache read {} · written {}",
                    format::tokens(m.input_tokens),
                    format::tokens(m.output_tokens),
                    format::tokens(m.cache_read_tokens),
                    format::tokens(m.cache_write_tokens)
                );
                div()
                    .id(("model", i))
                    .flex_none()
                    .tooltip(ui::tooltip(detail))
                    .child(pair(m.name.clone(), value, None, cx))
                    .into_any_element()
            }));
        }
        out.push(
            div()
                .flex_none()
                .pt(t.space.s2)
                .debug_selector(|| "refresh".into())
                .child(
                    ui::button("refresh", "Refresh", ui::ButtonKind::Secondary, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                )
                .into_any_element(),
        );
        out
    }
}

impl Render for Session {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(error) = &self.error {
            let weak = cx.weak_entity();
            return failed(
                error.clone(),
                move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| this.load(cx));
                },
                cx,
            )
            .into_any_element();
        }
        let Some(stats) = &self.stats else {
            return note("Reading the conversation…", cx).into_any_element();
        };
        let body = self.body(stats, cx);
        let list = page("session", &self.scroll, cx).children(body);
        crate::fit("session-bar", list, &self.scroll)
            .size_full()
            .into_any_element()
    }
}

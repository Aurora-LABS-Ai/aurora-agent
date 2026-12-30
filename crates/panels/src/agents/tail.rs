//! The short view under an open row: the agent's recent steps, following the
//! newest. Tool rows are read only; a thought stays folded until it is asked
//! for. Every row truncates, so it fits the narrowest panel.
use aurora_theme::{Role, TextRole};
use super::model::{clip, clock, flat, now, string};
use super::saved::Line;
use super::Agents;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;
use std::collections::HashSet;

const CLOSED: usize = 40;
const OPEN: usize = 150;
const TEXT: usize = 600;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Running,
    Done,
    Failed,
}

pub enum Step {
    Tool {
        id: String,
        name: String,
        target: String,
        mark: Mark,
    },
    Thought {
        id: String,
        text: String,
        /// When it began, for one heard live.
        started: Option<i64>,
        /// How long it took, once something followed it.
        ms: Option<i64>,
    },
    Said {
        id: String,
        text: String,
    },
    Parent {
        text: String,
        waiting: bool,
    },
}

#[derive(Default)]
pub struct Tail {
    pub steps: Vec<Step>,
    /// Steps dropped from the front to keep the view bounded.
    pub dropped: usize,
    pub open_thoughts: HashSet<String>,
    pub more: bool,
    pub scroll: ScrollHandle,
    /// The brief is the first thing the main agent said; it is not a step.
    briefed: bool,
}

/// The file or words a tool call is about.
pub fn target(args: &Value) -> String {
    let path = &args["path"];
    let found = path
        .as_str()
        .or_else(|| path[0].as_str())
        .or_else(|| args["file_path"].as_str())
        .or_else(|| args["pattern"].as_str())
        .or_else(|| args["command"].as_str())
        .or_else(|| args["query"].as_str())
        .or_else(|| args["url"].as_str())
        .or_else(|| args["message"].as_str())
        .or_else(|| args["summary"].as_str())
        .unwrap_or_default();
    clip(&flat(found), 160)
}

pub fn verb(name: &str) -> String {
    match name {
        "file_read" => "Read".into(),
        "file_edit" => "Edit".into(),
        "file_write" => "Write".into(),
        "grep" | "glob" | "code" => "Search".into(),
        "shell_execute" | "shell_spawn" | "terminal" => "Run".into(),
        "message_parent" => "Message to the main agent".into(),
        "submit_report" => "Report".into(),
        other => {
            let words = other.replace('_', " ");
            let mut chars = words.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        }
    }
}

/// What a running agent is doing, as its row's second line. Never a thought.
pub fn now_line(event: &Value) -> Option<String> {
    match string(event, "type") {
        "thinking" => Some("Thinking…".into()),
        "text_delta" => Some(clip(&flat(string(event, "delta")), 180)).filter(|s| !s.is_empty()),
        "tool_use" | "tool_execution_start" => {
            let name = string(event, "name");
            let doing = match name {
                "file_read" => "Reading",
                "file_edit" | "file_write" => "Editing",
                "grep" | "glob" | "code" => "Searching",
                "shell_execute" => "Running",
                "message_parent" => "Messaging the main agent",
                "submit_report" => "Writing its report",
                _ => return Some(format!("Using {}", verb(name))),
            };
            let detail = if matches!(name, "message_parent" | "submit_report") {
                String::new()
            } else {
                target(&event["input"])
            };
            Some(format!("{doing} {detail}").trim().to_owned())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Step, Tail};
    use serde_json::json;

    #[test]
    fn a_live_thought_is_timed_and_ends_when_something_follows() {
        let mut tail = Tail::default();
        tail.apply(&json!({"type": "thinking", "text": "Hm"}), "turn", 0);
        tail.apply(&json!({"type": "thinking", "text": " more"}), "turn", 0);
        assert!(matches!(
            tail.steps.as_slice(),
            [Step::Thought { started: Some(_), ms: None, .. }]
        ));
        tail.apply(&json!({"type": "tool_use", "id": "1", "name": "grep", "input": {}}), "turn", 1);
        assert!(matches!(tail.steps[0], Step::Thought { ms: Some(_), .. }));
    }
}

impl Tail {
    fn push(&mut self, step: Step) {
        // Whatever follows a thought ends it.
        if let Some(Step::Thought {
            started: Some(at),
            ms: ms @ None,
            ..
        }) = self.steps.last_mut()
        {
            *ms = Some(now() - *at);
        }
        self.steps.push(step);
        if self.steps.len() > OPEN {
            self.steps.remove(0);
            self.dropped += 1;
        }
    }

    fn tool(&mut self, id: &str, name: &str, args: &Value, mark: Mark) {
        let wanted = target(args);
        for step in self.steps.iter_mut().rev() {
            if let Step::Tool {
                id: found,
                target,
                mark: state,
                ..
            } = step
            {
                if found == id {
                    if !wanted.is_empty() {
                        *target = wanted;
                    }
                    *state = mark;
                    return;
                }
            }
        }
        self.push(Step::Tool {
            id: id.into(),
            name: name.into(),
            target: wanted,
            mark,
        });
    }

    /// Replace the steps with the saved conversation's.
    pub fn load(&mut self, lines: &[Line]) {
        self.steps.clear();
        self.dropped = 0;
        self.briefed = false;
        for line in lines {
            match line {
                Line::Main { text, .. } => self.parent(text, false),
                Line::Thought { id, text } => self.push(Step::Thought {
                    id: id.clone(),
                    text: clip(text, TEXT * 4),
                    started: None,
                    ms: None,
                }),
                Line::Said { id, text } => self.push(Step::Said {
                    id: id.clone(),
                    text: clip(&flat(text), TEXT),
                }),
                Line::Call {
                    id,
                    name,
                    args,
                    result,
                    ..
                } => self.tool(
                    id,
                    name,
                    args,
                    if result.is_some() {
                        Mark::Done
                    } else {
                        Mark::Running
                    },
                ),
            }
        }
    }

    pub fn parent(&mut self, text: &str, waiting: bool) {
        if !self.briefed && !waiting {
            self.briefed = true;
            return;
        }
        let text = clip(&flat(text), TEXT);
        // A waiting message that has now been taken in.
        for step in &mut self.steps {
            if let Step::Parent {
                text: old,
                waiting: held,
                ..
            } = step
            {
                if *held && *old == text {
                    *held = waiting;
                    return;
                }
            }
        }
        self.push(Step::Parent { text, waiting });
    }

    /// One event of the child's live stream.
    pub fn apply(&mut self, event: &Value, turn: &str, serial: usize) {
        let kind = string(event, "type");
        match kind {
            "thinking" | "text_delta" => {
                let text = string(event, if kind == "thinking" { "text" } else { "delta" });
                if text.is_empty() {
                    return;
                }
                let id = format!("{turn}:{serial}");
                match self.steps.last_mut() {
                    Some(Step::Thought {
                        id: last,
                        text: old,
                        ..
                    }) if kind == "thinking" && *last == id => {
                        if old.len() < TEXT * 4 {
                            old.push_str(text);
                        }
                    }
                    Some(Step::Said {
                        id: last,
                        text: old,
                    }) if kind == "text_delta" && *last == id => {
                        *old = clip(&flat(&format!("{old}{text}")), TEXT);
                    }
                    _ if kind == "thinking" => self.push(Step::Thought {
                        id,
                        text: clip(text, TEXT * 4),
                        started: Some(now()),
                        ms: None,
                    }),
                    _ => self.push(Step::Said {
                        id,
                        text: clip(text, TEXT),
                    }),
                }
            }
            "tool_use" | "tool_execution_start" => self.tool(
                string(event, "id"),
                string(event, "name"),
                &event["input"],
                Mark::Running,
            ),
            "tool_execution_result" => {
                let mark = if event["is_error"] == true {
                    Mark::Failed
                } else {
                    Mark::Done
                };
                self.tool(
                    string(event, "id"),
                    string(event, "name"),
                    &event["input"],
                    mark,
                );
            }
            "queued_message_injected" => self.parent(string(event, "text"), false),
            _ => {}
        }
    }

    pub fn tool_calls(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s, Step::Tool { .. }))
            .count()
    }

    /// Keep the newest line in view unless the reader scrolled up.
    pub fn follow(&self, near: Pixels) {
        if self.scroll.max_offset().y + self.scroll.offset().y <= near {
            self.scroll.scroll_to_bottom();
        }
    }
}

impl Agents {
    pub(super) fn tail(
        &self,
        index: usize,
        id: &str,
        label: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let child = &self.children[id];
        let tail = &child.tail;
        let note = |words: &str| {
            div()
                .py(t.space.s2)
                .text_color(c.text_muted)
                .child(words.to_owned())
                .into_any_element()
        };
        if child.error.is_some() {
            return div().into_any_element();
        }
        if tail.steps.is_empty() {
            return note(if child.loaded {
                "Nothing yet."
            } else {
                "Loading…"
            });
        }
        let shown = if tail.more { OPEN } else { CLOSED };
        let skip = tail.steps.len().saturating_sub(shown);
        let rows = tail
            .steps
            .iter()
            .enumerate()
            .skip(skip)
            .map(|(n, step)| {
                let slot = div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(theme::icon::MD);
                let line = div()
                    .flex()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(t.space.s1h);
                match step {
                    Step::Tool {
                        name, target, mark, ..
                    } => line
                        .child(match mark {
                            Mark::Running => slot.child(Spinner::new().xsmall().color(c.accent)),
                            Mark::Done => slot
                                .text_color(c.added)
                                .child(ui::icon(ui::Name::Check).size(theme::icon::MD)),
                            Mark::Failed => slot
                                .text_color(c.removed)
                                .child(ui::icon(ui::Name::Close).size(theme::icon::MD)),
                        })
                        .child(div().flex_none().text_color(c.text).child(verb(name)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(c.text_muted)
                                .child(target.clone()),
                        )
                        .into_any_element(),
                    Step::Thought {
                        id: thought,
                        text,
                        started,
                        ms,
                    } => {
                        // Live: the newest step of an agent still at work.
                        let live = n + 1 == tail.steps.len()
                            && self.rows[index].running()
                            && ms.is_none()
                            && started.is_some();
                        let took = if live {
                            started.map(|at| now() - at)
                        } else {
                            *ms
                        };
                        let open = tail.open_thoughts.contains(thought);
                        let (agent, key) = (id.to_owned(), thought.clone());
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w_full()
                            .gap(t.space.s1)
                            .child(
                                div()
                                    .id(("thought", index * OPEN + n))
                                    .debug_selector(move || format!("thought-{n}"))
                                    .flex()
                                    .items_center()
                                    .gap(t.space.s1h)
                                    .cursor_pointer()
                                    .text_color(c.text_muted)
                                    .active(|d| d.text_color(c.text))
                                    .child(
                                        slot.child(
                                            ui::chevron(
                                                SharedString::from(format!("arrow-{id}-{thought}")),
                                                open,
                                            )
                                            .size(theme::icon::SM),
                                        ),
                                    )
                                    .child(if live { "Thinking…" } else { "Thought" })
                                    .children(took.map(|ms| {
                                        div().text_color(c.text_subtle).child(clock(ms))
                                    }))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if let Some(child) = s.children.get_mut(&agent) {
                                            if !child.tail.open_thoughts.remove(&key) {
                                                child.tail.open_thoughts.insert(key.clone());
                                            }
                                            cx.notify();
                                        }
                                    })),
                            )
                            .when(open, |d| {
                                d.child(
                                    div()
                                        .pl(t.space.s5)
                                        .text_color(c.text_muted)
                                        .child(text.clone()),
                                )
                            })
                            .into_any_element()
                    }
                    Step::Said { text, .. } => div()
                        .flex_none()
                        .w_full()
                        .line_clamp(3)
                        .child(text.clone())
                        .into_any_element(),
                    Step::Parent { text, waiting, .. } => line
                        .items_start()
                        .child(
                            div()
                                .flex_none()
                                .text_color(c.text_subtle)
                                .child(if *waiting { "Waiting" } else { "From parent" }),
                        )
                        .child(div().flex_1().min_w_0().line_clamp(3).child(text.clone()))
                        .into_any_element(),
                }
            })
            .collect::<Vec<_>>();
        let earlier = skip + tail.dropped;
        let key = id.to_owned();
        let toggle = (earlier > 0 || tail.more).then(|| {
            let words = if tail.more {
                "Show less".to_string()
            } else {
                format!(
                    "Show more · {earlier} earlier step{}",
                    if earlier == 1 { "" } else { "s" }
                )
            };
            div().flex_none().child(
                ui::button(("tail-more", index), words, ui::ButtonKind::Ghost, cx).on_click(
                    cx.listener(move |s, _, _, cx| {
                        if let Some(child) = s.children.get_mut(&key) {
                            child.tail.more = !child.tail.more;
                            child.tail.scroll.scroll_to_bottom();
                            cx.notify();
                        }
                    }),
                ),
            )
        });
        let height = if tail.more {
            theme::BLOCK_MAX_HEIGHT * 2.
        } else {
            theme::BLOCK_MAX_HEIGHT
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space.s1)
            .w_full()
            .min_w_0()
            .text_role(Role::Tool, cx)
            .child(crate::fit(
                ("tail-bar", index),
                div()
                    .id(("tail", index))
                    .debug_selector(move || format!("tail-{index}"))
                    .aria_label(SharedString::from(format!("{label}, live")))
                    .flex()
                    .flex_col()
                    .gap(t.space.s1h)
                    .max_h(height)
                    .overflow_y_scroll()
                    .track_scroll(&tail.scroll)
                    .pr(theme::SCROLLBAR_WIDTH)
                    .children(rows),
                &tail.scroll,
            ))
            .children(toggle)
            .into_any_element()
    }
}

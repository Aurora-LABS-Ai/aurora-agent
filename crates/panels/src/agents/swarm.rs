//! Every message between the main agent and an agent, read from the agent's
//! own conversation (today's `lib/subagents/swarm.ts`). An agent only ever
//! talks to the main agent.
use super::model::{clip, flat, report_line, string, Agent};
use super::saved::Line;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Brief,
    Message,
    Question,
    Reply,
    Report,
    Failed,
    Stopped,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Brief => "Brief",
            Self::Message => "Message",
            Self::Question => "Question",
            Self::Reply => "Reply",
            Self::Report => "Report",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Msg {
    pub id: String,
    pub at: i64,
    /// Sent by the agent to the main agent; otherwise the other way round.
    pub from_agent: bool,
    pub kind: Kind,
    pub text: String,
}

const TEXT: usize = 600;

/// Messages kept per agent; a long run cannot grow without end.
const KEPT: usize = 500;

#[derive(Default)]
pub struct Exchanges {
    pub list: Vec<Msg>,
    calls: HashSet<String>,
    /// What the main agent already said: the file and the live stream both
    /// carry it.
    said: HashSet<String>,
    question_open: bool,
    briefed: bool,
}

impl Exchanges {
    fn push(&mut self, id: String, at: i64, from_agent: bool, kind: Kind, text: &str) {
        if self.list.len() >= KEPT {
            self.list.remove(0);
        }
        self.list.push(Msg {
            id,
            at,
            from_agent,
            kind,
            text: clip(text, TEXT),
        });
    }

    /// The first thing the main agent said is the brief; later ones are a
    /// reply when a question is open.
    pub fn from_main(&mut self, agent: &Agent, id: String, at: i64, text: &str) {
        let text = flat(text);
        if !self.briefed {
            self.briefed = true;
            self.said.insert(text.clone());
            let text = if text.is_empty() {
                agent.description.clone()
            } else {
                text
            };
            let at = if agent.started_at_ms > 0 {
                agent.started_at_ms
            } else {
                at
            };
            self.push(
                format!("{}-brief", agent.agent_id),
                at,
                false,
                Kind::Brief,
                &text,
            );
            return;
        }
        if text.is_empty() || !self.said.insert(text.clone()) {
            return;
        }
        let kind = if std::mem::take(&mut self.question_open) {
            Kind::Reply
        } else {
            Kind::Message
        };
        self.push(id, at, false, kind, &text);
    }

    /// A tool call that is a message: `message_parent` or `submit_report`.
    pub fn call(&mut self, id: &str, at: i64, name: &str, args: &Value) {
        let (kind, text) = match name {
            "message_parent" => (
                match string(args, "kind") {
                    "question" => Kind::Question,
                    "reply" => Kind::Reply,
                    _ => Kind::Message,
                },
                flat(string(args, "message")),
            ),
            "submit_report" => {
                let summary = flat(string(args, "summary"));
                (
                    Kind::Report,
                    if summary.is_empty() {
                        report_line(string(args, "report"))
                    } else {
                        summary
                    },
                )
            }
            _ => return,
        };
        // A call still being written has no words yet.
        if text.is_empty() || !self.calls.insert(id.to_owned()) {
            return;
        }
        if name == "message_parent" {
            self.question_open = kind == Kind::Question;
        }
        self.push(id.to_owned(), at, true, kind, &text);
    }

    pub fn read(&mut self, agent: &Agent, lines: &[Line]) {
        for line in lines {
            match line {
                Line::Main { id, at, text } => self.from_main(agent, id.clone(), *at, text),
                Line::Call {
                    id, at, name, args, ..
                } => self.call(id, *at, name, args),
                _ => {}
            }
        }
    }

    /// The whole list as shown: with a brief even when nothing could be read,
    /// and how the run ended.
    pub fn all(&self, agent: &Agent) -> Vec<Msg> {
        let mut list = self.list.clone();
        let brief = format!("{}-brief", agent.agent_id);
        if !self.briefed && agent.started_at_ms > 0 {
            list.insert(
                0,
                Msg {
                    id: brief,
                    at: agent.started_at_ms,
                    from_agent: false,
                    kind: Kind::Brief,
                    text: clip(&agent.description, TEXT),
                },
            );
        }
        let ending = match agent.status.as_str() {
            "failed" => {
                let error = flat(agent.error.as_deref().unwrap_or_default());
                Some((
                    "failed",
                    Kind::Failed,
                    if error.is_empty() {
                        "Failed".into()
                    } else {
                        error
                    },
                ))
            }
            "killed" => Some(("stopped", Kind::Stopped, "Stopped".into())),
            "completed" if !list.iter().any(|m| m.from_agent && m.kind == Kind::Report) => {
                let line = report_line(agent.result.as_deref().unwrap_or_default());
                (!line.is_empty()).then_some(("result", Kind::Report, line))
            }
            _ => None,
        };
        if let (Some(at), Some((suffix, kind, text))) = (agent.ended_at_ms, ending) {
            list.push(Msg {
                id: format!("{}-{suffix}", agent.agent_id),
                at,
                from_agent: true,
                kind,
                text: clip(&text, TEXT),
            });
        }
        list.sort_by_key(|m| m.at);
        list
    }
}

/// The run's span: the first start to now while any agent works, else to the
/// last end.
pub fn span(agents: &[Agent], now: i64) -> (i64, i64, bool) {
    let Some(start) = agents.iter().map(|a| a.started_at_ms).min() else {
        return (now, now, false);
    };
    let live = agents.iter().any(Agent::running);
    let end = if live {
        now
    } else {
        agents
            .iter()
            .map(|a| a.ended_at_ms.unwrap_or(a.started_at_ms))
            .max()
            .unwrap_or(start)
    };
    (start, end.max(start + 1_000), live)
}

#[cfg(test)]
mod tests {
    use super::{span, Exchanges, Kind};
    use crate::agents::model::{Agent, State};
    use crate::agents::saved::Line;
    use serde_json::json;

    fn agent() -> Agent {
        Agent {
            agent_id: "a1".into(),
            description: "Trace campaign visibility".into(),
            status: "completed".into(),
            started_at_ms: 1_000,
            ended_at_ms: Some(162_000),
            ..Default::default()
        }
    }

    fn main(id: &str, at: i64, text: &str) -> Line {
        Line::Main {
            id: id.into(),
            at,
            text: text.into(),
        }
    }

    fn call(id: &str, at: i64, name: &str, args: serde_json::Value) -> Line {
        Line::Call {
            id: id.into(),
            at,
            name: name.into(),
            args,
            result: None,
        }
    }

    fn kinds(exchanges: &Exchanges, agent: &Agent) -> Vec<(Kind, bool)> {
        exchanges
            .all(agent)
            .iter()
            .map(|m| (m.kind, m.from_agent))
            .collect()
    }

    #[test]
    fn brief_question_reply_and_report_in_order() {
        let mut ex = Exchanges::default();
        ex.read(
            &agent(),
            &[
                main("u1", 2_000, "Trace how campaigns\n become visible."),
                call("q1", 101_000, "grep", json!({})),
                call(
                    "q2",
                    101_000,
                    "message_parent",
                    json!({"message": "Both gates?", "kind": "question"}),
                ),
                main("inj", 113_000, "Both. Cite each."),
                call(
                    "r1",
                    161_000,
                    "submit_report",
                    json!({"summary": "Two gates disagree.", "report": "## Long"}),
                ),
                // The same words again, from the live copy.
                main("inj-live", 114_000, "Both. Cite each."),
            ],
        );
        assert_eq!(
            kinds(&ex, &agent()),
            [
                (Kind::Brief, false),
                (Kind::Question, true),
                (Kind::Reply, false),
                (Kind::Report, true)
            ]
        );
        assert_eq!(
            ex.all(&agent())[0].text,
            "Trace how campaigns become visible."
        );
    }

    #[test]
    fn endings_come_from_the_record() {
        let empty = Exchanges::default();
        let failed = Agent {
            status: "failed".into(),
            error: Some("Provider returned 429".into()),
            ..agent()
        };
        assert_eq!(
            empty.all(&failed).last().unwrap().text,
            "Provider returned 429"
        );
        let stopped = Agent {
            status: "killed".into(),
            ..agent()
        };
        assert_eq!(empty.all(&stopped).last().unwrap().kind, Kind::Stopped);
        let silent = Agent {
            result: Some("Found it.\n\nThe rest.".into()),
            ..agent()
        };
        assert_eq!(empty.all(&silent).last().unwrap().text, "Found it.");
        let running = Agent {
            status: "running".into(),
            ended_at_ms: None,
            ..agent()
        };
        assert_eq!(kinds(&empty, &running), [(Kind::Brief, false)]);
    }

    #[test]
    fn span_and_state_follow_the_run() {
        let running = Agent {
            status: "running".into(),
            ended_at_ms: None,
            ..agent()
        };
        assert_eq!(span(&[agent(), running], 300_000), (1_000, 300_000, true));
        assert_eq!(span(&[agent()], 300_000), (1_000, 162_000, false));
        assert_eq!(agent().state(0), State::NotStarted);
        assert_eq!(agent().state(60_000), State::Running);
        assert_eq!(agent().state(162_000), State::Completed);
    }
}

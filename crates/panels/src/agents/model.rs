//! What the engine sends about an agent, and how its numbers are written.
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Usage {
    pub tool_calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub duration_ms: i64,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Agent {
    pub agent_id: String,
    pub name: Option<String>,
    pub description: String,
    pub model: Option<String>,
    pub status: String,
    pub agent_type: String,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub context_tokens: Option<u64>,
    pub usage: Usage,
    pub turn_id: Option<String>,
}

/// How an agent stood at a moment of the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    NotStarted,
    Running,
    Completed,
    Failed,
    Stopped,
}

impl Agent {
    pub fn label(&self) -> &str {
        self.name
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.description)
    }

    pub fn running(&self) -> bool {
        self.status == "running"
    }

    pub fn state(&self, at: i64) -> State {
        if at < self.started_at_ms {
            return State::NotStarted;
        }
        if self.running() || self.ended_at_ms.is_some_and(|end| end > at) {
            return State::Running;
        }
        match self.status.as_str() {
            "failed" => State::Failed,
            "killed" => State::Stopped,
            _ => State::Completed,
        }
    }

    /// Live while running, the recorded total after.
    pub fn elapsed(&self, now: i64) -> i64 {
        if self.running() {
            return (now - self.started_at_ms).max(0);
        }
        if self.usage.duration_ms > 0 {
            return self.usage.duration_ms;
        }
        (self.ended_at_ms.unwrap_or(self.started_at_ms) - self.started_at_ms).max(0)
    }

    pub fn model_name(&self) -> Option<&str> {
        let model = self.model.as_deref()?;
        Some(model.split_once(':').map_or(model, |(_, name)| name))
    }
}

pub fn now() -> i64 {
    time::OffsetDateTime::now_utc()
        .unix_timestamp_nanos()
        .div_euclid(1_000_000) as i64
}

/// `40s`, `2m 14s`, `1h 5m`: how long something ran.
pub fn clock(ms: i64) -> String {
    let total = ms.max(0) / 1000;
    match (total / 3600, total / 60 % 60, total % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s:02}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

/// `1:05`: a moment counted from the run's start.
pub fn moment(start: i64, at: i64) -> String {
    let total = ((at - start).max(0) + 500) / 1000;
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
    } else {
        format!("{}:{:02}", total / 60, total % 60)
    }
}

/// `4.2K`, as today's context figures.
pub fn tokens(n: u64) -> String {
    for (size, suffix) in [(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")] {
        if n >= size {
            let text = format!("{:.1}", n as f64 / size as f64);
            return format!("{}{suffix}", text.strip_suffix(".0").unwrap_or(&text));
        }
    }
    n.to_string()
}

pub fn clip(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s.to_owned(),
    }
}

/// One line, whatever it was written as.
pub fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn string<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

/// A result's first paragraph as a plain sentence, without markdown marks.
pub fn report_line(result: &str) -> String {
    let lead = result.trim().split("\n\n").next().unwrap_or_default();
    let lines: Vec<&str> = lead
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let line = line.trim_start_matches('#');
            let line = ["- ", "* ", "+ ", "> "]
                .iter()
                .find_map(|m| line.trim_start().strip_prefix(m))
                .unwrap_or(line);
            let digits = line
                .trim_start()
                .trim_start_matches(|c: char| c.is_ascii_digit());
            digits
                .strip_prefix(". ")
                .filter(|_| digits.len() < line.trim_start().len())
                .unwrap_or(line)
        })
        .collect();
    flat(
        &lines
            .join(" ")
            .replace("**", "")
            .replace("__", "")
            .replace('`', ""),
    )
}

#[cfg(test)]
mod tests {
    use super::{clock, moment, report_line, tokens};

    #[test]
    fn times_counts_and_report_lines_read_as_today() {
        assert_eq!(
            (clock(40_000), clock(134_000), clock(3_900_000)),
            ("40s".into(), "2m 14s".into(), "1h 5m".into())
        );
        assert_eq!(
            (moment(0, 74_400), moment(0, 3_725_000)),
            ("1:14".into(), "1:02:05".into())
        );
        assert_eq!(
            (tokens(950), tokens(4_200), tokens(2_000_000)),
            ("950".into(), "4.2K".into(), "2M".into())
        );
        assert_eq!(
            report_line("## Found **two** gates\n- in `campaigns.go`\n\nMore."),
            "Found two gates in campaigns.go"
        );
    }
}

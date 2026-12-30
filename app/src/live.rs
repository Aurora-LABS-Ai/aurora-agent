//! The live status line: what the open chat's running turn is doing, as
//! `2 of 4 · Building the screen · Edit view.rs · 1m 5s`
//! (`components/composer-rail/live-status.ts`). Shown in the title or under the
//! message box, as saved.

use aurora_chat_model::{ChatEvent, Item, ToolStatus};
use aurora_transcript::tool_title;

/// What a turn is doing, as far as its events tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Activity {
    /// When the turn started, in milliseconds.
    pub started_ms: i64,
    pub doing: Option<String>,
}

impl Activity {
    /// Take in one event of this turn.
    pub fn follow(&mut self, event: &ChatEvent) {
        let ChatEvent::ItemUpsert { item, .. } = event else {
            return;
        };
        match item {
            Item::Tool { name, summary, status, call, .. } => {
                if matches!(status, ToolStatus::Running) {
                    let title = tool_title(&call.tool, name);
                    self.doing = Some(if summary.is_empty() {
                        title
                    } else {
                        format!("{title} {summary}")
                    });
                }
            }
            Item::Thinking { .. } => self.doing = Some("Thinking".into()),
            Item::Assistant { .. } => self.doing = Some("Writing the answer".into()),
            _ => {}
        }
    }
}

/// "45s", "1m 5s", "2h 3m".
pub fn elapsed(ms: i64) -> String {
    let seconds = ms / 1000;
    match seconds {
        ..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// The line, from the checklist's step, the activity and the clock. `None`
/// when there is nothing to say yet.
pub fn line(step: Option<String>, activity: &Activity, now_ms: i64) -> Option<String> {
    let since = now_ms - activity.started_ms;
    let clock = (activity.started_ms > 0 && since >= 1000).then(|| elapsed(since));
    let parts: Vec<String> = [step, activity.doing.clone(), clock].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_activity_and_clock_in_that_order() {
        let activity = Activity { started_ms: 1_000, doing: Some("Read a.rs".into()) };
        assert_eq!(
            line(Some("2 of 4 · Testing".into()), &activity, 66_000).as_deref(),
            Some("2 of 4 · Testing · Read a.rs · 1m 5s")
        );
        assert_eq!(line(None, &activity, 1_400).as_deref(), Some("Read a.rs"));
        assert_eq!(line(None, &Activity::default(), 5_000), None);
    }

    #[test]
    fn times_read_as_today() {
        assert_eq!(elapsed(45_900), "45s");
        assert_eq!(elapsed(3_780_000), "1h 3m");
    }
}

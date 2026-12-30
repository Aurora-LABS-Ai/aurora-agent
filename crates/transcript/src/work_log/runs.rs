//! A command that runs in the background: its call has its answer, the command
//! itself may still be at work. The row says which, for as long as it is so.

use std::collections::HashMap;

use super::model::Call;
use super::outcome::Outcome;
use super::results::{json, string};
use super::steps::{Line, Mark};

/// What the window's list of background runs says about one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Running,
    /// Ended by itself, with its exit code when there is one.
    Ended(Option<i64>),
    /// The person or the agent stopped it.
    Stopped,
}

/// The run a call started or was turned into, by its id.
pub(crate) fn run_of(call: &Call) -> Option<String> {
    // Asked for every row of every frame, and a result can be long: it is only
    // read when it can be one.
    let may_be = call.tool == "shell_spawn"
        || call.tool == "shell_execute" && call.result.as_deref().is_some_and(|text| text.contains("\"detached\""));
    if !may_be {
        return None;
    }
    let result = json(call.result.as_deref())?;
    let detached = result.get("detached").and_then(serde_json::Value::as_bool) == Some(true);
    (detached || call.tool == "shell_spawn")
        .then(|| string(&result, "processId").map(str::to_string))
        .flatten()
}

/// Say on the row what became of the run.
pub(crate) fn tell(line: &mut Line, call: &Call, runs: &HashMap<String, RunState>) {
    let Some(run) = run_of(call) else { return };
    let (mark, words) = match runs.get(&run) {
        Some(RunState::Running) => (Mark::Away, "Running in the background".to_string()),
        Some(RunState::Ended(Some(code))) if *code != 0 => {
            (Mark::Failed, format!("Ran in the background \u{b7} exit {code}"))
        }
        Some(RunState::Ended(Some(code))) => (Mark::Done, format!("Ran in the background \u{b7} exit {code}")),
        Some(RunState::Ended(None)) => (Mark::Done, "Ran in the background".to_string()),
        Some(RunState::Stopped) => (Mark::None, "Stopped in the background".to_string()),
        // No longer listed: only what the call itself says is known.
        None if call.tool == "shell_spawn" => return,
        None => (Mark::None, "Moved to the background".to_string()),
    };
    line.mark = mark;
    line.outcome = Some(Outcome::Words(words));
    // The time would be how long Aurora waited, not how long the command took.
    line.time = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work_log::steps::call_line;

    fn moved() -> Call {
        Call {
            id: "c".into(),
            tool: "shell_execute".into(),
            args: r#"{"command":"pnpm dev"}"#.into(),
            result: Some(r#"{"success":true,"detached":true,"processId":"c","stdout":"ready"}"#.into()),
            started_ms: Some(1_000),
            ended_ms: Some(15_000),
            ..Call::default()
        }
    }

    fn said(state: Option<RunState>) -> (bool, String) {
        let call = moved();
        let runs = state.map(|state| ("c".to_string(), state)).into_iter().collect();
        let mut line = call_line(&call);
        tell(&mut line, &call, &runs);
        assert_eq!(line.time, None);
        let Some(Outcome::Words(words)) = line.outcome else { panic!("nothing is said") };
        (matches!(line.mark, Mark::Done), words)
    }

    #[test]
    fn a_command_still_running_is_never_ticked_off() {
        assert_eq!(said(Some(RunState::Running)), (false, "Running in the background".into()));
        assert_eq!(said(None), (false, "Moved to the background".into()));
        assert_eq!(said(Some(RunState::Stopped)), (false, "Stopped in the background".into()));
        assert_eq!(said(Some(RunState::Ended(Some(1)))), (false, "Ran in the background \u{b7} exit 1".into()));
        assert_eq!(said(Some(RunState::Ended(Some(0)))), (true, "Ran in the background \u{b7} exit 0".into()));
    }

    #[test]
    fn an_ordinary_command_is_left_as_it_is() {
        let call = Call { result: Some(r#"{"success":true,"exitCode":0,"processId":"c"}"#.into()), ..moved() };
        let mut line = call_line(&call);
        tell(&mut line, &call, &HashMap::new());
        assert!(matches!(line.mark, Mark::Done) && line.outcome.is_none());
    }
}

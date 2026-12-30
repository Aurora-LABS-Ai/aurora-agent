//! What the start screen shows, read once from Aurora's own files: the
//! project's name and branch, the model a new chat starts on, Agent or Plan,
//! and the starter rows.
//!
//! The same sources as the window's home screen: the model from Settings
//! (`selectedModel`, via the CLI's catalogue), the mode from Settings, the rows
//! Aurora last wrote for this project (`starter-prompts.json`), and when there
//! are none, the window's four fixed rows (`workspace-starter-prompts.ts`).

use std::path::Path;

use crate::cli_delegate::catalog::Catalog;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Agent,
    Plan,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Agent => "Agent",
            Self::Plan => "Plan",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::Agent => Self::Plan,
            Self::Plan => Self::Agent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Starter {
    pub kind: String,
    pub title: String,
    pub prompt: String,
}

/// The model a chat's next message runs on, as the box shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelLine {
    /// `provider:key`, the form a conversation records its model in.
    pub selection: String,
    /// "DeepSeek V4.1 Flash".
    pub name: String,
    /// Its thinking setting ("High"), when it has one.
    pub effort: Option<String>,
    /// How many tokens it reads at once, for the "how full" figure.
    pub context_window: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct HomeData {
    pub path: String,
    /// The model a new chat starts on (Settings'), or why there is none, said
    /// on screen in its place.
    pub model: Result<ModelLine, String>,
    pub mode: Mode,
    pub starters: Vec<Starter>,
}

impl HomeData {
    pub fn load(workspace: &Path) -> Self {
        let mode = crate::db::Database::open_headless()
            .ok()
            .and_then(|db| db.settings().get_app_settings().ok())
            .map(|s| if s.agent_execution_mode == "plan" { Mode::Plan } else { Mode::Agent })
            .unwrap_or(Mode::Agent);
        Self {
            path: workspace.display().to_string(),
            model: model_line(None),
            mode,
            starters: starters(workspace),
        }
    }
}

/// The model line for `selection` (`provider:key`), or for Settings' model
/// when `None`. A selection that names no row any more reads as Settings'
/// model, which is what the engine falls back to when the turn runs.
pub fn model_line(selection: Option<&str>) -> Result<ModelLine, String> {
    let catalog = Catalog::load().map_err(|error| error.to_string())?;
    let entry = selection
        .and_then(|pin| catalog.entries.iter().find(|entry| entry.pin() == pin))
        .or_else(|| catalog.selected_entry())
        .ok_or_else(|| "No model picked yet: Ctrl+K lists them".to_string())?;
    let (effort, resolved_window) = thinking_and_window(&entry.pin());
    Ok(ModelLine {
        selection: entry.pin(),
        name: entry.display_name().to_string(),
        effort,
        context_window: resolved_window.or_else(|| entry.context_window.and_then(|w| u32::try_from(w).ok())).filter(|w| *w > 0),
    })
}

/// How hard the model thinks and how much it reads at once, as the next turn
/// will send it: resolved by the engine's own model lookup
/// (`turn_build::provider::resolve_turn_model`), so the label is what goes
/// out, not a guess from the row.
fn thinking_and_window(selection: &str) -> (Option<String>, Option<u32>) {
    use crate::agent_runtime::turn_build::provider::{resolve_turn_model, EngineModelFacts, ProviderRows, TurnModelInputs};
    let resolved = (|| {
        let db = crate::db::Database::open_headless().ok()?;
        let settings = db.settings().get_app_settings().ok()?;
        let db: std::sync::Arc<dyn crate::db::DatabaseAccess> = std::sync::Arc::new(std::sync::Mutex::new(db));
        let rows = ProviderRows::load(&db).ok()?;
        resolve_turn_model(
            &rows,
            TurnModelInputs {
                selection,
                selected_model: &settings.selected_model,
                compaction_model: "",
                thinking_preference: settings.thinking_enabled,
                facts: &EngineModelFacts::default(),
            },
        )
        .ok()?
    })();
    match resolved {
        Some(model) => (model.provider_config.reasoning.as_ref().and_then(effort_words), Some(model.context_window)),
        None => (None, None),
    }
}

/// "2h", "3d", or a date: how long ago a chat was last used.
pub fn ago(updated_at: &str, now: chrono::DateTime<chrono::Utc>) -> String {
    let Ok(at) = chrono::DateTime::parse_from_rfc3339(updated_at) else {
        return String::new();
    };
    let at = at.with_timezone(&chrono::Utc);
    let minutes = (now - at).num_minutes();
    match minutes {
        i64::MIN..=0 => "now".to_string(),
        1..=59 => format!("{minutes}m"),
        60..=1_439 => format!("{}h", minutes / 60),
        1_440..=10_079 => format!("{}d", minutes / 1_440),
        _ => at.with_timezone(&chrono::Local).format("%-d %b").to_string(),
    }
}

/// The picker's words for a reasoning setting.
fn effort_words(reasoning: &crate::agent_runtime::api_client::ReasoningConfig) -> Option<String> {
    use crate::agent_runtime::api_client::ReasoningControl;
    if !reasoning.enabled {
        return (reasoning.control != ReasoningControl::None).then(|| "Thinking off".to_string());
    }
    match reasoning.control {
        ReasoningControl::None => None,
        ReasoningControl::Toggle => Some("Thinking".to_string()),
        ReasoningControl::Budget => Some(match reasoning.budget_tokens {
            Some(tokens) if tokens >= 1_000 => format!("Thinking {}k", tokens / 1_000),
            Some(tokens) => format!("Thinking {tokens}"),
            None => "Thinking".to_string(),
        }),
        ReasoningControl::Effort => Some(match reasoning.effort.as_deref()? {
            "xhigh" => "Extra high".to_string(),
            "none" => "No thinking".to_string(),
            other => {
                let mut c = other.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        }),
    }
}


fn starters(workspace: &Path) -> Vec<Starter> {
    let project_dir = crate::paths::projects_dir().join(crate::agent_runtime::project_dir::slug(workspace));
    match crate::starter_prompts::store::read(&project_dir) {
        Some(cached) => cached
            .rows
            .into_iter()
            .map(|row| Starter { kind: row.kind, title: row.title, prompt: row.prompt })
            .collect(),
        None => fixed_starters(),
    }
}

/// The window's four rows for a project with nothing written for it yet.
fn fixed_starters() -> Vec<Starter> {
    let row = |kind: &str, title: &str, prompt: &str| Starter {
        kind: kind.into(),
        title: title.into(),
        prompt: prompt.into(),
    };
    vec![
        row(
            "architecture",
            "Explain how this codebase is organized",
            "Explain the architecture of this workspace, identify the main entry points, and summarize how the important pieces fit together.",
        ),
        row(
            "review",
            "Find likely bugs, risky areas, and missing validation",
            "Review this workspace for likely bugs, risky areas, and missing validation. Prioritize the highest-impact findings first.",
        ),
        row(
            "plan",
            "Plan the next high-impact improvement",
            "Propose the next high-impact improvement for this workspace, then outline the files and implementation steps involved.",
        ),
        row(
            "tests",
            "Identify the most important missing tests",
            "Identify the most important untested flows in this workspace and propose a focused test plan before writing tests.",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_effort_reads_like_the_picker() {
        use crate::agent_runtime::api_client::{ReasoningConfig, ReasoningControl};
        let r = |enabled, control, effort: Option<&str>, budget| ReasoningConfig {
            enabled,
            control,
            effort: effort.map(str::to_string),
            budget_tokens: budget,
            ..Default::default()
        };
        assert_eq!(effort_words(&r(true, ReasoningControl::Effort, Some("high"), None)).as_deref(), Some("High"));
        assert_eq!(effort_words(&r(true, ReasoningControl::Effort, Some("xhigh"), None)).as_deref(), Some("Extra high"));
        assert_eq!(effort_words(&r(true, ReasoningControl::Budget, None, Some(16_000))).as_deref(), Some("Thinking 16k"));
        assert_eq!(effort_words(&r(false, ReasoningControl::Toggle, None, None)).as_deref(), Some("Thinking off"));
        assert_eq!(effort_words(&r(false, ReasoningControl::None, None, None)), None, "a model that cannot think says nothing");
    }

    #[test]
    fn a_chats_age_reads_short() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-10T12:00:00Z").unwrap().with_timezone(&chrono::Utc);
        assert_eq!(ago("2026-12-10T11:59:40Z", now), "now");
        assert_eq!(ago("2026-12-10T11:18:00Z", now), "42m");
        assert_eq!(ago("2026-12-10T09:00:00+00:00", now), "3h");
        assert_eq!(ago("2026-12-07T12:00:00Z", now), "3d");
        assert!(ago("2026-11-02T12:00:00Z", now).ends_with("Nov"), "older than a week: its date");
        assert_eq!(ago("not a date", now), "");
    }

    #[test]
    fn a_project_with_no_rows_gets_the_windows_four() {
        let rows = fixed_starters();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].title, "Explain how this codebase is organized");
    }
}

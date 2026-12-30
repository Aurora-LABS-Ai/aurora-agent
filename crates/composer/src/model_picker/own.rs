//! Reasoning, thinking and Fast as this window keeps them: its own file, never
//! the provider rows, which belong to today's Aurora. They travel with each
//! turn (`EngineTurn.values`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use aurora_models::picker::PickerModel;
use aurora_models::Reasoning;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const FILE: &str = "model-choices.json";

/// What the person chose for one model row. Absent: the row's saved value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Chosen {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
}

impl Chosen {
    /// The reasoning a choice in the list stands for.
    pub fn of(next: &Reasoning) -> Self {
        let on = next.enabled != Some(false);
        let default = next.default.as_ref().filter(|_| on);
        Self {
            thinking: Some(on),
            effort: default.filter(|_| next.kind == "effort").and_then(Value::as_str).map(str::to_string),
            budget_tokens: default
                .filter(|_| next.kind == "budget")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok()),
            fast: None,
        }
    }

    /// Only what the row still offers: a model changed since the choice was
    /// made must not have its turn refused for it.
    fn offered(&self, row: &PickerModel) -> Self {
        let reasoning = row.reasoning.as_ref();
        let kind = reasoning.map(|r| r.kind.as_str());
        let cannot_stop = reasoning.is_some_and(|r| r.toggleable == Some(false));
        Self {
            effort: self.effort.clone().filter(|effort| {
                kind == Some("effort")
                    && reasoning.and_then(|r| r.levels.as_ref()).is_some_and(|levels| levels.contains(effort))
            }),
            thinking: self.thinking.filter(|on| reasoning.is_some() && (*on || !cannot_stop)),
            budget_tokens: self.budget_tokens.filter(|budget| {
                kind == Some("budget") && row.max_output_tokens.is_none_or(|room| i64::from(*budget) < room)
            }),
            fast: self.fast,
        }
    }

    /// `row` as it will run: the saved one with the choice over it.
    pub fn over(&self, row: &PickerModel) -> PickerModel {
        let chosen = self.offered(row);
        let mut row = row.clone();
        if let Some(reasoning) = &mut row.reasoning {
            if let Some(on) = chosen.thinking {
                reasoning.enabled = Some(on);
            }
            if let Some(effort) = chosen.effort {
                reasoning.default = Some(Value::from(effort));
            }
            if let Some(budget) = chosen.budget_tokens {
                reasoning.default = Some(Value::from(budget));
            }
        }
        row
    }

    /// The `values` of a turn on `row`; `None` when nothing was chosen.
    pub fn for_turn(&self, row: &PickerModel, fast_offered: bool) -> Option<Value> {
        let mut chosen = self.offered(row);
        chosen.fast = chosen.fast.filter(|_| fast_offered);
        if chosen == Self::default() {
            return None;
        }
        serde_json::to_value(chosen).ok()
    }
}

/// The choices, by model row id, kept in a file of the window's own folder.
#[derive(Default)]
pub struct Own {
    file: Option<PathBuf>,
    rows: BTreeMap<String, Chosen>,
}

impl Own {
    pub fn load(folder: Option<PathBuf>) -> Self {
        let file = folder.map(|folder| folder.join(FILE));
        let rows = file
            .as_ref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|text| match serde_json::from_str(&text) {
                Ok(rows) => Some(rows),
                Err(error) => {
                    eprintln!("composer: {FILE} could not be read: {error}");
                    None
                }
            })
            .unwrap_or_default();
        Self { file, rows }
    }

    pub fn get(&self, row_id: &str) -> Chosen {
        self.rows.get(row_id).cloned().unwrap_or_default()
    }

    pub fn change(&mut self, row_id: &str, change: impl FnOnce(&mut Chosen)) -> Result<(), String> {
        change(self.rows.entry(row_id.to_string()).or_default());
        let Some(file) = &self.file else { return Ok(()) };
        let text = serde_json::to_string_pretty(&self.rows).map_err(|e| e.to_string())?;
        let draft = file.with_extension("json.new");
        file.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&draft, text))
            .and_then(|()| std::fs::rename(&draft, file))
            .map_err(|error| format!("The choice could not be kept: {error}"))
    }
}

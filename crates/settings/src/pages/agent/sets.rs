//! Named global-instruction sets (today's `values.ts` and the profile actions
//! of `agent-preferences.ts`): up to eight, at most one active, and only the
//! active one's text reaches the agent.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub(crate) const LIMIT: usize = 8;
pub(crate) const NAME_MAX: usize = 30;
pub(crate) const TEXT_MAX: usize = 4000;
/// The id the single text of older builds moves to.
const LEGACY_ID: &str = "default";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Profile {
    pub id: String,
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sets {
    pub profiles: Vec<Profile>,
    /// Empty when no set is sent.
    pub active: String,
}

pub(crate) fn clamp_name(name: &str) -> String {
    name.trim().chars().take(NAME_MAX).collect()
}

impl Sets {
    /// What the saved rows become: malformed entries dropped, the cap held, and
    /// the single text of older builds turned into an active "Default" set.
    pub fn resolve(saved: &Value, saved_active: &str, legacy_text: &str) -> Self {
        let mut profiles: Vec<Profile> = Vec::new();
        for entry in saved.as_array().into_iter().flatten() {
            let Some(id) = entry.get("id").and_then(Value::as_str).filter(|id| !id.is_empty())
            else {
                continue;
            };
            if profiles.iter().any(|p| p.id == id) {
                continue;
            }
            let name = entry.get("name").and_then(Value::as_str).map(clamp_name);
            let name = name
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Persona {}", profiles.len() + 1));
            let text = entry.get("text").and_then(Value::as_str).unwrap_or("");
            profiles.push(Profile {
                id: id.to_string(),
                name,
                text: text.to_string(),
            });
            if profiles.len() == LIMIT {
                break;
            }
        }
        if !profiles.is_empty() {
            let active = if profiles.iter().any(|p| p.id == saved_active) {
                saved_active.to_string()
            } else {
                String::new()
            };
            return Self { profiles, active };
        }
        Self {
            active: if legacy_text.trim().is_empty() {
                String::new()
            } else {
                LEGACY_ID.to_string()
            },
            profiles: vec![Profile {
                id: LEGACY_ID.to_string(),
                name: "Default".to_string(),
                text: legacy_text.to_string(),
            }],
        }
    }

    pub fn active_text(&self) -> &str {
        self.profiles
            .iter()
            .find(|p| p.id == self.active)
            .map_or("", |p| p.text.as_str())
    }

    /// A new empty set, or `None` at the cap.
    pub fn add(&mut self, id: String) -> Option<()> {
        if self.profiles.len() >= LIMIT {
            return None;
        }
        let name = format!("Persona {}", self.profiles.len() + 1);
        self.profiles.push(Profile {
            id,
            name,
            text: String::new(),
        });
        Some(())
    }

    /// An empty name keeps the old one.
    pub fn rename(&mut self, id: &str, name: &str) {
        let name = clamp_name(name);
        if let (false, Some(set)) = (name.is_empty(), self.set_mut(id)) {
            set.name = name;
        }
    }

    pub fn set_text(&mut self, id: &str, text: &str) {
        if let Some(set) = self.set_mut(id) {
            set.text = text.chars().take(TEXT_MAX).collect();
        }
    }

    /// Switching one on switches the others off.
    pub fn activate(&mut self, id: Option<&str>) {
        self.active = id
            .filter(|id| self.profiles.iter().any(|p| p.id == *id))
            .unwrap_or("")
            .to_string();
    }

    /// The last set cannot go. Deleting the active one activates none.
    pub fn remove(&mut self, id: &str) {
        if self.profiles.len() <= 1 {
            return;
        }
        let before = self.profiles.len();
        self.profiles.retain(|p| p.id != id);
        if self.profiles.len() != before && self.active == id {
            self.active.clear();
        }
    }

    fn set_mut(&mut self, id: &str) -> Option<&mut Profile> {
        self.profiles.iter_mut().find(|p| p.id == id)
    }

    /// What is saved: the list, the active id, and the single text older builds
    /// read.
    pub fn saved(&self) -> [(&'static str, Value); 3] {
        [
            ("globalInstructionProfiles", json!(self.profiles)),
            ("activeGlobalInstructionProfileId", json!(self.active)),
            ("globalInstructions", json!(self.active_text())),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Sets {
        Sets::resolve(
            &json!([
                { "id": "a", "name": "Default", "text": "alpha rules" },
                { "id": "b", "name": "Reviewer", "text": "review rules" },
            ]),
            "",
            "",
        )
    }

    #[test]
    fn creates_sets_up_to_the_cap_then_refuses() {
        let mut sets = two();
        for n in sets.profiles.len()..LIMIT {
            assert!(sets.add(format!("new-{n}")).is_some());
        }
        assert!(sets.add("one-too-many".into()).is_none());
        assert_eq!(sets.profiles.len(), LIMIT);
    }

    #[test]
    fn activation_is_exclusive_and_an_unknown_id_sends_nothing() {
        let mut sets = two();
        sets.activate(Some("a"));
        assert_eq!(sets.active_text(), "alpha rules");
        sets.activate(Some("b"));
        assert_eq!(sets.active_text(), "review rules");
        sets.activate(None);
        assert_eq!(sets.active_text(), "");
        sets.activate(Some("no-such-set"));
        assert_eq!(sets.active, "");
    }

    #[test]
    fn deleting_the_active_set_activates_none_and_one_always_stays() {
        let mut sets = two();
        sets.activate(Some("a"));
        sets.remove("a");
        assert_eq!((sets.active.as_str(), sets.profiles.len()), ("", 1));
        sets.remove("b");
        assert_eq!(sets.profiles.len(), 1);
    }

    #[test]
    fn rename_trims_caps_and_ignores_an_empty_name() {
        let mut sets = two();
        sets.rename("a", &format!("  {}  ", "x".repeat(80)));
        assert_eq!(sets.profiles[0].name.len(), NAME_MAX);
        sets.rename("a", "   ");
        assert!(!sets.profiles[0].name.is_empty());
        sets.set_text("b", "changed");
        assert_eq!(sets.profiles[0].text, "alpha rules");
        assert_eq!(sets.profiles[1].text, "changed");
    }

    #[test]
    fn the_old_single_text_becomes_one_active_set() {
        let sets = Sets::resolve(&Value::Null, "", "be brief");
        assert_eq!(sets.profiles.len(), 1);
        assert_eq!(sets.active, LEGACY_ID);
        assert_eq!(sets.active_text(), "be brief");
        assert_eq!(Sets::resolve(&Value::Null, "", "").active, "");
    }

    #[test]
    fn saved_sets_are_cleaned_and_capped() {
        let mut saved = vec![
            json!({ "id": "one", "name": "One", "text": "1" }),
            json!({ "id": "one", "name": "Duplicate id", "text": "x" }),
            json!({ "name": "No id", "text": "x" }),
            json!({ "id": "two", "name": "  ", "text": "2" }),
            json!({ "id": "three", "name": "Three", "text": 42 }),
        ];
        saved.extend((0..LIMIT - 3).map(|n| json!({ "id": format!("fill-{n}"), "name": "F" })));
        saved.push(json!({ "id": "past", "name": "Past the cap" }));
        let sets = Sets::resolve(&Value::Array(saved), "two", "legacy loses");
        assert_eq!(sets.profiles.len(), LIMIT);
        assert_eq!(
            sets.profiles[..3].iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["one", "two", "three"]
        );
        assert!(!sets.profiles.iter().any(|p| p.id == "past"));
        assert_eq!(sets.profiles[1].name, "Persona 2");
        assert_eq!(sets.profiles[2].text, "");
        assert_eq!(sets.active, "two");
        assert_eq!(
            Sets::resolve(&json!([{ "id": "one", "name": "One" }]), "gone", "").active,
            ""
        );
    }
}

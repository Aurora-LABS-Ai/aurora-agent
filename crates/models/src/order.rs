//! The order providers are listed in, and the user's categories
//! (`built-in.ts`, `provider-categories.ts`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const BUILT_IN_ORDER: [&str; 15] = [
    "anthropic", "claude-code", "antigravity", "openai-responses", "codex", "cursor", "meta",
    "opencode-go", "commandcode", "deepseek", "minimax", "kenari", "ark", "modal", "verda",
];

pub const BUILT_IN_CATEGORY: &str = "sys-built-in";
pub const CUSTOM_CATEGORY: &str = "sys-custom";
pub const CATEGORY_NAME_MAX: usize = 32;
pub const CATEGORY_COLORS: [&str; 6] = ["neutral", "accent", "added", "warning", "removed", "info"];

pub fn built_in_rank(id: &str) -> usize {
    BUILT_IN_ORDER.iter().position(|p| *p == id).unwrap_or(BUILT_IN_ORDER.len())
}

/// Shipped rows first in the page's order, then the user's in the order added.
pub fn grouped<T>(rows: impl IntoIterator<Item = T>, key: impl Fn(&T) -> (String, bool)) -> Vec<T> {
    let mut all: Vec<(usize, bool, T)> = rows
        .into_iter()
        .map(|row| {
            let (id, is_custom) = key(&row);
            let rank = if is_custom { 0 } else { built_in_rank(&id) };
            (rank, is_custom, row)
        })
        .collect();
    all.sort_by_key(|(rank, is_custom, _)| (*is_custom, *rank));
    all.into_iter().map(|(.., row)| row).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: String,
    pub name: String,
    pub color: String,
    pub order: f64,
    #[serde(default)]
    pub system: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Categories {
    pub categories: Vec<Category>,
    pub assignments: BTreeMap<String, String>,
}

fn system_categories() -> [Category; 2] {
    let system = |id: &str, name: &str, order: f64| Category {
        id: id.into(),
        name: name.into(),
        color: "neutral".into(),
        order,
        system: true,
    };
    [system(BUILT_IN_CATEGORY, "Built-in", 1_000_000.0), system(CUSTOM_CATEGORY, "Custom", 1_000_001.0)]
}

impl Default for Categories {
    fn default() -> Self {
        Self { categories: system_categories().into(), assignments: BTreeMap::new() }
    }
}

/// Trimmed, single spaced, capped; `None` when nothing is left.
pub fn category_name(raw: &str) -> Option<String> {
    let name: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(CATEGORY_NAME_MAX).collect();
    Some(name).filter(|n| !n.is_empty())
}

fn fallback(is_custom: bool) -> &'static str {
    if is_custom {
        CUSTOM_CATEGORY
    } else {
        BUILT_IN_CATEGORY
    }
}

impl Categories {
    /// Reads the stored value, dropping what is broken.
    pub fn normalize(raw: &Value) -> Self {
        let mut categories: Vec<Category> = Vec::new();
        for row in raw.get("categories").and_then(Value::as_array).into_iter().flatten() {
            let text = |k: &str| row.get(k).and_then(Value::as_str);
            let (Some(id), Some(name)) = (text("id"), text("name").and_then(category_name)) else { continue };
            if id.is_empty() || categories.iter().any(|c| c.id == id) {
                continue;
            }
            let color = text("color").filter(|c| CATEGORY_COLORS.contains(c)).unwrap_or("neutral");
            categories.push(Category {
                id: id.into(),
                name,
                color: color.into(),
                order: row.get("order").and_then(Value::as_f64).unwrap_or(0.0),
                system: false,
            });
        }
        for seed in system_categories() {
            match categories.iter_mut().find(|c| c.id == seed.id) {
                Some(found) => *found = seed,
                None => categories.push(seed),
            }
        }
        sort(&mut categories);
        let assignments = raw
            .get("assignments")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(provider, category)| {
                let category = category.as_str()?;
                categories.iter().any(|c| c.id == category).then(|| (provider.clone(), category.to_string()))
            })
            .collect();
        Self { categories, assignments }
    }

    fn user_category(&self, id: &str) -> bool {
        self.categories.iter().any(|c| c.id == id && !c.system)
    }

    fn name_taken(&self, name: &str, except: &str) -> bool {
        self.categories
            .iter()
            .any(|c| c.id != except && c.name.to_lowercase() == name.to_lowercase())
    }

    fn renumber(&mut self) {
        sort(&mut self.categories);
        let mut next = 0.0;
        for c in self.categories.iter_mut().filter(|c| !c.system) {
            c.order = next;
            next += 1.0;
        }
    }

    pub fn add(&mut self, id: String, raw_name: &str, color: &str) -> Option<String> {
        let name = category_name(raw_name)?;
        if self.name_taken(&name, "") {
            return None;
        }
        let order = self
            .categories
            .iter()
            .filter(|c| !c.system)
            .fold(-1.0f64, |max, c| max.max(c.order))
            + 1.0;
        let color = if CATEGORY_COLORS.contains(&color) { color } else { "neutral" };
        self.categories.push(Category { id: id.clone(), name, color: color.into(), order, system: false });
        self.renumber();
        Some(id)
    }

    /// False when refused: a system category, an empty name or a taken one.
    pub fn rename(&mut self, id: &str, raw_name: &str) -> bool {
        let Some(name) = category_name(raw_name) else { return false };
        if !self.user_category(id) || self.name_taken(&name, id) {
            return false;
        }
        if let Some(c) = self.categories.iter_mut().find(|c| c.id == id) {
            c.name = name;
        }
        true
    }

    pub fn recolor(&mut self, id: &str, color: &str) {
        if !CATEGORY_COLORS.contains(&color) {
            return;
        }
        if let Some(c) = self.categories.iter_mut().find(|c| c.id == id && !c.system) {
            c.color = color.into();
        }
    }

    /// Its providers go back home; nothing else is removed.
    pub fn delete(&mut self, id: &str) {
        if !self.user_category(id) {
            return;
        }
        self.assignments.retain(|_, category| category != id);
        self.categories.retain(|c| c.id != id);
        self.renumber();
    }

    pub fn shift(&mut self, id: &str, direction: i32) {
        sort(&mut self.categories);
        let user = self.categories.iter().filter(|c| !c.system).count() as i32;
        let Some(at) = self.categories.iter().position(|c| c.id == id && !c.system) else { return };
        let to = at as i32 + direction;
        if to < 0 || to >= user {
            return;
        }
        // User categories sort ahead of the system ones, so the indexes match.
        self.categories.swap(at, to as usize);
        for (i, c) in self.categories.iter_mut().filter(|c| !c.system).enumerate() {
            c.order = i as f64;
        }
    }

    /// A move to the provider's own home is stored as "unfiled".
    pub fn assign(&mut self, provider: &str, category: Option<&str>, is_custom: bool) {
        match category {
            Some(id) if id != fallback(is_custom) && self.categories.iter().any(|c| c.id == id) => {
                self.assignments.insert(provider.into(), id.into());
            }
            _ => {
                self.assignments.remove(provider);
            }
        }
    }

    pub fn of(&self, provider: &str, is_custom: bool) -> &str {
        self.assignments.get(provider).map(String::as_str).unwrap_or(fallback(is_custom))
    }

    /// The page's sections in order. An empty system category is left out.
    pub fn sections<T>(&self, rows: Vec<T>, key: impl Fn(&T) -> (String, bool)) -> Vec<(Category, Vec<T>)> {
        let mut ordered = self.categories.clone();
        sort(&mut ordered);
        let mut out: Vec<(Category, Vec<T>)> = ordered.into_iter().map(|c| (c, Vec::new())).collect();
        for row in rows {
            let (id, is_custom) = key(&row);
            let category = self.of(&id, is_custom).to_string();
            if let Some(section) = out.iter_mut().find(|(c, _)| c.id == category) {
                section.1.push(row);
            }
        }
        out.retain(|(c, rows)| !c.system || !rows.is_empty());
        out
    }
}

fn sort(categories: &mut [Category]) {
    categories.sort_by(|a, b| a.order.total_cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(state: &Categories) -> Vec<&str> {
        state.categories.iter().map(|c| c.id.as_str()).collect()
    }

    fn row(id: &str, custom: bool) -> (String, bool) {
        (id.to_string(), custom)
    }

    #[test]
    fn shipped_rows_come_first_in_the_pages_order() {
        let rows = vec![row("mine", true), row("verda", false), row("zzz", false), row("codex", false), row("other", true)];
        let got: Vec<String> = grouped(rows, |r| r.clone()).into_iter().map(|r| r.0).collect();
        assert_eq!(got, ["codex", "verda", "zzz", "mine", "other"]);
    }

    #[test]
    fn system_categories_exist_sort_last_and_cannot_change() {
        let mut state = Categories::default();
        state.add("a".into(), "Plans", "neutral");
        assert_eq!(ids(&state), ["a", BUILT_IN_CATEGORY, CUSTOM_CATEGORY]);
        assert!(!state.rename(BUILT_IN_CATEGORY, "x"));
        state.recolor(BUILT_IN_CATEGORY, "info");
        state.delete(CUSTOM_CATEGORY);
        assert_eq!(state.categories.len(), 3);
        assert_eq!(state.categories[1].color, "neutral");
    }

    #[test]
    fn names_are_checked() {
        let mut state = Categories::default();
        assert_eq!(state.add("a".into(), "   ", "neutral"), None);
        assert!(state.add("a".into(), "Coding  plans", "neutral").is_some());
        assert_eq!(state.categories[0].name, "Coding plans");
        assert_eq!(state.add("b".into(), "CODING PLANS", "neutral"), None);
        assert_eq!(category_name(&"x".repeat(50)).unwrap().chars().count(), CATEGORY_NAME_MAX);
    }

    #[test]
    fn filing_deleting_and_sections() {
        let mut state = Categories::default();
        state.add("a".into(), "Plans", "neutral");
        state.assign("codex", Some("a"), false);
        state.assign("verda", Some(BUILT_IN_CATEGORY), false);
        state.assign("meta", Some("nope"), false);
        assert_eq!(state.of("codex", false), "a");
        assert_eq!(state.assignments.len(), 1);
        state.add("b".into(), "Empty", "neutral");
        let sections = state.sections(vec![row("codex", false), row("verda", false)], |r| r.clone());
        let names: Vec<&str> = sections.iter().map(|(c, _)| c.name.as_str()).collect();
        assert_eq!(names, ["Plans", "Empty", "Built-in"]);
        state.delete("a");
        assert!(state.assignments.is_empty());
        assert_eq!(state.of("codex", false), BUILT_IN_CATEGORY);
    }

    #[test]
    fn moving_stops_at_the_ends() {
        let mut state = Categories::default();
        state.add("a".into(), "A", "neutral");
        state.add("b".into(), "B", "neutral");
        state.shift("b", -1);
        assert_eq!(ids(&state)[..2], ["b", "a"]);
        state.shift("b", -1);
        state.shift("a", 1);
        assert_eq!(ids(&state)[..2], ["b", "a"]);
    }

    #[test]
    fn a_broken_stored_value_is_survived() {
        assert_eq!(Categories::normalize(&json!(7)), Categories::default());
        let state = Categories::normalize(&json!({
            "categories": [{"id": "a", "name": "One", "color": "pink"}, {"id": "a", "name": "Two"}, {"id": "", "name": "x"}, {"id": "c"}],
            "assignments": {"p": "a", "q": "gone", "r": 3}
        }));
        assert_eq!(ids(&state), ["a", BUILT_IN_CATEGORY, CUSTOM_CATEGORY]);
        assert_eq!(state.categories[0].color, "neutral");
        assert_eq!(state.assignments.len(), 1);
    }
}

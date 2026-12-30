//! The four lists (today's `UsageLedger.tsx`): their columns, their rows, what
//! a row opens to, and sorting.

use std::collections::BTreeSet;

use super::data::{
    count, percent, tokens, usd, ModelTotal, ProjectUsage, ProviderUsage, ToolUsage,
};

/// One figure of a row: what it sorts by and how it reads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cell {
    pub value: u64,
    pub text: String,
}

fn cell(value: u64, text: String) -> Cell {
    Cell { value, text }
}

fn amount(value: u64) -> Cell {
    cell(value, tokens(value))
}

fn number(value: u64) -> Cell {
    cell(value, count(value))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Row {
    pub id: String,
    pub name: String,
    /// A quiet word after the name.
    pub note: String,
    /// One per column of the list.
    pub cells: Vec<Cell>,
    /// What the open row lists; a row with none of either does not open.
    pub facts: Vec<(&'static str, String)>,
    pub lines: Vec<String>,
}

impl Row {
    pub fn opens(&self) -> bool {
        !self.facts.is_empty() || !self.lines.is_empty()
    }

    fn value(&self, column: usize) -> u64 {
        self.cells.get(column).map_or(0, |c| c.value)
    }
}

/// Each list's columns, and the one it starts sorted by.
pub(crate) fn columns(list: &str, priced: bool) -> (&'static [&'static str], usize) {
    match list {
        "providers" => (&["Requests", "Billed", "Cache read", "Hit"], 0),
        "projects" => (&["Billed", "Cache read", "Requests", "Chats"], 0),
        "tools" => (&["Calls", "Share"], 0),
        _ if priced => (&["Billed", "Cache read", "Hit", "Requests", "Cost"], 0),
        _ => (&["Billed", "Cache read", "Hit", "Requests"], 0),
    }
}

/// Largest first unless `ascending`; equal figures read by name.
pub(crate) fn sort(rows: &mut [Row], column: usize, ascending: bool) {
    rows.sort_by(|a, b| {
        let by = a.value(column).cmp(&b.value(column));
        let by = if ascending { by } else { by.reverse() };
        by.then_with(|| a.name.cmp(&b.name))
    });
}

fn hit(cache: u64, input: u64) -> Cell {
    let rate = percent(cache, cache + input);
    cell(rate, format!("{rate}%"))
}

fn per(total: u64, requests: u64) -> String {
    tokens(total / requests.max(1))
}

/// Models merged by the name they are shown under. `providers` is `(id, name)`
/// of those still configured.
pub(crate) fn model_rows(
    models: &[ModelTotal],
    label: impl Fn(&str) -> String,
    providers: &[(String, String)],
) -> Vec<Row> {
    let mut merged: Vec<(String, Vec<String>, ModelTotal)> = Vec::new();
    for model in models {
        let name = label(&model.model);
        match merged.iter_mut().find(|(n, ..)| *n == name) {
            Some((_, keys, sum)) => {
                keys.push(model.model.clone());
                sum.requests += model.requests;
                sum.tokens += model.tokens;
                sum.input_tokens += model.input_tokens;
                sum.output_tokens += model.output_tokens;
                sum.cache_read_tokens += model.cache_read_tokens;
                sum.cost_usd += model.cost_usd;
                sum.priced_requests += model.priced_requests;
                sum.providers.extend(model.providers.iter().cloned());
            }
            None => merged.push((name, vec![model.model.clone()], model.clone())),
        }
    }
    let priced = models.iter().any(|m| m.priced_requests > 0);
    merged
        .into_iter()
        .map(|(name, keys, m)| {
            let ids: BTreeSet<&String> = m.providers.iter().collect();
            let mut known: Vec<&str> = ids
                .iter()
                .filter_map(|id| providers.iter().find(|(p, _)| p == *id))
                .map(|(_, name)| name.as_str())
                .collect();
            known.sort_unstable();
            let removed = ids.len() - known.len();
            let mut note = known.join(", ");
            if removed > 0 {
                let gap = if note.is_empty() { "" } else { " · " };
                note.push_str(&format!("{gap}{removed} removed"));
            }
            let mut cells = vec![
                amount(m.tokens),
                amount(m.cache_read_tokens),
                hit(m.cache_read_tokens, m.input_tokens),
                number(m.requests),
            ];
            let cost = if m.priced_requests > 0 {
                usd(m.cost_usd)
            } else {
                "—".into()
            };
            if priced {
                // Sorted in millionths of a dollar.
                cells.push(cell((m.cost_usd * 1e6) as u64, cost.clone()));
            }
            let mut facts = vec![
                ("Input", tokens(m.input_tokens)),
                ("Output", tokens(m.output_tokens)),
                ("Billed per request", per(m.tokens, m.requests)),
                ("Cache per request", per(m.cache_read_tokens, m.requests)),
            ];
            if m.priced_requests > 0 {
                facts.push(("Cost", cost));
                facts.push((
                    "Priced requests",
                    format!("{} of {}", count(m.priced_requests), count(m.requests)),
                ));
            } else {
                facts.push(("Cost", "No price set".into()));
            }
            Row {
                id: name.clone(),
                name,
                note,
                cells,
                facts,
                lines: keys.into_iter().map(|k| format!("Model key: {k}")).collect(),
            }
        })
        .collect()
}

/// Providers still configured, and `(how many, requests)` of the removed ones.
pub(crate) fn provider_rows(
    usage: &[ProviderUsage],
    providers: &[(String, String)],
    label: impl Fn(&str) -> String,
) -> (Vec<Row>, (u64, u64)) {
    let total: u64 = usage.iter().map(|p| p.requests).sum();
    let mut removed = (0, 0);
    let mut rows = Vec::new();
    for p in usage.iter().filter(|p| !p.provider_id.is_empty()) {
        let Some((_, name)) = providers.iter().find(|(id, _)| *id == p.provider_id) else {
            removed = (removed.0 + 1, removed.1 + p.requests);
            continue;
        };
        let billed = p.input_tokens + p.output_tokens;
        let models = match p.models.len() {
            1 => "1 model".to_string(),
            n => format!("{n} models"),
        };
        rows.push(Row {
            id: p.provider_id.clone(),
            name: name.clone(),
            note: format!("{models} · {} chats", count(p.threads)),
            cells: vec![
                number(p.requests),
                amount(billed),
                amount(p.cache_read_tokens),
                hit(p.cache_read_tokens, p.input_tokens),
            ],
            facts: vec![
                (
                    "Share of requests",
                    format!("{:.1}%", p.requests as f64 / total.max(1) as f64 * 100.0),
                ),
                (
                    "Requests per chat",
                    count((p.requests as f64 / p.threads.max(1) as f64).round() as u64),
                ),
                ("Input", tokens(p.input_tokens)),
                ("Output", tokens(p.output_tokens)),
                ("Billed per request", per(billed, p.requests)),
            ],
            lines: p
                .models
                .iter()
                .map(|m| {
                    format!(
                        "{} · {} requests · {} billed · {} cache",
                        label(&m.model),
                        count(m.requests),
                        tokens(m.input_tokens + m.output_tokens),
                        tokens(m.cache_read_tokens)
                    )
                })
                .collect(),
        });
    }
    (rows, removed)
}

pub(crate) fn project_rows(projects: &[ProjectUsage]) -> Vec<Row> {
    projects
        .iter()
        .map(|p| {
            let folder = p.root.as_deref().and_then(|root| {
                root.trim_end_matches(['/', '\\'])
                    .rsplit(['/', '\\'])
                    .next()
                    .filter(|f| !f.is_empty())
            });
            let chat = p.surface == "chat";
            let root = p.root.clone().unwrap_or_default();
            Row {
                id: if chat {
                    "chat".into()
                } else {
                    root.to_lowercase()
                },
                name: if chat {
                    "Aurora Chat".into()
                } else {
                    folder.unwrap_or("No folder recorded").into()
                },
                note: if chat { String::new() } else { root },
                cells: vec![
                    amount(p.tokens),
                    amount(p.cache_read_tokens),
                    number(p.requests),
                    number(p.threads),
                ],
                ..Row::default()
            }
        })
        .collect()
}

pub(crate) fn tool_rows(tools: &[ToolUsage]) -> Vec<Row> {
    let total: u64 = tools.iter().map(|t| t.count).sum();
    tools
        .iter()
        .map(|t| {
            let share = t.count as f64 / total.max(1) as f64 * 100.0;
            Row {
                id: t.name.clone(),
                name: t.name.clone(),
                cells: vec![number(t.count), cell(t.count, format!("{share:.1}%"))],
                ..Row::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{model_rows, provider_rows, sort, ModelTotal, ProviderUsage, Row};

    #[test]
    fn removed_providers_are_counted_not_named() {
        let usage = [
            ProviderUsage { provider_id: "a".into(), requests: 2, ..ProviderUsage::default() },
            ProviderUsage { provider_id: "gone".into(), requests: 7, ..ProviderUsage::default() },
        ];
        let known = [("a".to_string(), "Acme".to_string())];
        let (rows, removed) = provider_rows(&usage, &known, str::to_string);
        assert_eq!(rows.len(), 1);
        assert_eq!(removed, (1, 7));
        let models = [
            ModelTotal { model: "m-1".into(), providers: vec!["a".into()], tokens: 5, ..ModelTotal::default() },
            ModelTotal { model: "m.1".into(), providers: vec!["gone".into()], tokens: 6, ..ModelTotal::default() },
        ];
        let rows = model_rows(&models, |_| "M 1".into(), &known);
        assert_eq!((rows.len(), rows[0].cells[0].value), (1, 11));
        assert_eq!(rows[0].note, "Acme · 1 removed");
        assert_eq!(rows[0].lines, ["Model key: m-1", "Model key: m.1"]);
    }

    #[test]
    fn a_column_sorts_both_ways_and_ties_read_by_name() {
        let row = |name: &str, value| Row {
            name: name.into(),
            cells: vec![super::number(value)],
            ..Row::default()
        };
        let mut rows = [row("b", 1), row("a", 1), row("c", 9)];
        sort(&mut rows, 0, false);
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<String>(), "cab");
        sort(&mut rows, 0, true);
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<String>(), "abc");
    }
}

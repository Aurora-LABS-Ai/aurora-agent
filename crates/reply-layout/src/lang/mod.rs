//! The reply language (today's `ui.ts`): a whole laid-out answer in one
//! `aurora-ui` fence, one named part per line.

mod data;
mod diagram;
pub mod expr;
mod inputs;
pub mod model;
mod reader;

use std::collections::{HashMap, HashSet};

use self::expr::{read_statement, Call, Fail, Statement, Value};
use self::model::{Page, Part, PartKind, Source, Tab};
use self::reader::Reader;
use crate::text::{read_tone, split_tone, Tone};

pub use diagram::trace;

pub const LANGUAGE: &str = "aurora-ui";

const MAX_SOURCES: usize = 12;
const MAX_ROW_ITEMS: usize = 4;
const MAX_TABS: usize = 8;
const MAX_NEST_DEPTH: usize = 4;
const MAX_PARTS: usize = 40;
/// A statement still open after this many lines is broken, not long.
const MAX_STATEMENT_LINES: usize = 80;

/// Only http(s) reaches the reader's browser.
pub fn read_source(url: &str, title: Option<String>) -> Option<Source> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?;
    Some(Source {
        host: host.strip_prefix("www.").unwrap_or(host).to_string(),
        url: parsed.to_string(),
        title,
    })
}

fn link(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let title = reader.words(call.args.first());
    let url = reader.words(call.args.get(1));
    let (Some(title), Some(url)) = (title, url) else {
        reader.problem(format!("{key} — a link is Link(\"Title\", \"https://…\", \"Optional line\", \"Optional badge\")"));
        return None;
    };
    let Some(source) = read_source(&url, None) else {
        reader.problem(format!("{key} — \"{url}\" is not an http(s) address"));
        return None;
    };
    let caption = reader.words(call.args.get(2));
    let badge = reader.words(call.args.get(3));
    Some(PartKind::Link {
        title,
        source,
        caption,
        badge,
    })
}

/// Each item is a bare address or `Title | address`.
fn sources(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let mut sources = Vec::new();
    for item in reader.list(call.args.first()).unwrap_or_default() {
        let Some(row) = reader.words(Some(&item)) else {
            continue;
        };
        let (title, url) = row.rsplit_once('|').unwrap_or(("", &row));
        let (title, url) = (title.trim(), url.trim());
        let title = (!title.is_empty()).then(|| title.to_string());
        let Some(source) = read_source(url, title) else {
            reader.problem(format!("{key} — \"{url}\" is not an http(s) address"));
            continue;
        };
        if sources.len() >= MAX_SOURCES {
            reader.problem(format!("{key} — more than {MAX_SOURCES} sources"));
            break;
        }
        sources.push(source);
    }
    (!sources.is_empty()).then_some(PartKind::Sources(sources))
}

fn ratios(raw: Option<String>, count: usize) -> Option<Vec<f64>> {
    let numbers: Vec<f64> = raw?
        .split(|c: char| c == ':' || c == '/' || c == ',' || c.is_whitespace())
        .filter_map(|n| n.parse().ok())
        .filter(|n: &f64| n.is_finite() && *n > 0.0)
        .collect();
    (numbers.len() == count).then_some(numbers)
}

fn children(
    reader: &mut Reader,
    list: Option<&Value>,
    parent: &str,
    limit: usize,
    depth: usize,
) -> Vec<Part> {
    let mut out = Vec::new();
    for (i, item) in reader.list(list).unwrap_or_default().iter().enumerate() {
        if out.len() >= limit {
            reader.problem(format!("{parent} — more than {limit} child parts"));
            continue;
        }
        let key = match item {
            Value::Ref(name) => {
                if !reader.has(name) && !reader.closed {
                    continue;
                }
                name.clone()
            }
            _ => format!("{parent}[{i}]"),
        };
        out.extend(part(reader, Some(item), &key, depth + 1));
    }
    out
}

fn too_deep(reader: &mut Reader, key: &str, depth: usize) -> bool {
    if depth >= MAX_NEST_DEPTH {
        reader.problem(format!("{key} — layout nested too deeply"));
    }
    depth >= MAX_NEST_DEPTH
}

fn row(reader: &mut Reader, call: &Call, key: &str, depth: usize) -> Option<PartKind> {
    if too_deep(reader, key, depth) {
        return None;
    }
    let parts = children(reader, call.args.first(), key, MAX_ROW_ITEMS, depth);
    if parts.is_empty() {
        return None;
    }
    let written = reader.raw(call.kw(&["ratios", "ratio"]).or_else(|| call.args.get(1)));
    let ratios = ratios(written, parts.len());
    Some(PartKind::Row { parts, ratios })
}

fn tabs(reader: &mut Reader, call: &Call, key: &str, depth: usize) -> Option<PartKind> {
    if too_deep(reader, key, depth) {
        return None;
    }
    let (title, list, _) = reader.titled(&call.args);
    let mut tabs = Vec::new();
    for tab in reader.calls(list, "Tab", key) {
        if tabs.len() >= MAX_TABS {
            reader.problem(format!("{key} — more than {MAX_TABS} tabs"));
            break;
        }
        let Some(raw) = reader.words(tab.args.first()) else {
            reader.problem(format!("{key} — a tab is Tab(\"Label\", [parts])"));
            continue;
        };
        let (label, label_tone) = split_tone(&raw);
        let badge = reader.words(tab.option("badge", 2));
        let tone = read_tone(&reader.raw(tab.kw(&["tone"])).unwrap_or_default()).or(label_tone);
        let tab_key = format!("{key}:tab:{}", tabs.len());
        let parts = children(reader, tab.args.get(1), &tab_key, MAX_PARTS, depth);
        if parts.is_empty() && reader.closed {
            continue;
        }
        tabs.push(Tab {
            key: tab_key,
            label: label.to_string(),
            badge,
            tone,
            parts,
        });
    }
    (!tabs.is_empty()).then(|| PartKind::Tabs {
        title: (!title.is_empty()).then_some(title),
        tabs,
    })
}

fn section(reader: &mut Reader, call: &Call, key: &str, depth: usize) -> Option<PartKind> {
    if too_deep(reader, key, depth) {
        return None;
    }
    let (title, list, _) = reader.titled(&call.args);
    let parts = children(reader, list, key, MAX_PARTS, depth);
    if parts.is_empty() {
        return None;
    }
    let (clean, title_tone) = split_tone(&title);
    let open = reader.bool(call.kw(&["open", "defaultOpen"]));
    let collapsible = reader.bool(call.kw(&["collapsible"]));
    let subtitle = reader.words(call.kw(&["subtitle"]));
    let badge = reader.words(call.kw(&["badge"]));
    let tone = read_tone(&reader.raw(call.kw(&["tone"])).unwrap_or_default()).or(title_tone);
    Some(PartKind::Section {
        title: if clean.is_empty() {
            "Details".into()
        } else {
            clean.to_string()
        },
        subtitle,
        badge,
        tone,
        open: open.unwrap_or(true),
        collapsible: collapsible.unwrap_or(open.is_some()),
        parts,
    })
}

fn callout(reader: &mut Reader, call: &Call, key: &str) -> Option<PartKind> {
    let first = reader.text(call.args.first());
    let second = reader.text(call.args.get(1));
    let Some(first) = first.filter(|f| !f.is_empty()) else {
        reader.problem(format!(
            "{key} — a callout is Callout(\"Title\", \"Body\", tone: \"info\")"
        ));
        return None;
    };
    // Callout("Body", tone: "warn") or Callout("Title", "Body", "warn").
    let (title, body) = match second {
        Some(second) => (first, second),
        None => (String::new(), first),
    };
    let (title, title_tone) = split_tone(&title);
    let tone = read_tone(&reader.raw(call.option("tone", 2)).unwrap_or_default())
        .or(title_tone)
        .unwrap_or(Tone::Info);
    let badge = reader.words(call.option("badge", 3));
    Some(PartKind::Callout {
        title: title.to_string(),
        body,
        tone,
        badge,
    })
}

fn part(reader: &mut Reader, value: Option<&Value>, key: &str, depth: usize) -> Option<Part> {
    let call = match reader.resolve(value)? {
        Value::Str(s) => {
            return (!s.trim().is_empty()).then(|| Part {
                key: key.to_string(),
                kind: PartKind::Text(s),
            })
        }
        Value::Call(call) => call,
        _ => {
            reader.problem(format!("{key} — expected a part like Facts(…)"));
            return None;
        }
    };
    let name = call.name.as_str();
    let kind = if let Some(kind) = data::row_kind(name) {
        data::row_part(reader, kind, &call, key)
    } else {
        match name {
            "Text" => reader.words(call.args.first()).map(PartKind::Text),
            "Stats" => data::stats(reader, &call, key),
            "Diagram" => diagram::diagram(reader, &call, key),
            "Link" => link(reader, &call, key),
            "Sources" => sources(reader, &call, key),
            "Controls" => inputs::controls(reader, &call, key),
            "Slider" | "Choice" | "Toggle" | "Number" => return inputs::lone(reader, name, key),
            "Calc" => {
                reader.problem(format!(
                    "{key} — Calc is a value, not a part: show it with {{{key}}} in a Stat or a row"
                ));
                None
            }
            "Plot" => data::plot(reader, &call, key),
            "Split" => data::split(reader, &call, key),
            "Grid" => data::grid(reader, &call, key),
            "Chips" => data::chips(reader, &call, key),
            "Row" | "Columns" => row(reader, &call, key, depth),
            "Tabs" => tabs(reader, &call, key, depth),
            "Section" => section(reader, &call, key, depth),
            "Callout" => callout(reader, &call, key),
            "Divider" => Some(PartKind::Divider(reader.words(call.args.first()))),
            "Page" | "Stat" | "Column" | "Node" | "Tab" | "Preset" => {
                let home = match name {
                    "Stat" => "Stats",
                    "Page" => "nothing (only root is a Page)",
                    "Column" => "Diagram",
                    "Node" => "Column",
                    "Tab" => "Tabs",
                    _ => "Controls",
                };
                reader.problem(format!("{key} — {name} belongs inside {home}"));
                None
            }
            _ => {
                reader.problem(format!("{key} — unknown part \"{name}\""));
                None
            }
        }
    };
    kind.map(|kind| Part {
        key: key.to_string(),
        kind,
    })
}

fn refers(value: &Value, name: &str) -> bool {
    match value {
        Value::Ref(r) => r == name,
        Value::List(items) => items.iter().any(|v| refers(v, name)),
        Value::Obj(map) => map.iter().any(|(_, v)| refers(v, name)),
        Value::Call(call) => {
            call.args.iter().any(|v| refers(v, name))
                || call.kwargs.iter().any(|(_, v)| refers(v, name))
        }
        _ => false,
    }
}

/// The first 48 characters of a line, and whether there were more.
fn head(line: &str) -> (String, bool) {
    let line = line.trim();
    (line.chars().take(48).collect(), line.chars().count() > 48)
}

fn statements(source: &str, closed: bool, problems: &mut Vec<String>) -> Vec<Statement> {
    let mut lines: Vec<&str> = source.split('\n').collect();
    if !closed && !source.ends_with('\n') {
        lines.pop();
    }
    let mut statements = Vec::new();
    let mut buffer = String::new();
    let mut held = 0;
    for line in lines {
        if held == 0 && (line.trim().is_empty() || line.trim().starts_with("//")) {
            continue;
        }
        if held > 0 {
            buffer.push('\n');
        }
        buffer.push_str(line);
        held += 1;
        let why = match read_statement(&buffer) {
            Ok(statement) => {
                statements.push(statement);
                None
            }
            Err(Fail::Incomplete) if held < MAX_STATEMENT_LINES => continue,
            Err(Fail::Incomplete) => Some("never closed".to_string()),
            Err(Fail::Bad(why)) => Some(why),
        };
        if let Some(why) = why {
            let (start, more) = head(buffer.split('\n').next().unwrap_or_default());
            let dots = if more { "…" } else { "" };
            problems.push(format!("{start}{dots} — {why}"));
        }
        buffer.clear();
        held = 0;
    }
    if closed && held > 0 {
        let (start, _) = head(buffer.split('\n').next().unwrap_or_default());
        problems.push(format!("{start}… — never closed"));
    }
    statements
}

/// Read an `aurora-ui` fence. While it streams (`closed` false) half-written
/// statements and names that have not arrived are waited for, not reported.
/// `values` are the reader's settings for a live page.
pub fn parse_ui(source: &str, closed: bool, values: &HashMap<String, f64>) -> Page {
    let mut problems = Vec::new();
    let statements = statements(source, closed, &mut problems);
    let mut reader = Reader::new(&statements, closed);
    inputs::go_live(&mut reader, &statements, values);

    let mut parts: Vec<Part> = Vec::new();
    let mut placed = HashSet::new();
    let mut place = |reader: &mut Reader, parts: &mut Vec<Part>, value: &Value, key: String| {
        if !placed.insert(key.clone()) {
            reader.problem(format!("{key} — placed twice"));
        } else if parts.len() >= MAX_PARTS {
            reader.problem(format!("{key} — more than {MAX_PARTS} parts"));
        } else {
            parts.extend(part(reader, Some(value), &key, 0));
        }
    };

    let root = statements.iter().find(|s| s.name == "root");
    if let Some(root) = root {
        reader.resolve(Some(&Value::Ref("root".into())));
        match &root.value {
            Value::Call(page) if page.name == "Page" => {
                let (title, list, _) = reader.titled(&page.args);
                if !title.is_empty() {
                    parts.push(Part {
                        key: "root".into(),
                        kind: PartKind::Title(title),
                    });
                }
                for (i, item) in reader.list(list).unwrap_or_default().iter().enumerate() {
                    let key = match item {
                        Value::Ref(name) => {
                            if !reader.has(name) && !closed {
                                continue;
                            }
                            name.clone()
                        }
                        _ => format!("root[{i}]"),
                    };
                    place(&mut reader, &mut parts, item, key);
                }
            }
            _ => reader.problem("root — must be Page([…])"),
        }
    } else {
        // No root: every top-level part, in the order written.
        let inner = ["Stat", "Column", "Node", "Calc", "Tab", "Preset"];
        for (i, s) in statements.iter().enumerate() {
            if matches!(&s.value, Value::Call(c) if inner.contains(&c.name.as_str())) {
                continue;
            }
            let held_elsewhere = !s.name.is_empty()
                && statements
                    .iter()
                    .enumerate()
                    .any(|(o, other)| o != i && refers(&other.value, &s.name));
            if held_elsewhere {
                continue;
            }
            let key = if s.name.is_empty() {
                format!("line {}", i + 1)
            } else {
                s.name.clone()
            };
            place(&mut reader, &mut parts, &s.value, key);
        }
    }

    if closed && root.is_some() {
        let unused = reader.unused().join(", ");
        if !unused.is_empty() {
            reader.problem(format!("{unused} — written but not placed in root"));
        }
    }
    let mut seen = HashSet::new();
    problems.append(&mut reader.problems);
    problems.retain(|p| seen.insert(p.clone()));
    Page {
        parts,
        problems,
        inputs: reader.inputs,
    }
}

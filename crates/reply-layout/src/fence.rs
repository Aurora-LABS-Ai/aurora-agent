//! The single-block fences (today's `parse.ts` and `structures.ts`):
//! `aurora-facts`, `aurora-flow`, `aurora-note` and the rest. The `aurora-ui`
//! language builds its row parts with these too.

use serde_json::Value;

use crate::text::{
    fields, has_separator, split_fields, split_items, split_tone, title_and_rows, usable_lines,
    Tone, MAX_ITEMS,
};

const MAX_OPTIONS: usize = 4;
const MAX_TREE_DEPTH: usize = 4;
/// A tree is long by nature: a repository's modules, indented.
pub const MAX_TREE_ITEMS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Facts,
    Flow,
    Note,
    Bars,
    Pairs,
    Compare,
    Checklist,
    Timeline,
    Tree,
    Report,
}

impl Kind {
    /// The kind a fence's info word names.
    pub fn of_language(language: &str) -> Option<Kind> {
        Some(match language {
            "aurora-facts" => Kind::Facts,
            "aurora-flow" => Kind::Flow,
            "aurora-note" => Kind::Note,
            "aurora-bars" => Kind::Bars,
            "aurora-pairs" => Kind::Pairs,
            "aurora-compare" => Kind::Compare,
            "aurora-checklist" => Kind::Checklist,
            "aurora-timeline" => Kind::Timeline,
            "aurora-tree" => Kind::Tree,
            "aurora-report" => Kind::Report,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub label: String,
    pub value: String,
    pub caption: Option<String>,
}

/// A title and what it is: a flow item, a chip, a tree line.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub caption: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NoteLine {
    Pair { label: String, value: String },
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub label: String,
    pub value: f64,
    pub max: f64,
    /// The number as written: "31 / 97", "64%".
    pub shown: String,
    pub caption: Option<String>,
    pub tone: Option<Tone>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComparisonRow {
    pub label: String,
    pub values: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Todo,
    Doing,
    Done,
    Blocked,
}

impl Check {
    pub fn label(self) -> &'static str {
        match self {
            Check::Todo => "Pending",
            Check::Doing => "In progress",
            Check::Done => "Done",
            Check::Blocked => "Blocked",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChecklistItem {
    pub status: Check,
    pub title: String,
    pub caption: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub when: String,
    pub title: String,
    pub caption: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub title: String,
    pub caption: Option<String>,
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Facts {
        title: String,
        facts: Vec<Fact>,
    },
    /// Steps top to bottom; a step's items sit side by side.
    Flow {
        steps: Vec<Vec<Item>>,
    },
    Note {
        title: String,
        lines: Vec<NoteLine>,
    },
    Bars {
        title: String,
        bars: Vec<Bar>,
    },
    Pairs {
        title: String,
        pairs: Vec<Pair>,
    },
    Compare {
        title: String,
        heading: String,
        options: Vec<String>,
        rows: Vec<ComparisonRow>,
    },
    Checklist {
        title: String,
        items: Vec<ChecklistItem>,
    },
    Timeline {
        title: String,
        items: Vec<Event>,
    },
    Tree {
        title: String,
        nodes: Vec<Node>,
    },
    /// The report's JSON, once it is whole.
    Report {
        spec: Option<Value>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub body: Body,
    /// Lines that could not be read. Never guessed at.
    pub problems: Vec<String>,
}

impl Block {
    /// Whether there is anything to draw.
    pub fn is_empty(&self) -> bool {
        match &self.body {
            Body::Facts { facts, .. } => facts.is_empty(),
            Body::Flow { steps } => steps.is_empty(),
            Body::Note { title, lines } => title.is_empty() && lines.is_empty(),
            Body::Bars { bars, .. } => bars.is_empty(),
            Body::Pairs { pairs, .. } => pairs.is_empty(),
            Body::Compare { rows, .. } => rows.is_empty(),
            Body::Checklist { items, .. } => items.is_empty(),
            Body::Timeline { items, .. } => items.is_empty(),
            Body::Tree { nodes, .. } => nodes.is_empty(),
            Body::Report { spec } => spec.is_none(),
        }
    }

    /// Replace the title, for the parts whose title is given apart from rows.
    pub(crate) fn set_title(&mut self, new: &str) {
        match &mut self.body {
            Body::Facts { title, .. }
            | Body::Note { title, .. }
            | Body::Bars { title, .. }
            | Body::Pairs { title, .. }
            | Body::Compare { title, .. }
            | Body::Checklist { title, .. }
            | Body::Timeline { title, .. }
            | Body::Tree { title, .. } => *title = new.to_string(),
            Body::Flow { .. } | Body::Report { .. } => {}
        }
    }
}

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn too_many(line: &str, limit: usize, what: &str) -> String {
    format!("{line} — more than {limit} {what}")
}

fn facts(lines: &[&str], problems: &mut Vec<String>) -> Body {
    let (title, rows) = title_and_rows(lines);
    let mut facts = Vec::new();
    for line in rows {
        let [label, value, caption] = fields(line);
        if label.is_empty() || value.is_empty() {
            problems.push(format!(
                "{line} — a fact is \"Label | Value\" with an optional \"| Caption\""
            ));
        } else if facts.len() >= MAX_ITEMS {
            problems.push(too_many(line, MAX_ITEMS, "facts"));
        } else {
            facts.push(Fact {
                label,
                value,
                caption: some(caption),
            });
        }
    }
    Body::Facts {
        title: title.into(),
        facts,
    }
}

fn flow(lines: &[&str], problems: &mut Vec<String>) -> Body {
    let mut steps = Vec::new();
    for line in lines {
        if steps.len() >= MAX_ITEMS {
            problems.push(too_many(line, MAX_ITEMS, "steps"));
            continue;
        }
        let items: Vec<Item> = split_items(line)
            .iter()
            .filter_map(|part| {
                let [title, caption] = fields(part);
                (!title.is_empty()).then(|| Item {
                    title,
                    caption: some(caption),
                })
            })
            .collect();
        if items.is_empty() {
            problems.push(format!("{line} — a step is \"Title | Caption\""));
        } else {
            steps.push(items);
        }
    }
    Body::Flow { steps }
}

fn note(lines: &[&str], problems: &mut Vec<String>) -> Body {
    // A pipe on the first line is the model skipping the title.
    let titled = lines.first().is_none_or(|first| !has_separator(first));
    let title = lines.first().filter(|_| titled).copied().unwrap_or_default();
    let body = &lines[usize::from(titled && !lines.is_empty())..];
    let mut out = Vec::new();
    for line in body {
        if out.len() >= MAX_ITEMS {
            problems.push(too_many(line, MAX_ITEMS, "lines"));
            continue;
        }
        let parts = split_fields(line);
        out.push(
            if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
                NoteLine::Pair {
                    label: parts[0].clone(),
                    value: parts[1..].join(" | "),
                }
            } else {
                NoteLine::Text((*line).to_string())
            },
        );
    }
    Body::Note {
        title: title.into(),
        lines: out,
    }
}

/// `-?\d+(\.\d+)?` at the start: the number and what follows it.
fn leading_number(text: &str) -> Option<(f64, &str)> {
    let bytes = text.as_bytes();
    let digits = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let start = usize::from(bytes.first() == Some(&b'-'));
    let mut end = digits(start);
    if end == start {
        return None;
    }
    if bytes.get(end) == Some(&b'.') && digits(end + 1) > end + 1 {
        end = digits(end + 1);
    }
    Some((text[..end].parse().ok()?, &text[end..]))
}

/// "31", "31 / 97", "64%", "1,204": the number, and the most it could be.
fn amount(field: &str) -> Option<(f64, Option<f64>)> {
    let cleaned = field.replace(',', "");
    let (value, rest) = leading_number(cleaned.trim())?;
    let rest = rest.trim_start();
    let of = rest
        .strip_prefix('/')
        .or_else(|| {
            rest.get(..2)
                .filter(|w| w.eq_ignore_ascii_case("of"))
                .map(|_| &rest[2..])
        })
        .and_then(|after| leading_number(after.trim_start()));
    if let Some((max, _)) = of {
        return Some((value, Some(max)));
    }
    Some((value, rest.starts_with('%').then_some(100.0)))
}

fn bars(lines: &[&str], problems: &mut Vec<String>) -> Body {
    let (title, rows) = title_and_rows(lines);
    let mut bars: Vec<(Bar, bool)> = Vec::new();
    for line in rows {
        let [label, tagged, third, fourth] = fields(line);
        let (shown, tone) = split_tone(&tagged);
        let read = if shown.is_empty() {
            None
        } else {
            amount(shown)
        };
        let Some((value, mut max)) = read.filter(|_| !label.is_empty()) else {
            problems.push(format!(
                "{line} — a bar is \"Label | 31 / 97\" or \"Label | 64%\", with an optional \"| Caption\""
            ));
            continue;
        };
        if bars.len() >= MAX_ITEMS {
            problems.push(too_many(line, MAX_ITEMS, "bars"));
            continue;
        }
        let given = max.is_some();
        let mut caption = third.clone();
        // "Label | 31 | 97 | caption": a bare number third is the most.
        let bare = third
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ',' || c.is_whitespace());
        if max.is_none() && !third.is_empty() && bare {
            if let Some((number, None)) = amount(&third) {
                max = Some(number);
                caption = fourth;
            }
        }
        let shown = match max {
            Some(max) if !given => format!("{} / {max}", shown.trim()),
            _ => shown.trim().to_string(),
        };
        let open = max.is_none();
        let bar = Bar {
            label,
            value,
            max: max.unwrap_or_default(),
            shown,
            caption: some(caption),
            tone,
        };
        bars.push((bar, open));
    }
    // With no most given, the largest such bar is the full width.
    let largest = bars
        .iter()
        .filter(|(_, open)| *open)
        .fold(0.0_f64, |m, (b, _)| m.max(b.value));
    Body::Bars {
        title: title.into(),
        bars: bars
            .into_iter()
            .map(|(mut bar, open)| {
                if open {
                    bar.max = if largest == 0.0 { 1.0 } else { largest };
                }
                bar
            })
            .collect(),
    }
}

fn pairs(lines: &[&str], problems: &mut Vec<String>) -> Body {
    let (title, rows) = title_and_rows(lines);
    let mut pairs = Vec::new();
    for line in rows {
        let parts = split_fields(line);
        if parts.len() < 2 || parts[0].is_empty() || parts[1].is_empty() {
            problems.push(format!("{line} — a pair is \"Label | Value\""));
        } else if pairs.len() >= MAX_ITEMS {
            problems.push(too_many(line, MAX_ITEMS, "pairs"));
        } else {
            pairs.push(Pair {
                label: parts[0].clone(),
                value: parts[1..].join(" | "),
            });
        }
    }
    Body::Pairs {
        title: title.into(),
        pairs,
    }
}

fn extra_fields(line: &str, count: usize, shape: &str) -> String {
    format!(
        "{line} — this row has {count} fields; use \"{shape}\", and write a pipe inside text as \\|"
    )
}

fn compare(lines: &[&str], problems: &mut Vec<String>) -> Body {
    let (title, source) = title_and_rows(lines);
    let header = source.first().copied().unwrap_or_default();
    let mut options = split_fields(header);
    let heading = options.remove(0);
    let mut rows = Vec::new();
    if heading.is_empty()
        || options.len() < 2
        || options.len() > MAX_OPTIONS
        || options.iter().any(String::is_empty)
    {
        if !header.is_empty() {
            problems.push(format!("{header} — start with \"Aspect | Option A | Option B\", with two to {MAX_OPTIONS} named options"));
        }
        options.clear();
    } else {
        for line in &source[1..] {
            let mut values = split_fields(line);
            let label = values.remove(0);
            if label.is_empty()
                || values.len() != options.len()
                || values.iter().any(String::is_empty)
            {
                problems.push(format!(
                    "{line} — name the aspect and supply one value for each of the {} options",
                    options.len()
                ));
            } else if rows.len() >= MAX_ITEMS {
                problems.push(too_many(line, MAX_ITEMS, "comparison rows"));
            } else {
                rows.push(ComparisonRow { label, values });
            }
        }
    }
    Body::Compare {
        title: title.into(),
        heading,
        options,
        rows,
    }
}

fn checklist(lines: &[&str], problems: &mut Vec<String>) -> Body {
    let (title, rows) = title_and_rows(lines);
    let mut items = Vec::new();
    for line in rows {
        let count = split_fields(line).len();
        let [status, label, caption] = fields(line);
        let check = match status.as_str() {
            "todo" => Some(Check::Todo),
            "doing" => Some(Check::Doing),
            "done" => Some(Check::Done),
            "blocked" => Some(Check::Blocked),
            _ => None,
        };
        if count > 3 {
            problems.push(extra_fields(line, count, "Status | Item | Optional detail"));
        } else if check.is_none() {
            problems.push(format!(
                "{line} — \"{status}\" is not a status; use todo, doing, done or blocked"
            ));
        } else if label.is_empty() {
            problems.push(format!("{line} — name the item after its status"));
        } else if items.len() >= MAX_ITEMS {
            problems.push(too_many(line, MAX_ITEMS, "checklist items"));
        } else if let Some(status) = check {
            items.push(ChecklistItem {
                status,
                title: label,
                caption: some(caption),
            });
        }
    }
    Body::Checklist {
        title: title.into(),
        items,
    }
}

fn timeline(lines: &[&str], problems: &mut Vec<String>) -> Body {
    let (title, rows) = title_and_rows(lines);
    let mut items = Vec::new();
    for line in rows {
        let count = split_fields(line).len();
        let [when, label, caption] = fields(line);
        if count > 3 {
            problems.push(extra_fields(
                line,
                count,
                "Date or period | Event | Optional detail",
            ));
        } else if when.is_empty() || label.is_empty() {
            problems.push(format!(
                "{line} — an event is \"Date or period | Event | Optional detail\""
            ));
        } else if items.len() >= MAX_ITEMS {
            problems.push(too_many(line, MAX_ITEMS, "timeline events"));
        } else {
            items.push(Event {
                when,
                title: label,
                caption: some(caption),
            });
        }
    }
    Body::Timeline {
        title: title.into(),
        items,
    }
}

/// The children list at `depth` along the path of last nodes.
fn level(nodes: &mut Vec<Node>, depth: usize) -> Option<&mut Vec<Node>> {
    if depth == 0 {
        return Some(nodes);
    }
    level(&mut nodes.last_mut()?.children, depth - 1)
}

fn tree(lines: &[&str], problems: &mut Vec<String>) -> Body {
    let (title, rows) = title_and_rows(lines);
    let mut nodes = Vec::new();
    // How many levels of the newest branch can still take a child.
    let mut open = 0;
    let mut count = 0;
    for line in rows {
        let mut details = split_fields(line);
        let level_word = details.remove(0);
        let label = if details.is_empty() {
            String::new()
        } else {
            details.remove(0)
        };
        // Detail split over two fields is still the item's detail.
        let caption = details
            .iter()
            .filter(|d| !d.trim().is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        let depth = match level_word.as_bytes() {
            [d] if d.is_ascii_digit() => Some(usize::from(d - b'0')),
            _ => None,
        }
        .filter(|d| *d <= MAX_TREE_DEPTH);
        let fits = depth.filter(|d| *d <= open && !label.is_empty());
        let Some(depth) = fits else {
            problems.push(format!("{line} — use \"Depth | Item | Optional detail\", starting at 0, increasing by at most one, up to {MAX_TREE_DEPTH}"));
            // A rejected parent's children must not join an earlier sibling.
            open = depth.map_or(0, |d| open.min(d));
            continue;
        };
        if count >= MAX_TREE_ITEMS {
            problems.push(too_many(line, MAX_TREE_ITEMS, "tree items"));
            continue;
        }
        if let Some(siblings) = level(&mut nodes, depth) {
            siblings.push(Node {
                title: label,
                caption: some(caption),
                children: Vec::new(),
            });
            open = depth + 1;
            count += 1;
        }
    }
    Body::Tree {
        title: title.into(),
        nodes,
    }
}

fn report(source: &str, closed: bool, problems: &mut Vec<String>) -> Body {
    let mut spec = None;
    if closed {
        match serde_json::from_str::<Value>(source) {
            // Whatever it holds is shown; what cannot be read is named.
            Ok(value) => {
                problems.extend(crate::report::read(&value).problems);
                spec = Some(value);
            }
            Err(error) => problems.push(format!("The report is not valid JSON: {error}")),
        }
    }
    Body::Report { spec }
}

/// Read one block of `kind`.
pub fn parse_kind(kind: Kind, source: &str, closed: bool) -> Block {
    let mut problems = Vec::new();
    let lines = usable_lines(source, closed);
    let body = match kind {
        Kind::Facts => facts(&lines, &mut problems),
        Kind::Flow => flow(&lines, &mut problems),
        Kind::Note => note(&lines, &mut problems),
        Kind::Bars => bars(&lines, &mut problems),
        Kind::Pairs => pairs(&lines, &mut problems),
        Kind::Compare => compare(&lines, &mut problems),
        Kind::Checklist => checklist(&lines, &mut problems),
        Kind::Timeline => timeline(&lines, &mut problems),
        Kind::Tree => tree(&lines, &mut problems),
        Kind::Report => report(source, closed, &mut problems),
    };
    Block { body, problems }
}

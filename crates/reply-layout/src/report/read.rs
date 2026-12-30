//! JSON to [`Report`]. Today's `validate.ts` refuses a whole report over one
//! bad field; here that field is named and the rest is still shown.

use serde_json::{Map, Value};

use super::words::value_words;
use super::*;

struct Reader<'a> {
    rows: &'a [Row],
    problems: Vec<String>,
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn get(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(text)
}

fn tone(value: Option<&Value>) -> Option<Tone> {
    match value.and_then(Value::as_str)? {
        "info" => Some(Tone::Info),
        "good" => Some(Tone::Good),
        "warn" => Some(Tone::Warn),
        "bad" => Some(Tone::Bad),
        _ => None,
    }
}

impl Reader<'_> {
    fn issue(&mut self, path: &str, message: impl std::fmt::Display) {
        self.problems.push(format!("{path}: {message}"));
    }

    /// Names each field this reader does not draw, with what it said.
    fn extra(&mut self, path: &str, object: &Map<String, Value>, known: &[&str]) {
        for (key, value) in object {
            if !known.contains(&key.as_str()) {
                let said = value_words(value).replace('\n', "; ");
                self.issue(&format!("{path}.{key}"), format!("unknown field: {said}"));
            }
        }
    }

    fn list<'v>(&mut self, path: &str, value: Option<&'v Value>) -> &'v [Value] {
        match value {
            None => &[],
            Some(Value::Array(items)) => items,
            Some(other) => {
                let said = value_words(other).replace('\n', "; ");
                self.issue(path, format!("expected a list, got: {said}"));
                &[]
            }
        }
    }

    fn known_field(&mut self, path: &str, field: &str) {
        if !self.rows.is_empty() && !self.rows.iter().any(|r| r.contains_key(field)) {
            self.issue(path, format!("data has no field \"{field}\""));
        }
    }

    fn format(&mut self, path: &str, value: Option<&Value>) -> Format {
        let Some(object) = value.and_then(Value::as_object) else {
            return Format::default();
        };
        self.extra(path, object, &["style", "currency", "digits"]);
        let style = match get(object, "style").as_deref() {
            None | Some("number") => Style::Number,
            Some("currency") => Style::Currency,
            Some("percent") => Style::Percent,
            Some("bytes") => Style::Bytes,
            Some("duration") => Style::Duration,
            Some(other) => {
                self.issue(path, format!("unknown style \"{other}\""));
                Style::Number
            }
        };
        Format {
            style,
            currency: get(object, "currency"),
            digits: object
                .get("digits")
                .and_then(Value::as_u64)
                .map(|d| d.min(6) as u8),
        }
    }

    fn aggregate(&mut self, path: &str, value: Option<&Value>, fallback: Aggregate) -> Aggregate {
        match value.and_then(Value::as_str) {
            None => fallback,
            Some("sum") => Aggregate::Sum,
            Some("count") => Aggregate::Count,
            Some("average") => Aggregate::Average,
            Some("min") => Aggregate::Min,
            Some("max") => Aggregate::Max,
            Some("distinct") => Aggregate::Distinct,
            Some(other) => {
                self.issue(path, format!("unknown aggregate \"{other}\""));
                fallback
            }
        }
    }

    fn metric(&mut self, path: &str, object: &Map<String, Value>) -> Metric {
        self.extra(
            path,
            object,
            &["label", "field", "aggregate", "format", "previous", "note", "tone"],
        );
        let field = get(object, "field");
        if let Some(field) = &field {
            self.known_field(&format!("{path}.field"), field);
        }
        let fallback = if field.is_some() {
            Aggregate::Sum
        } else {
            Aggregate::Count
        };
        Metric {
            label: get(object, "label").unwrap_or_default(),
            aggregate: self.aggregate(path, object.get("aggregate"), fallback),
            format: self.format(&format!("{path}.format"), object.get("format")),
            previous: object.get("previous").and_then(Value::as_f64),
            note: get(object, "note"),
            tone: tone(object.get("tone")),
            field,
        }
    }

    fn outline(&mut self, path: &str, value: Option<&Value>, depth: usize) -> Vec<Item> {
        let items = self.list(path, value);
        let mut read = Vec::new();
        for (i, value) in items.iter().enumerate() {
            let at = format!("{path}[{i}]");
            let Some(object) = value.as_object() else {
                read.push(Item {
                    title: value_words(value),
                    detail: None,
                    when: None,
                    status: None,
                    children: Vec::new(),
                });
                continue;
            };
            self.extra(&at, object, &["title", "detail", "when", "status", "children"]);
            let status = get(object, "status").map(|s| match s.as_str() {
                "todo" => "Pending".into(),
                "doing" => "In progress".into(),
                "done" => "Done".into(),
                "blocked" => "Blocked".into(),
                _ => s,
            });
            let children = match object.get("children") {
                Some(children) if depth < 12 => {
                    self.outline(&format!("{at}.children"), Some(children), depth + 1)
                }
                Some(children) => vec![Item {
                    title: value_words(children),
                    detail: None,
                    when: None,
                    status: None,
                    children: Vec::new(),
                }],
                None => Vec::new(),
            };
            read.push(Item {
                title: get(object, "title").unwrap_or_default(),
                detail: get(object, "detail"),
                when: get(object, "when"),
                status,
                children,
            });
        }
        read
    }

    fn chart(&mut self, path: &str, object: &Map<String, Value>) -> Option<Chart> {
        self.extra(
            path,
            object,
            &[
                "type", "title", "kind", "x", "y", "format", "xLabel", "yLabel", "aggregate",
                "description",
            ],
        );
        let x = get(object, "x")?;
        let y: Vec<String> = match object.get("y") {
            Some(Value::Array(fields)) => fields.iter().filter_map(text).collect(),
            Some(one) => text(one).into_iter().collect(),
            None => Vec::new(),
        };
        if y.is_empty() {
            return None;
        }
        self.known_field(&format!("{path}.x"), &x);
        for field in &y {
            self.known_field(&format!("{path}.y"), field);
        }
        let kind = match get(object, "kind") {
            None => ChartKind::Column,
            Some(name) => match ChartKind::ALL.iter().find(|(n, _)| *n == name) {
                Some((_, kind)) => *kind,
                None => {
                    self.issue(
                        &format!("{path}.kind"),
                        format!("unknown chart kind \"{name}\", drawn as columns"),
                    );
                    ChartKind::Column
                }
            },
        };
        let x_label = get(object, "xLabel");
        let y_label = get(object, "yLabel");
        let title = get(object, "title").unwrap_or_else(|| {
            format!(
                "{} by {}",
                y_label.clone().unwrap_or_else(|| y.join(", ")),
                x_label.as_deref().unwrap_or(&x)
            )
        });
        Some(Chart {
            title,
            kind,
            x,
            y,
            format: self.format(&format!("{path}.format"), object.get("format")),
            x_label,
            y_label,
            aggregate: self.aggregate(path, object.get("aggregate"), Aggregate::Sum),
            description: get(object, "description"),
        })
    }

    fn table(&mut self, path: &str, object: &Map<String, Value>, heading: &str) -> Option<Table> {
        self.extra(
            path,
            object,
            &["type", "title", "columns", "pageSize", "searchable", "details"],
        );
        let listed = self.list(&format!("{path}.columns"), object.get("columns"));
        let mut columns = Vec::new();
        for (i, value) in listed.iter().enumerate() {
            let at = format!("{path}.columns[{i}]");
            let Some(column) = value.as_object() else {
                let said = value_words(value);
                self.issue(&at, format!("expected a column, got: {said}"));
                continue;
            };
            self.extra(&at, column, &["key", "label", "format", "total"]);
            let Some(key) = get(column, "key") else {
                self.issue(&at, "a column needs a key");
                continue;
            };
            self.known_field(&format!("{at}.key"), &key);
            let total = column
                .get("total")
                .map(|t| self.aggregate(&at, Some(t), Aggregate::Sum));
            columns.push(Column {
                label: get(column, "label").unwrap_or_else(|| key.clone()),
                format: self.format(&format!("{at}.format"), column.get("format")),
                total,
                key,
            });
        }
        if columns.is_empty() {
            return None;
        }
        Some(Table {
            title: get(object, "title").unwrap_or_else(|| heading.to_string()),
            columns,
            page_size: object
                .get("pageSize")
                .and_then(Value::as_u64)
                .map_or(10, |n| n.clamp(5, 100) as usize),
            searchable: object.get("searchable") != Some(&Value::Bool(false)),
            details: match object.get("details") {
                Some(Value::Array(fields)) => fields.iter().filter_map(text).collect(),
                _ => Vec::new(),
            },
        })
    }

    /// `None` when it cannot be drawn as what it says it is.
    fn block(&mut self, path: &str, value: &Value, heading: &str) -> Option<Block> {
        let object = value.as_object()?;
        let kind = get(object, "type")?;
        Some(match kind.as_str() {
            "metrics" => {
                self.extra(path, object, &["type", "items"]);
                let mut metrics = Vec::new();
                for (i, item) in object.get("items")?.as_array()?.iter().enumerate() {
                    let at = format!("{path}.items[{i}]");
                    match item.as_object() {
                        Some(item) => metrics.push(self.metric(&at, item)),
                        None => {
                            let said = value_words(item);
                            self.issue(&at, format!("expected a metric, got: {said}"));
                        }
                    }
                }
                Block::Metrics(metrics)
            }
            "chart" => Block::Chart(self.chart(path, object)?),
            "table" => Block::Table(self.table(path, object, heading)?),
            "text" => {
                self.extra(path, object, &["type", "text"]);
                Block::Text(get(object, "text")?)
            }
            "note" => {
                self.extra(path, object, &["type", "title", "text", "tone"]);
                Block::Note {
                    title: get(object, "title"),
                    text: get(object, "text")?,
                    tone: tone(object.get("tone")),
                }
            }
            "facts" => {
                self.extra(path, object, &["type", "items"]);
                let pairs = object.get("items")?.as_array()?.iter().map(|item| {
                    match item.as_object() {
                        Some(pair) => (
                            get(pair, "label").unwrap_or_default(),
                            pair.get("value").map(value_words).unwrap_or_default(),
                        ),
                        None => (String::new(), value_words(item)),
                    }
                });
                Block::Facts(pairs.collect())
            }
            "list" | "steps" | "timeline" | "tree" => {
                self.extra(path, object, &["type", "items"]);
                object.get("items")?.as_array()?;
                Block::Outline {
                    kind: match kind.as_str() {
                        "list" => Outline::List,
                        "steps" => Outline::Steps,
                        "timeline" => Outline::Timeline,
                        _ => Outline::Tree,
                    },
                    items: self.outline(&format!("{path}.items"), object.get("items"), 0),
                }
            }
            _ => return None,
        })
    }

    fn section(&mut self, path: &str, value: &Value, title: &str) -> Section {
        let Some(object) = value.as_object().filter(|o| o.contains_key("blocks")) else {
            self.issue(path, "not a section, written out as words");
            return Section {
                blocks: vec![Block::Words(value_words(value))],
                ..Section::default()
            };
        };
        self.extra(path, object, &["title", "description", "view", "blocks"]);
        let name = get(object, "title");
        let heading = name.clone().unwrap_or_else(|| title.to_string());
        let listed = self.list(&format!("{path}.blocks"), object.get("blocks"));
        let mut blocks = Vec::new();
        for (j, value) in listed.iter().enumerate() {
            let at = format!("{path}.blocks[{j}]");
            match self.block(&at, value, &heading) {
                Some(block) => blocks.push(block),
                None => {
                    let kind = value["type"].as_str().unwrap_or("unnamed");
                    self.issue(&at, format!("\"{kind}\" block written out as words"));
                    blocks.push(Block::Words(value_words(value)));
                }
            }
        }
        // A list of blocks that was not a list is still shown.
        if let Some(odd) = object.get("blocks").filter(|b| !b.is_array()) {
            blocks.push(Block::Words(value_words(odd)));
        }
        Section {
            title: name,
            description: get(object, "description"),
            view: get(object, "view"),
            blocks,
        }
    }
}

pub fn read(value: &Value) -> Report {
    let Some(object) = value.as_object() else {
        return Report {
            sections: vec![Section {
                blocks: vec![Block::Words(value_words(value))],
                ..Section::default()
            }],
            problems: vec!["A report is an object; this is written out as words.".into()],
            ..Report::default()
        };
    };
    let mut rows = Vec::new();
    let mut early = Vec::new();
    match object.get("data") {
        Some(Value::Array(records)) => {
            for (i, record) in records.iter().enumerate() {
                match record.as_object() {
                    Some(record) => rows.push(record.clone()),
                    None => early.push(format!(
                        "data[{i}]: not a record: {}",
                        value_words(record)
                    )),
                }
            }
        }
        Some(other) => early.push(format!("data: not a list: {}", value_words(other))),
        None => {}
    }
    let mut reader = Reader {
        rows: &rows,
        problems: early,
    };
    reader.extra(
        "report",
        object,
        &["title", "subtitle", "source", "data", "filters", "sections"],
    );
    let title = get(object, "title").unwrap_or_default();
    if title.is_empty() {
        reader.problems.push("A report needs a title.".into());
    }

    let mut filters = Vec::new();
    for (i, value) in reader
        .list("filters", object.get("filters"))
        .iter()
        .enumerate()
    {
        let at = format!("filters[{i}]");
        let filter = value.as_object().and_then(|item| {
            let kind = match get(item, "kind").as_deref() {
                None | Some("select") => FilterKind::Select,
                Some("multi") => FilterKind::Multi,
                Some("search") => FilterKind::Search,
                Some("range") => FilterKind::Range,
                Some("date") => FilterKind::Date,
                Some(_) => return None,
            };
            let field = get(item, "field")?;
            Some(Filter {
                label: get(item, "label").unwrap_or_else(|| field.clone()),
                field,
                kind,
            })
        });
        match filter {
            Some(filter) => {
                reader.known_field(&format!("{at}.field"), &filter.field);
                filters.push(filter);
            }
            None => {
                let said = value_words(value).replace('\n', "; ");
                reader.issue(&at, format!("not a filter this can draw: {said}"));
            }
        }
    }

    let sections = match object.get("sections") {
        Some(Value::Array(sections)) => sections
            .iter()
            .enumerate()
            .map(|(i, s)| reader.section(&format!("sections[{i}]"), s, &title))
            .collect(),
        Some(other) => vec![reader.section("sections", other, &title)],
        None => Vec::new(),
    };
    let problems = reader.problems;
    let mut report = Report {
        subtitle: get(object, "subtitle"),
        source: get(object, "source"),
        title,
        rows,
        filters,
        sections,
        problems,
    };
    // Records nothing draws would be lost: show them all.
    let drawn = report.sections.iter().any(|s| {
        s.blocks
            .iter()
            .any(|b| matches!(b, Block::Table(_) | Block::Chart(_) | Block::Metrics(_)))
    });
    if !drawn && !report.rows.is_empty() {
        let mut keys: Vec<String> = Vec::new();
        for row in &report.rows {
            for key in row.keys() {
                if !keys.contains(key) {
                    keys.push(key.clone());
                }
            }
        }
        let columns = keys
            .into_iter()
            .map(|key| Column {
                label: key.clone(),
                key,
                format: Format::default(),
                total: None,
            })
            .collect();
        report.sections.push(Section {
            blocks: vec![Block::Table(Table {
                title: "Data".into(),
                columns,
                page_size: 10,
                searchable: true,
                details: Vec::new(),
            })],
            ..Section::default()
        });
    }
    report
}

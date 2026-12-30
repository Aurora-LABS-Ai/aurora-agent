//! A report as Markdown: what Copy gives, and what a place without drawing
//! shows. Every record and every block is in it.

use std::fmt::Write as _;

use serde_json::Value;

use super::*;
use crate::fallback::plain;

/// Any JSON as readable lines.
pub fn value_words(value: &Value) -> String {
    fn write(out: &mut Vec<String>, value: &Value, indent: usize, lead: &str) {
        let pad = "  ".repeat(indent);
        match value {
            Value::Object(object) => {
                let inner = if lead.is_empty() { indent } else { indent + 1 };
                if !lead.is_empty() {
                    out.push(format!("{pad}{}", lead.trim_end()));
                }
                for (key, value) in object {
                    write(out, value, inner, &format!("{key}: "));
                }
            }
            Value::Array(items) => {
                let inner = if lead.is_empty() { indent } else { indent + 1 };
                if !lead.is_empty() {
                    out.push(format!("{pad}{}", lead.trim_end()));
                }
                for item in items {
                    write(out, item, inner, "- ");
                }
            }
            Value::String(s) => out.push(format!("{pad}{lead}{s}")),
            other => out.push(format!("{pad}{lead}{other}")),
        }
    }
    let mut out = Vec::new();
    write(&mut out, value, 0, "");
    out.join("\n")
}

fn table(out: &mut String, header: &[String], rows: impl Iterator<Item = Vec<String>>) {
    let cell = |text: &str| plain(text).replace('|', "\\|").replace('\n', " ");
    let line = |cells: &[String]| cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | ");
    let _ = writeln!(out, "| {} |", line(header));
    let _ = writeln!(out, "|{}", " --- |".repeat(header.len()));
    for row in rows {
        let _ = writeln!(out, "| {} |", line(&row));
    }
    out.push('\n');
}

fn outline(out: &mut String, items: &[Item], kind: Outline, depth: usize) {
    for (i, item) in items.iter().enumerate() {
        let mark = if kind == Outline::Steps {
            format!("{}.", i + 1)
        } else {
            "-".into()
        };
        let mut words = Vec::new();
        words.extend(item.when.clone());
        words.extend(item.status.as_ref().map(|s| format!("[{s}]")));
        words.push(plain(&item.title));
        let detail = item
            .detail
            .as_ref()
            .map(|d| format!(": {}", plain(d)))
            .unwrap_or_default();
        let _ = writeln!(out, "{}{mark} {}{detail}", "  ".repeat(depth), words.join(" "));
        outline(out, &item.children, kind, depth + 1);
    }
}

fn block(out: &mut String, report: &Report, block: &Block) {
    let rows: Vec<&Row> = report.rows.iter().collect();
    match block {
        Block::Metrics(metrics) => {
            for m in metrics {
                let value = aggregate(&rows, m.field.as_deref(), m.aggregate).map(Value::from);
                let note = m
                    .note
                    .as_ref()
                    .map(|n| format!(" ({})", plain(n)))
                    .unwrap_or_default();
                let previous = m
                    .previous
                    .map(|p| {
                        let was = format_value(Some(&Value::from(p)), &m.format);
                        format!(" · previous {was}")
                    })
                    .unwrap_or_default();
                let _ = writeln!(
                    out,
                    "- {}: {}{previous}{note}",
                    plain(&m.label),
                    format_value(value.as_ref(), &m.format)
                );
            }
            out.push('\n');
        }
        Block::Chart(chart) => {
            let _ = writeln!(out, "**{}**\n", plain(&chart.title));
            if let Some(description) = &chart.description {
                let _ = writeln!(out, "{}\n", plain(description));
            }
            let mut header = vec![chart.x_label.clone().unwrap_or_else(|| chart.x.clone())];
            header.extend(chart.y.clone());
            let points = points(&rows, chart);
            table(
                out,
                &header,
                points.into_iter().map(|p| {
                    let mut cells = vec![p.label];
                    cells.extend(p.values.iter().map(|v| {
                        format_value(v.map(Value::from).as_ref(), &chart.format)
                    }));
                    cells
                }),
            );
        }
        Block::Table(spec) => {
            let _ = writeln!(out, "**{}**\n", plain(&spec.title));
            // Detail-only fields follow the columns.
            let mut columns = spec.columns.clone();
            for key in &spec.details {
                if !columns.iter().any(|c| &c.key == key) {
                    columns.push(Column {
                        key: key.clone(),
                        label: key.clone(),
                        format: Format::default(),
                        total: None,
                    });
                }
            }
            let header: Vec<String> = columns.iter().map(|c| c.label.clone()).collect();
            table(
                out,
                &header,
                rows.iter().map(|row| {
                    columns
                        .iter()
                        .map(|c| format_value(row.get(&c.key), &c.format))
                        .collect()
                }),
            );
        }
        Block::Text(text) => {
            let _ = writeln!(out, "{}\n", plain(text));
        }
        Block::Note { title, text, .. } => {
            let title = title
                .as_ref()
                .map(|t| format!("**{}**: ", plain(t)))
                .unwrap_or_default();
            let _ = writeln!(out, "> {title}{}\n", plain(text));
        }
        Block::Facts(facts) => {
            for (label, value) in facts {
                let _ = writeln!(out, "- {}: {}", plain(label), plain(value));
            }
            out.push('\n');
        }
        Block::Outline { kind, items } => {
            outline(out, items, *kind, 0);
            out.push('\n');
        }
        Block::Words(words) => {
            let _ = writeln!(out, "{words}\n");
        }
    }
}

pub fn to_markdown(report: &Report) -> String {
    let mut out = String::new();
    if !report.title.is_empty() {
        let _ = writeln!(out, "## {}\n", plain(&report.title));
    }
    for line in [&report.subtitle, &report.source].into_iter().flatten() {
        let _ = writeln!(out, "{}\n", plain(line));
    }
    for section in &report.sections {
        if let Some(title) = &section.title {
            let _ = writeln!(out, "### {}\n", plain(title));
        }
        if let Some(description) = &section.description {
            let _ = writeln!(out, "{}\n", plain(description));
        }
        for one in &section.blocks {
            block(&mut out, report, one);
        }
    }
    out.trim_end().to_string()
}

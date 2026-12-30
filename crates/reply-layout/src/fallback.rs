//! Any layout written out as plain Markdown, so nothing is ever shown as raw
//! code where it cannot be drawn (copy, export, a narrow place).

use std::fmt::Write as _;

use crate::fence::{Block, Body, Node, NoteLine};
use crate::lang::model::{Page, Part, PartKind, YesNo};
use crate::live::format_live;
use crate::text::inline_runs;

/// A field without its colour tags; `code` stays code.
pub fn plain(text: &str) -> String {
    inline_runs(text)
        .into_iter()
        .map(|run| {
            if run.code {
                format!("`{}`", run.text)
            } else {
                run.text
            }
        })
        .collect()
}

/// A field inside a table cell.
fn cell(text: &str) -> String {
    plain(text).replace('|', "\\|")
}

fn heading(out: &mut String, title: &str) {
    if !title.is_empty() {
        let _ = writeln!(out, "**{}**\n", plain(title));
    }
}

fn table(out: &mut String, header: &[String], rows: impl IntoIterator<Item = Vec<String>>) {
    let _ = writeln!(out, "| {} |", header.join(" | "));
    let _ = writeln!(out, "|{}", " --- |".repeat(header.len()));
    for row in rows {
        let _ = writeln!(out, "| {} |", row.join(" | "));
    }
}

fn with_caption(title: &str, caption: &Option<String>) -> String {
    match caption {
        Some(caption) => format!("{} ({})", plain(title), plain(caption)),
        None => plain(title),
    }
}

fn tree(out: &mut String, nodes: &[Node], depth: usize) {
    for node in nodes {
        let _ = writeln!(
            out,
            "{}- {}",
            "  ".repeat(depth),
            with_caption(&node.title, &node.caption)
        );
        tree(out, &node.children, depth + 1);
    }
}

/// One single-block layout.
pub fn block(block: &Block) -> String {
    let mut out = String::new();
    let o = &mut out;
    match &block.body {
        Body::Facts { title, facts } => {
            heading(o, title);
            for fact in facts {
                let value = with_caption(&fact.value, &fact.caption);
                let _ = writeln!(o, "- {}: {value}", plain(&fact.label));
            }
        }
        Body::Flow { steps } => {
            for (at, items) in steps.iter().enumerate() {
                let side: Vec<String> = items
                    .iter()
                    .map(|i| with_caption(&i.title, &i.caption))
                    .collect();
                let _ = writeln!(o, "{}. {}", at + 1, side.join(" / "));
            }
        }
        Body::Note { title, lines } => {
            heading(o, title);
            for line in lines {
                let _ = match line {
                    NoteLine::Pair { label, value } => {
                        writeln!(o, "- {}: {}", plain(label), plain(value))
                    }
                    NoteLine::Text(text) => writeln!(o, "{}", plain(text)),
                };
            }
        }
        Body::Bars { title, bars } => {
            heading(o, title);
            for bar in bars {
                let shown = with_caption(&bar.shown, &bar.caption);
                let _ = writeln!(o, "- {}: {shown}", plain(&bar.label));
            }
        }
        Body::Pairs { title, pairs } => {
            heading(o, title);
            for pair in pairs {
                let _ = writeln!(o, "- {}: {}", plain(&pair.label), plain(&pair.value));
            }
        }
        Body::Compare {
            title,
            heading: aspect,
            options,
            rows,
        } => {
            heading(o, title);
            let header: Vec<String> = std::iter::once(aspect)
                .chain(options)
                .map(|t| cell(t))
                .collect();
            table(
                o,
                &header,
                rows.iter().map(|row| {
                    std::iter::once(&row.label)
                        .chain(&row.values)
                        .map(|t| cell(t))
                        .collect()
                }),
            );
        }
        Body::Checklist { title, items } => {
            heading(o, title);
            for item in items {
                let _ = writeln!(
                    o,
                    "- {}: {}",
                    item.status.label(),
                    with_caption(&item.title, &item.caption)
                );
            }
        }
        Body::Timeline { title, items } => {
            heading(o, title);
            for item in items {
                let what = with_caption(&item.title, &item.caption);
                let _ = writeln!(o, "- {}: {what}", plain(&item.when));
            }
        }
        Body::Tree { title, nodes } => {
            heading(o, title);
            tree(o, nodes, 0);
        }
        Body::Report { spec } => {
            if let Some(spec) = spec {
                o.push_str(&crate::report::to_markdown(&crate::report::read(spec)));
            }
        }
    }
    out
}

fn part(out: &mut String, part: &Part) {
    match &part.kind {
        PartKind::Title(title) => {
            let _ = writeln!(out, "## {}", plain(title));
        }
        PartKind::Link {
            title,
            source,
            caption,
            badge,
        } => {
            let _ = write!(out, "[{}]({})", plain(title), source.url);
            for extra in [caption, badge].into_iter().flatten() {
                let _ = write!(out, " · {}", plain(extra));
            }
            out.push('\n');
        }
        PartKind::Sources(sources) => {
            for source in sources {
                let title = source.title.as_deref().unwrap_or(&source.host);
                let _ = writeln!(out, "- [{}]({})", plain(title), source.url);
            }
        }
        PartKind::Text(text) => {
            let _ = writeln!(out, "{}", plain(text));
        }
        PartKind::Stats { title, stats, .. } => {
            heading(out, title.as_deref().unwrap_or_default());
            for stat in stats {
                let _ = write!(out, "- {}: {}", plain(&stat.label), plain(&stat.value));
                for extra in [&stat.delta, &stat.note, &stat.badge].into_iter().flatten() {
                    let _ = write!(out, " · {}", plain(extra));
                }
                out.push('\n');
            }
        }
        PartKind::Diagram {
            title,
            columns,
            edges,
            ..
        } => {
            heading(out, title);
            for (c, column) in columns.iter().enumerate() {
                let _ = writeln!(out, "- {}", plain(&column.label));
                for (n, node) in column.nodes.iter().enumerate() {
                    let _ = write!(out, "  - {}", with_caption(&node.title, &node.caption));
                    let to: Vec<String> = edges
                        .iter()
                        .filter(|e| e.from == (c, n))
                        .map(|e| {
                            let target = plain(&columns[e.to.0].nodes[e.to.1].title);
                            match &e.label {
                                Some(label) => format!("{target} ({})", plain(label)),
                                None => target,
                            }
                        })
                        .collect();
                    if !to.is_empty() {
                        let _ = write!(out, " → {}", to.join(", "));
                    }
                    out.push('\n');
                }
            }
        }
        PartKind::Controls { title, inputs, .. } => {
            heading(out, title);
            for input in inputs {
                let value = format_live(input.value, input.unit.as_deref().unwrap_or_default());
                let _ = writeln!(out, "- {}: {value}", plain(&input.label));
            }
        }
        PartKind::Plot(plot) => {
            heading(out, &plot.title);
            let unit = plot.unit.as_deref().unwrap_or_default();
            let header: Vec<String> = std::iter::once(cell(&plot.axis_label))
                .chain(plot.series.iter().map(|s| cell(&s.label)))
                .collect();
            // Five readings across the axis stand for the curve.
            let count = plot.series.first().map_or(0, |s| s.points.len());
            let rows = (0..5).filter(|_| count > 0).map(|i| {
                let at = (count - 1) * i / 4;
                let x = plot.series[0].points[at].x;
                std::iter::once(format_live(x, ""))
                    .chain(plot.series.iter().map(|s| {
                        s.points
                            .get(at)
                            .and_then(|p| p.y)
                            .map_or_else(|| "—".to_string(), |y| format_live(y, unit))
                    }))
                    .collect()
            });
            table(out, &header, rows);
        }
        PartKind::Split {
            title,
            segments,
            total,
        } => {
            heading(out, title);
            for segment in segments {
                let share = segment.value / total * 100.0;
                let _ = writeln!(
                    out,
                    "- {}: {} ({share:.0}%)",
                    plain(&segment.label),
                    segment.shown
                );
            }
        }
        PartKind::Grid {
            title,
            corner,
            columns,
            rows,
            legend,
        } => {
            heading(out, title);
            let header: Vec<String> = std::iter::once(corner)
                .chain(columns)
                .map(|t| cell(t))
                .collect();
            let (yes, no) = legend
                .as_ref()
                .map_or(("yes", "no"), |(y, n)| (y.as_str(), n.as_str()));
            table(
                out,
                &header,
                rows.iter().map(|row| {
                    std::iter::once(cell(&row.label))
                        .chain(row.cells.iter().map(|c| match c.mark {
                            Some(YesNo::Yes) => cell(yes),
                            Some(YesNo::No) => cell(no),
                            None => cell(&c.text),
                        }))
                        .collect()
                }),
            );
        }
        PartKind::Chips { title, chips } => {
            heading(out, title);
            let words: Vec<String> = chips
                .iter()
                .map(|c| with_caption(&c.item.title, &c.item.caption))
                .collect();
            let _ = writeln!(out, "{}", words.join(" · "));
        }
        PartKind::Row { parts, .. } => parts_into(out, parts),
        PartKind::Tabs { title, tabs } => {
            heading(out, title.as_deref().unwrap_or_default());
            for tab in tabs {
                heading(out, &tab.label);
                parts_into(out, &tab.parts);
            }
        }
        PartKind::Section { title, parts, .. } => {
            heading(out, title);
            parts_into(out, parts);
        }
        PartKind::Callout { title, body, .. } => {
            if title.is_empty() {
                let _ = writeln!(out, "> {}", plain(body));
            } else {
                let _ = writeln!(out, "> **{}**: {}", plain(title), plain(body));
            }
        }
        PartKind::Divider(label) => {
            let _ = writeln!(out, "---");
            heading(out, label.as_deref().unwrap_or_default());
        }
        PartKind::Block {
            heading: title,
            block: inner,
        } => {
            heading(out, title.as_deref().unwrap_or_default());
            out.push_str(&block(inner));
        }
    }
}

fn parts_into(out: &mut String, parts: &[Part]) {
    for one in parts {
        part(out, one);
        out.push('\n');
    }
}

/// A whole `aurora-ui` page. Problems are not part of the answer.
pub fn page(page: &Page) -> String {
    let mut out = String::new();
    parts_into(&mut out, &page.parts);
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    #[test]
    fn every_part_reads_as_words_and_never_as_its_own_code() {
        let source = concat!(
            "root = Page(\"All\", [a, b, c, d, e, f, g, h, i])\n",
            "a = Stats([Stat(\"Failed\", 3, \"of 40\", \"bad\")])\n",
            "b = Facts(\"Stack\", [\"Runtime | Rust [good]\"])\n",
            "c = Split(\"Share\", [\"A | 1\", \"B | 3\"])\n",
            "d = Grid(\"G\", [\"x | a\", \"one | yes\"])\n",
            "e = Chips([\"The\", \"cat\"])\n",
            "f = Diagram(\"D\", [Column(\"In\", [Node(\"a\")]), Column(\"Out\", [Node(\"b\")])])\n",
            "g = Plot(\"P\", [\"y | x\"], \"x | 0 | 4\")\n",
            "h = Callout(\"Note\", \"Read this\")\n",
            "i = Tabs([Tab(\"One\", [Text(\"inside\")])])\n",
        );
        let page = crate::parse_ui(source, true, &HashMap::new());
        assert_eq!(page.problems, Vec::<String>::new());
        let text = super::page(&page);
        for words in [
            "## All",
            "Failed: 3 · of 40",
            "Runtime: Rust",
            "A: 1 (25%)",
            "| one | yes |",
            "The · cat",
            "a → b",
            "| 4 | 4 |",
            "> **Note**: Read this",
            "inside",
        ] {
            assert!(text.contains(words), "{words}\n{text}");
        }
        assert!(!text.contains("Page(") && !text.contains("[bad]") && !text.contains("[good]"));
    }
}

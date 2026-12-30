//! `aurora-report`, against today's cases (`canvas-sdk/reporting/Report.test.tsx`
//! and `data.ts`) on today's own example.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::report::{
    aggregate, domain, filter_rows, format_value, numeric_axis, points, read, to_markdown,
    Aggregate, Block, ChartKind, FilterValue, Format, Report, Row, Style,
};
use crate::split::{split, Segment};

const ROYALTIES: &str =
    include_str!("../../../../engine/src/tools/canvas/report-example.json");

fn royalties() -> Report {
    let report = read(&serde_json::from_str(ROYALTIES).unwrap());
    assert_eq!(report.problems, Vec::<String>::new());
    report
}

fn money(digits: u8) -> Format {
    Format {
        style: Style::Currency,
        currency: Some("USD".into()),
        digits: Some(digits),
    }
}

fn earnings(rows: &[&Row]) -> String {
    let sum = aggregate(rows, Some("earnings"), Aggregate::Sum).map(Value::from);
    format_value(sum.as_ref(), &money(4))
}

#[test]
fn royalty_totals_follow_the_filters() {
    let report = royalties();
    assert_eq!(report.views(), ["Earnings", "Streams"]);
    let all: Vec<&Row> = report.rows.iter().collect();
    assert_eq!(earnings(&all), "$17.9138");
    let mut set = HashMap::new();
    set.insert(
        "platform".to_string(),
        FilterValue::Many(vec![json!("Spotify").to_string()]),
    );
    assert_eq!(
        earnings(&filter_rows(&report.rows, &report.filters, &set)),
        "$5.1168"
    );
    set.clear();
    set.insert(
        "streams".to_string(),
        FilterValue::Range("10000".into(), String::new()),
    );
    assert!(filter_rows(&report.rows, &report.filters, &set).is_empty());
}

#[test]
fn values_read_as_today_writes_them() {
    let plain = Format::default();
    let of = |v: Value, f: &Format| format_value(Some(&v), f);
    assert_eq!(of(json!(10626), &plain), "10,626");
    assert_eq!(of(json!(1234567.5), &plain), "1,234,567.5");
    assert_eq!(of(json!(-1.5), &money(2)), "-$1.50");
    assert_eq!(of(json!(null), &plain), "Not available");
    let percent = Format {
        style: Style::Percent,
        ..Format::default()
    };
    assert_eq!(of(json!(0.155), &percent), "15.5%");
    let bytes = Format {
        style: Style::Bytes,
        ..Format::default()
    };
    assert_eq!(of(json!(1536), &bytes), "1.5 KiB");
}

#[test]
fn every_chart_kind_reads_and_has_finite_marks() {
    let data = json!([{ "category": 1, "a": 4, "b": 3 }, { "category": 2, "a": 0, "b": 2 }]);
    for (name, kind) in ChartKind::ALL {
        let report = read(&json!({ "title": "T", "data": data, "sections": [{ "blocks": [
            { "type": "chart", "kind": name, "x": "category", "y": ["a", "b"] }
        ] }] }));
        let Block::Chart(chart) = &report.sections[0].blocks[0] else {
            panic!("{name} is not a chart");
        };
        assert_eq!(chart.kind, kind);
        let rows: Vec<&Row> = report.rows.iter().collect();
        let found = points(&rows, chart);
        assert_eq!(found.len(), 2);
        let (low, high) = domain(&found, &[0, 1], false);
        let axis = numeric_axis(low, high, 5);
        assert!(axis.high > axis.low && axis.ticks.iter().all(|t| t.is_finite()));
    }
}

#[test]
fn nothing_in_a_report_goes_missing() {
    let report = read(&json!({
        "title": "Odd one",
        "extra": "top words",
        "data": [{ "name": "Ada", "score": 7 }, "stray record"],
        "filters": [{ "field": "name", "kind": "wheel" }],
        "sections": [
            { "title": "Known", "mood": "cheerful", "blocks": [
                { "type": "gauge", "label": "Pressure", "reading": 42 },
                { "type": "chart", "kind": "pie", "x": "name", "y": ["score"] },
                { "type": "chart", "title": "No axes here" },
                { "type": "text", "text": "Plain words." }
            ] },
            { "heading": "Loose section", "body": ["alpha", "beta"] }
        ]
    }));
    let text = to_markdown(&report);
    let said = report.problems.join("\n");
    for words in [
        "Pressure",
        "reading: 42",
        "No axes here",
        "Plain words.",
        "Loose section",
        "beta",
    ] {
        assert!(text.contains(words), "{words}\n{text}");
    }
    for words in ["top words", "cheerful", "stray record", "wheel", "pie"] {
        assert!(said.contains(words), "{words}\n{said}");
    }
    // No block drew the records well enough to stand alone: the chart did.
    assert!(text.contains("| Ada | 7 |"), "{text}");
}

#[test]
fn records_nothing_draws_get_a_table_of_their_own() {
    let report = read(&json!({ "title": "T", "data": [{ "k": "only here" }], "sections": [] }));
    assert!(to_markdown(&report).contains("only here"));
}

#[test]
fn untitled_parts_are_named_and_a_wrong_field_is_said() {
    let data = json!([{ "platform": "Deezer", "streams": 8612 }]);
    let report = read(&json!({ "title": "Royalties", "data": data, "sections": [
        { "title": "Next batch", "blocks": [
            { "type": "table", "columns": [{ "key": "plays", "label": "Plays" }] },
            { "type": "chart", "kind": "bar", "x": "platform", "y": ["streams"] }
        ] }
    ] }));
    let Block::Table(table) = &report.sections[0].blocks[0] else {
        panic!("not a table");
    };
    let Block::Chart(chart) = &report.sections[0].blocks[1] else {
        panic!("not a chart");
    };
    assert_eq!(table.title, "Next batch");
    assert_eq!(chart.title, "streams by platform");
    assert!(report.problems.join("\n").contains("data has no field \"plays\""));
}

#[test]
fn a_document_is_cut_at_its_layout_fences_only() {
    let parts = split("Intro\n\n```rust\nfn x() {}\n```\n\n````aurora-report\n{\"title\":\"T\"}\n````\n\nAfter\n\n```aurora-facts\na: b");
    assert_eq!(parts.len(), 4);
    assert!(matches!(&parts[0], Segment::Markdown(m) if m.contains("fn x() {}\n```")));
    assert!(matches!(&parts[1], Segment::Layout { language, closed: true, .. } if language == "aurora-report"));
    assert!(matches!(&parts[2], Segment::Markdown(m) if m.trim() == "After"));
    assert!(matches!(&parts[3], Segment::Layout { closed: false, .. }));
}

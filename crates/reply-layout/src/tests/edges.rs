//! `ui.test.ts`: styled diagrams and bar plots; and input no model should send.

use super::ui::{diagram, page, plot};
use crate::text::Tone;

#[test]
fn parses_diagram_tones_badges_labelled_links_and_bar_plots() {
    let source = [
        "root = Page([dia, chart])",
        "dia = Diagram(\"Auth\", [Column(\"In\", [Node(\"Client\", \"Browser\", [\"Gateway -> HTTPS\"], tone: \"info\", badge: \"SPA\")]), Column(\"Edge\", [Node(\"Gateway\", \"JWT verify\", tone: \"good\")])], layout: \"horizontal\")",
        "chart = Plot(\"Load\", [\"Requests | x * 10 | good\", \"Errors | x | bad\"], \"Hour | 1 | 6\", \"\", area: false, kind: \"bar\", height: 220)",
    ]
    .join("\n")
        + "\n";
    let layout = page(&source, true);
    assert_eq!(layout.problems, Vec::<String>::new());
    let (columns, edges) = diagram(&layout.parts[0]);
    let client = &columns[0].nodes[0];
    assert_eq!(
        (client.title.as_str(), client.tone, client.badge.as_deref()),
        ("Client", Some(Tone::Info), Some("SPA"))
    );
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].label.as_deref(), Some("HTTPS"));
    let chart = plot(&layout.parts[1]);
    assert_eq!((chart.area, chart.bars), (Some(false), true));
    let tones: Vec<_> = chart.series.iter().map(|s| s.tone).collect();
    assert_eq!(tones, [Some(Tone::Good), Some(Tone::Bad)]);
}

#[test]
fn hostile_input_is_refused_and_not_followed() {
    let deep = format!("a = {}", "[".repeat(5_000));
    assert!(page(&deep, true).parts.is_empty());
    // Uneven text, unknown names and stray bytes never panic.
    for source in [
        "=",
        "root = Page(",
        "a = Stats([Stat(",
        "é = Text(\"é\\",
        "{}{}",
        "a = -",
    ] {
        let _ = page(source, false);
        let _ = page(source, true);
    }
}

//! `ui.test.ts`.

use std::collections::HashMap;

use crate::fence::{Body, Item, NoteLine};
use crate::lang::expr::{read_statement, Call, Fail, Value};
use crate::lang::model::*;
use crate::lang::{parse_ui, trace};
use crate::text::Tone;

/// The probe's card 03: an architecture reply, written in the language.
const GADGET: &str = r#"root = Page([scale, stack, t1, gates, boundary, request, start, docs])
scale = Stats([Stat("Route handlers", 94), Stat("\"use client\" files", 189), Stat("/api fetch call sites", 149), Stat("Admin files with role checks", 37)])
stack = Facts("Stack", ["Framework | Next.js 16 | App Router, React 19", "Data | Prisma 7 + PostgreSQL | `@prisma/adapter-pg`", "Auth | NextAuth v5 | JWT sessions, no Prisma adapter"])
t1 = Text("Four surfaces share one app, and one file outside `app/` runs before all of them.")
gates = Diagram("Routing and gates", [surfaces, gate, checks, data])
surfaces = Column("Surfaces", [Node("Storefront", "`app/(client)/**`"), Node("Admin", "`app/admin/**`"), Node("Auth", "`app/auth/(shell)/**`"), Node("REST API", "`app/api/**/route.ts`")])
gate = Column("First gate", [Node("`proxy.ts`", "Reads the JWT cookie, redirects or 401/403s by role")])
checks = Column("Second check", [Node("Admin layout", "Re-checks session and role"), Node("Route handlers", "Role test in 37 files"), Node("RSC pages", "Cached or `force-dynamic`")])
data = Column("Data", [Node("Prisma 7", "PostgreSQL")])
boundary = Compare("Server / client boundary", ["Aspect | Server | Client", "Rendering | RSC by default | `\"use client\"` files", "Server Actions | One stub file | Not used"])
request = Flow("Request lifecycle", ["Enter | `proxy.ts` reads the JWT cookie", "Gate | `/admin` → signin; `/api/admin` → 401/403", "Render | RSC page queries Prisma directly"])
start = Pairs("Where to start reading", ["Routing + gates | `proxy.ts`, `app/admin/layout.tsx`", "Write path | `app/api/orders/route.ts:107`"])
docs = Note("Docs lag the code", ["Doc | `DOCS/01-ARCHITECTURE.md`", "Reality | `middleware.ts` is now `proxy.ts`"], "Trust the source over the doc.")
"#;

/// Ohm's law as a live page: two inputs, one value, every part reading them.
const OHM: &str = r#"root = Page([inputs, result, facts, curve])
v = Slider("Source voltage", 12, 0, 24, 0.5, "V")
r = Slider("Resistance", 6, 1, 20, 0.5, "Ω")
amps = Calc("v / r")
inputs = Controls("Circuit", [v, r])
result = Stats([Stat("Current", "{amps : A 2}"), Stat("Power", "{v * amps : W 1}", "", "warn")])
facts = Facts("Worked", ["I = V / R | {v} V / {r} Ω = {amps : A 2}"])
curve = Plot("Current against resistance", ["I | v / x"], "Resistance | 1 | 20", "A 2", ["Now | r"])
"#;

pub(super) fn page(source: &str, closed: bool) -> Page {
    parse_ui(source, closed, &HashMap::new())
}

fn moved(source: &str, values: &[(&str, f64)]) -> Page {
    let values = values.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    parse_ui(source, true, &values)
}

fn kind_name(part: &Part) -> &'static str {
    match &part.kind {
        PartKind::Title(_) => "title",
        PartKind::Link { .. } => "link",
        PartKind::Sources(_) => "sources",
        PartKind::Text(_) => "text",
        PartKind::Stats { .. } => "stats",
        PartKind::Diagram { .. } => "diagram",
        PartKind::Controls { .. } => "controls",
        PartKind::Plot(_) => "plot",
        PartKind::Split { .. } => "split",
        PartKind::Grid { .. } => "grid",
        PartKind::Chips { .. } => "chips",
        PartKind::Row { .. } => "row",
        PartKind::Tabs { .. } => "tabs",
        PartKind::Section { .. } => "section",
        PartKind::Callout { .. } => "callout",
        PartKind::Divider(_) => "divider",
        PartKind::Block { block, .. } => match block.body {
            Body::Facts { .. } => "facts",
            Body::Flow { .. } => "flow",
            Body::Note { .. } => "note",
            Body::Bars { .. } => "bars",
            Body::Pairs { .. } => "pairs",
            Body::Compare { .. } => "compare",
            Body::Checklist { .. } => "checklist",
            Body::Timeline { .. } => "timeline",
            Body::Tree { .. } => "tree",
            Body::Report { .. } => "report",
        },
    }
}

fn kinds(page: &Page) -> Vec<&'static str> {
    page.parts.iter().map(kind_name).collect()
}

fn body(part: &Part) -> &Body {
    match &part.kind {
        PartKind::Block { block, .. } => &block.body,
        other => panic!("not a block: {other:?}"),
    }
}

fn stats(part: &Part) -> &[Stat] {
    match &part.kind {
        PartKind::Stats { stats, .. } => stats,
        other => panic!("not stats: {other:?}"),
    }
}

fn values(page: &Page) -> Vec<String> {
    let part = page
        .parts
        .iter()
        .find(|p| kind_name(p) == "stats")
        .expect("no stats");
    stats(part).iter().map(|s| s.value.clone()).collect()
}

pub(super) fn diagram(part: &Part) -> (&[Column], &[Edge]) {
    match &part.kind {
        PartKind::Diagram { columns, edges, .. } => (columns, edges),
        other => panic!("not a diagram: {other:?}"),
    }
}

pub(super) fn plot(part: &Part) -> &Plot {
    match &part.kind {
        PartKind::Plot(plot) => plot,
        other => panic!("not a plot: {other:?}"),
    }
}

fn edge(from: NodeAt, to: NodeAt) -> Edge {
    Edge {
        from,
        to,
        label: None,
        tone: None,
    }
}

const NONE: [String; 0] = [];

#[test]
fn reads_a_whole_answer_every_part_in_root_order() {
    let layout = page(GADGET, true);
    assert_eq!(layout.problems, NONE);
    assert_eq!(
        kinds(&layout),
        ["stats", "facts", "text", "diagram", "compare", "flow", "pairs", "note"]
    );
    assert_eq!(values(&layout), ["94", "189", "149", "37"]);
    assert_eq!(stats(&layout.parts[0])[1].label, "\"use client\" files");
    let Body::Facts { title, facts } = body(&layout.parts[1]) else {
        panic!("facts")
    };
    assert_eq!((title.as_str(), facts.len()), ("Stack", 3));
    let Body::Compare { options, .. } = body(&layout.parts[4]) else {
        panic!("compare")
    };
    assert_eq!(options, &["Server", "Client"]);
    assert!(
        matches!(&layout.parts[5].kind, PartKind::Block { heading: Some(h), .. } if h == "Request lifecycle")
    );
    let Body::Note { lines, .. } = body(&layout.parts[7]) else {
        panic!("note")
    };
    assert_eq!(
        lines.last(),
        Some(&NoteLine::Text("Trust the source over the doc.".into()))
    );
    let (columns, edges) = diagram(&layout.parts[3]);
    assert_eq!(
        columns.iter().map(|c| c.nodes.len()).collect::<Vec<_>>(),
        [4, 1, 3, 1]
    );
    // Fan in 4 → 1, fan out 1 → 3, fan in 3 → 1.
    assert_eq!(edges.len(), 4 + 3 + 3);
}

#[test]
fn draws_each_part_when_its_line_ends_and_never_a_fault_mid_stream() {
    let mut drawn = 0;
    let boundaries: Vec<usize> = GADGET.char_indices().map(|(i, _)| i).skip(1).collect();
    for at in boundaries.into_iter().step_by(7) {
        let layout = page(&GADGET[..at], false);
        assert_eq!(layout.problems, NONE, "cut at {at}");
        assert!(layout.parts.len() >= drawn);
        drawn = layout.parts.len();
    }
    assert_eq!(page(GADGET, false).parts.len(), 8);
    let partial = "root = Page([a, b])\na = Text(\"first\")\nb = Text(\"seco";
    assert_eq!(kinds(&page(partial, false)), ["text"]);
}

#[test]
fn waits_for_a_name_the_root_lists() {
    let source = "root = Page([a, later])\na = Text(\"here\")\n";
    assert_eq!(page(source, false).problems, NONE);
    assert_eq!(page(source, false).parts.len(), 1);
    assert_eq!(page(source, true).problems, ["later — used but never written"]);
}

#[test]
fn reads_a_wrapped_statement_once_its_brackets_close() {
    let source = "root = Page([stack])\nstack = Facts(\"Stack\", [\n  \"Runtime | Rust\",\n  \"Interface | React\"\n])\n";
    let cut = source.find("  \"Interface").unwrap();
    assert!(page(&source[..cut], false).parts.is_empty());
    let layout = page(source, true);
    assert_eq!(layout.problems, NONE);
    let Body::Facts { facts, .. } = body(&layout.parts[0]) else {
        panic!("facts")
    };
    assert_eq!(facts.len(), 2);
}

#[test]
fn never_reads_a_title_as_a_row() {
    let layout = page("root = Page([f, s])\nf = Facts(\"A | B\", [\"Runtime | Rust\"])\ns = Flow(\"Order\", [\"Validate\", \"Commit | One transaction\"])\n", true);
    assert_eq!(layout.problems, NONE);
    let Body::Facts { title, facts } = body(&layout.parts[0]) else {
        panic!("facts")
    };
    assert_eq!((title.as_str(), facts.len()), ("A | B", 1));
    assert!(
        matches!(&layout.parts[1].kind, PartKind::Block { heading: Some(h), .. } if h == "Order")
    );
    let Body::Flow { steps } = body(&layout.parts[1]) else {
        panic!("flow")
    };
    assert_eq!(steps.len(), 2);
}

#[test]
fn names_what_it_could_not_read_and_draws_the_rest() {
    let layout = page("root = Page([a, b, c, d])\na = Chart(\"x\")\nb = Text(\"kept\")\nc = Facts(\"T\", [\"only one field\"])\nd = Text(\"unclosed\nstray line\n", true);
    assert_eq!(kinds(&layout), ["text"]);
    let has = |part: &str| layout.problems.iter().any(|p| p.contains(part));
    assert!(has("a — unknown part \"Chart\""), "{:?}", layout.problems);
    assert!(has("c: only one field"));
    assert!(has("never closed"));
}

#[test]
fn reads_a_long_part_written_one_row_per_line() {
    let rows: Vec<String> = (0..23)
        .map(|i| format!("  \"{} | Module {i}\",", usize::from(i != 0)))
        .collect();
    let source = format!(
        "modules = Tree([\n{}\n  \"1 | client | Electron 41 | the main product\",\n  \"0 | services |\"\n])\n",
        rows.join("\n")
    );
    let layout = page(&source, true);
    assert_eq!(layout.problems, NONE);
    let Body::Tree { nodes, .. } = body(&layout.parts[0]) else {
        panic!("tree")
    };
    assert_eq!(nodes.len(), 2);
    let last = nodes[0].children.last().unwrap();
    assert_eq!(last.title, "client");
    assert_eq!(last.caption.as_deref(), Some("Electron 41 · the main product"));
    assert!(last.children.is_empty());
}

#[test]
fn reports_a_part_written_but_never_placed() {
    let layout = page("root = Page([a])\na = Text(\"x\")\nlost = Text(\"y\")\n", true);
    assert_eq!(layout.problems, ["lost — written but not placed in root"]);
}

#[test]
fn without_a_root_draws_every_top_level_part() {
    let layout = page("Text(\"intro\")\ncol = Column(\"C\", [Node(\"n\")])\nd = Diagram(\"D\", [col])\nnote = Note(\"N\", [\"File | a.ts\"])\n", true);
    assert_eq!(layout.problems, NONE);
    assert_eq!(kinds(&layout), ["text", "diagram", "note"]);
}

#[test]
fn uses_named_links_instead_of_the_fan() {
    let layout = page(
        "root = Page([d])\nd = Diagram(\"D\", [Column(\"A\", [Node(\"x\", [\"p\"]), Node(\"y\", \"caption\", [\"q\", \"missing\"])]), Column(\"B\", [Node(\"p\"), Node(\"q\")])])\n",
        true,
    );
    let (columns, edges) = diagram(&layout.parts[0]);
    assert_eq!(edges, [edge((0, 0), (1, 0)), edge((0, 1), (1, 1))]);
    assert_eq!(columns[0].nodes[1].title, "y");
    assert_eq!(columns[0].nodes[1].caption.as_deref(), Some("caption"));
    assert_eq!(
        layout.problems,
        ["d — \"y\" links to \"missing\", which is not a node in this diagram"]
    );
}

#[test]
fn runtime_paths_are_shared_endpoints_even_without_a_storage_column() {
    let layout = page(r#"root = Page([runtime])
runtime = Diagram("Runtime paths", [page, juce], layout: "horizontal")
page = Column("Page", [Node("preview.ts", ["Editor -> fetch clip"])])
juce = Column("JUCE plugin", [Node("Editor", ["Bank"]), Node("Bank", ["output/bank -> presets.json"]), Node("Matcher", ["output/bank -> match_vectors.f32", "output/models -> clap_audio.onnx"])])
"#, true);
    assert_eq!(layout.problems, NONE);
    let (columns, edges) = diagram(&layout.parts[0]);
    assert_eq!(columns.len(), 3);
    assert_eq!(columns[2].nodes.len(), 2);
    assert_eq!(columns[2].nodes[0].title, "output/bank");
    assert_eq!(columns[2].nodes[1].title, "output/models");
    assert_eq!(edges.len(), 5);
    assert_eq!(edges[2].to, edges[3].to);
    assert_eq!(edges[3].label.as_deref(), Some("match_vectors.f32"));
    let (lit, _) = trace((0, 0), edges);
    assert!(lit.contains(&(2, 0)) && !lit.contains(&(2, 1)));
}

#[test]
fn links_a_node_to_any_node_in_the_diagram() {
    let source = [
        "root = Page([arch])",
        "arch = Diagram(\"Architecture\", [transport, router, exec, android, store])",
        "store = Column(\"Storage\", [Node(\"SharedPrefsManager\"), Node(\"AppDatabase (Room)\")])",
        "transport = Column(\"Transport\", [Node(\"FarmWebSocketService\", \"Owns `/ws/v5/device`\", [\"CommandRouter\", \"Outbox\", \"NativeH264StreamManager\"]), Node(\"FcmWakeService\", [\"FarmWebSocketService\"])])",
        "router = Column(\"Routing\", [Node(\"Catalog & Validation\", [\"CommandRouter\"]), Node(\"CommandRouter\", [\"CommandExecutor\"]), Node(\"Outbox\", [\"FarmWebSocketService\"])])",
        "exec = Column(\"Execution\", [Node(\"CommandExecutor\", [\"GestureService\", \"OtaInstaller\", \"MediaControlManager\"])])",
        "android = Column(\"Android\", [Node(\"GestureService\"), Node(\"NativeH264StreamManager\"), Node(\"OtaInstaller / FileReceiver\")])",
        "",
    ]
    .join("\n");
    let layout = page(&source, true);
    let (columns, edges) = diagram(&layout.parts[0]);
    let at = |title: &str| -> NodeAt {
        for (c, column) in columns.iter().enumerate() {
            if let Some(n) = column.nodes.iter().position(|node| node.title == title) {
                return (c, n);
            }
        }
        panic!("no node {title}")
    };
    for (from, to) in [
        ("FarmWebSocketService", "CommandRouter"),
        ("FarmWebSocketService", "NativeH264StreamManager"),
        ("FcmWakeService", "FarmWebSocketService"),
        ("Catalog & Validation", "CommandRouter"),
        ("Outbox", "FarmWebSocketService"),
        ("CommandExecutor", "OtaInstaller / FileReceiver"),
    ] {
        assert!(edges.contains(&edge(at(from), at(to))), "{from} → {to}");
    }
    assert_eq!(edges.len(), 9);
    assert_eq!(layout.problems, ["arch — \"CommandExecutor\" links to \"MediaControlManager\", which is not a node in this diagram"]);
    let (nodes, _) = trace((1, 2), edges);
    assert!(nodes.contains(&(0, 0)) && nodes.contains(&(3, 1)));
}

#[test]
fn does_not_guess_between_two_nodes_a_partial_name_fits() {
    let layout = page(
        "root = Page([d])\nd = Diagram(\"Stores\", [Column(\"Code\", [Node(\"Repository\", [\"Room\"])]), Column(\"Data\", [Node(\"PlayTrackerDb (Room)\"), Node(\"AppDatabase (Room)\")])])\n",
        true,
    );
    assert!(diagram(&layout.parts[0]).1.is_empty());
    assert_eq!(layout.problems, ["d — \"Repository\" links to \"Room\", which names more than one node"]);
}

#[test]
fn reads_a_link_card_and_sources_and_refuses_other_addresses() {
    let source = [
        "root = Page([card, cited, bad, bad2])",
        "card = Link(\"Open BS RoFormer on MVSep\", \"https://www.mvsep.com/en\", \"Official online audio separator\", \"Paid only\")",
        "cited = Sources([\"https://mvsep.com/algorithms\", \"Model page | https://github.com/ZFTurbo/x\", \"javascript:alert(1)\"])",
        "bad = Link(\"Local\", \"file:///C:/secret.txt\")",
        "bad2 = Link(\"No address\")",
    ]
    .join("\n")
        + "\n";
    let layout = page(&source, true);
    let PartKind::Link {
        title,
        source,
        caption,
        badge,
    } = &layout.parts[0].kind
    else {
        panic!("link")
    };
    assert_eq!(title, "Open BS RoFormer on MVSep");
    assert_eq!(source.url, "https://www.mvsep.com/en");
    assert_eq!(source.host, "mvsep.com");
    assert_eq!(caption.as_deref(), Some("Official online audio separator"));
    assert_eq!(badge.as_deref(), Some("Paid only"));
    let PartKind::Sources(sources) = &layout.parts[1].kind else {
        panic!("sources")
    };
    let read: Vec<_> = sources
        .iter()
        .map(|s| (s.url.as_str(), s.host.as_str(), s.title.as_deref()))
        .collect();
    assert_eq!(
        read,
        [
            ("https://mvsep.com/algorithms", "mvsep.com", None),
            ("https://github.com/ZFTurbo/x", "github.com", Some("Model page")),
        ]
    );
    assert_eq!(layout.parts.len(), 2);
    assert_eq!(
        layout.problems,
        [
            "cited — \"javascript:alert(1)\" is not an http(s) address",
            "bad — \"file:///C:/secret.txt\" is not an http(s) address",
            "bad2 — a link is Link(\"Title\", \"https://…\", \"Optional line\", \"Optional badge\")",
        ]
    );
}

#[test]
fn refuses_names_that_refer_to_each_other() {
    let layout = page("root = Page([a])\na = b\nb = a\n", true);
    assert!(layout.parts.is_empty());
    assert!(layout.problems.iter().any(|p| p.contains("loop")));
}

#[test]
fn reads_escapes_trailing_commas_and_a_semicolon() {
    let statement = read_statement("t = Text(\"say \\\"hi\\\"\",);").unwrap();
    assert_eq!(statement.name, "t");
    assert_eq!(
        statement.value,
        Value::Call(Call {
            name: "Text".into(),
            args: vec![Value::Str("say \"hi\"".into())],
            kwargs: Vec::new(),
        })
    );
    assert!(
        matches!(read_statement("t = Text(\"a\") extra"), Err(Fail::Bad(why)) if why.contains("after the part"))
    );
}

#[test]
fn starts_every_input_where_the_model_put_it() {
    let layout = page(OHM, true);
    assert_eq!(layout.problems, NONE);
    assert_eq!(kinds(&layout), ["controls", "stats", "facts", "plot"]);
    let inputs: Vec<_> = layout
        .inputs
        .iter()
        .map(|i| (i.id.as_str(), i.value, i.min, i.max, i.step, i.unit.as_deref()))
        .collect();
    assert_eq!(
        inputs,
        [
            ("v", 12.0, 0.0, 24.0, 0.5, Some("V")),
            ("r", 6.0, 1.0, 20.0, 0.5, Some("Ω")),
        ]
    );
    assert_eq!(values(&layout), ["2.00 A", "24.0 W"]);
    let Body::Facts { facts, .. } = body(&layout.parts[2]) else {
        panic!("facts")
    };
    assert_eq!(facts[0].value, "12 V / 6 Ω = 2.00 A");
}

#[test]
fn is_the_same_page_read_again_when_an_input_moves() {
    let layout = moved(OHM, &[("v", 24.0), ("r", 4.0)]);
    assert_eq!(layout.problems, NONE);
    assert_eq!(values(&layout), ["6.00 A", "144.0 W"]);
    let pairs: Vec<_> = layout.inputs.iter().map(|i| (i.value, i.start)).collect();
    assert_eq!(pairs, [(24.0, 12.0), (4.0, 6.0)]);
    let plot = plot(&layout.parts[3]);
    let first = plot.series[0].points[0];
    assert_eq!((first.x, first.y), (1.0, Some(24.0)));
    assert_eq!(
        plot.marks,
        [Mark {
            label: "Now".into(),
            x: 4.0,
            y: 6.0
        }]
    );
}

#[test]
fn ignores_a_saved_setting_the_input_can_no_longer_take() {
    let layout = moved(OHM, &[("v", 500.0), ("r", f64::NAN), ("gone", 3.0)]);
    assert_eq!(
        layout.inputs.iter().map(|i| i.value).collect::<Vec<_>>(),
        [12.0, 6.0]
    );
    assert_eq!(values(&layout), ["2.00 A", "24.0 W"]);
}

#[test]
fn reads_a_calc_written_before_the_values_it_uses() {
    let layout = page(
        "root = Page([c, s])\ntotal = Calc(\"subtotal * 1.2\")\nsubtotal = Calc(\"n * 5\")\nn = Slider(\"Items\", 4, 1, 10)\nc = Controls([n])\ns = Stats([Stat(\"Total\", \"{total : $}\")])\n",
        true,
    );
    assert_eq!(layout.problems, NONE);
    assert_eq!(values(&layout), ["$24.00"]);
    assert_eq!(layout.inputs[0].step, 1.0);
}

#[test]
fn takes_a_choice_value_from_its_options() {
    let source = "root = Page([c, s])\nplan = Choice(\"Plan\", 20, [\"Basic | 10\", \"Pro | 20\", \"Team | 45\"])\nc = Controls([plan])\ns = Stats([Stat(\"Per year\", \"{plan * 12 : $ 0}\")])\n";
    assert_eq!(values(&page(source, true)), ["$240"]);
    assert_eq!(values(&moved(source, &[("plan", 45.0)])), ["$540"]);
    assert_eq!(values(&moved(source, &[("plan", 30.0)])), ["$240"]);
    let InputKind::Choice(options) = &page(source, true).inputs[0].kind else {
        panic!("choice")
    };
    let read: Vec<_> = options.iter().map(|o| (o.label.as_str(), o.value)).collect();
    assert_eq!(read, [("Basic", 10.0), ("Pro", 20.0), ("Team", 45.0)]);
}

#[test]
fn leaves_braces_alone_on_a_page_that_is_not_live() {
    let layout = page(
        "root = Page([f])\nf = Facts(\"Shape\", [\"Body | {id} and {years}\"])\n",
        true,
    );
    assert_eq!(layout.problems, NONE);
    let Body::Facts { facts, .. } = body(&layout.parts[0]) else {
        panic!("facts")
    };
    assert_eq!(facts[0].value, "{id} and {years}");
    assert!(layout.inputs.is_empty());
}

#[test]
fn names_what_it_could_not_work_out_once_finished() {
    let source = "root = Page([c, s])\nn = Slider(\"Items\", 4, 1, 10)\nbad = Calc(\"n * missing\")\nc = Controls([n])\ns = Stats([Stat(\"Total\", \"{bad}\"), Stat(\"Other\", \"{n * 2}\")])\n";
    let done = page(source, true);
    assert_eq!(values(&done), ["?", "8"]);
    assert_eq!(
        done.problems,
        [
            "bad — nothing in this box is called \"missing\"",
            "{bad} — nothing in this box is called \"bad\"",
        ]
    );
    let streaming = page(source, false);
    assert_eq!(values(&streaming), ["…", "8"]);
    assert_eq!(streaming.problems, NONE);
}

#[test]
fn reports_an_input_nobody_can_move() {
    let unplaced = page("root = Page([s])\nn = Slider(\"Items\", 4, 1, 10)\ns = Stats([Stat(\"Total\", \"{n}\")])\n", true);
    assert_eq!(unplaced.problems, ["n — written but not placed in root"]);
    let inline = page(
        "root = Page([c])\nc = Controls([Slider(\"Items\", 4, 1, 10)])\n",
        true,
    );
    assert!(inline.parts.is_empty());
    assert!(inline.problems[0].contains("give each Slider or Choice its own line"));
}

#[test]
fn refuses_a_slider_with_no_room_to_move() {
    let layout = page(
        "root = Page([c])\nn = Slider(\"Items\", 4, 10, 10)\nc = Controls([n])\n",
        true,
    );
    assert!(layout.inputs.is_empty());
    assert_eq!(layout.problems[0], "n — a slider needs a min and a larger max");
}

#[test]
fn draws_an_input_placed_by_itself_as_a_frame_of_one() {
    let layout = page(
        "root = Page([n, s])\nn = Slider(\"Items\", 4, 1, 10)\ns = Stats([Stat(\"Total\", \"{n * 5}\")])\n",
        true,
    );
    assert_eq!(layout.problems, NONE);
    let PartKind::Controls { title, inputs, .. } = &layout.parts[0].kind else {
        panic!("controls")
    };
    assert_eq!(title, "");
    assert_eq!((inputs[0].id.as_str(), inputs[0].value), ("n", 4.0));
}

#[test]
fn splits_a_whole_into_shares() {
    let layout = page("root = Page([s])\ns = Split(\"Where it goes\", [\"Contributions | 130,000\", \"Interest | 170,851 [good]\"], \"$ 0\")\n", true);
    assert_eq!(layout.problems, NONE);
    let PartKind::Split {
        title,
        segments,
        total,
    } = &layout.parts[0].kind
    else {
        panic!("split")
    };
    assert_eq!((title.as_str(), *total), ("Where it goes", 300_851.0));
    let read: Vec<_> = segments
        .iter()
        .map(|s| (s.label.as_str(), s.value, s.shown.as_str(), s.tone))
        .collect();
    assert_eq!(
        read,
        [
            ("Contributions", 130_000.0, "$130,000", None),
            ("Interest", 170_851.0, "$170,851", Some(Tone::Good)),
        ]
    );
    for bad in [
        "root = Page([s])\ns = Split(\"One\", [\"All | 5\"])\n",
        "root = Page([s])\ns = Split(\"None\", [\"A | 0\", \"B | 0\"])\n",
    ] {
        assert!(page(bad, true).parts.is_empty());
    }
}

#[test]
fn reads_a_grid_with_marks_shades_words_and_a_legend() {
    let layout = page(
        "root = Page([g])\ng = Grid(\"Causal mask\", [\"Token | The | cat | sat\", \"The | yes | no | no | Sees only itself\", \"cat | yes | yes | no\", \"sat | 0.2 | 0.8 | n/a [muted]\"], \"Allowed | Blocked\")\n",
        true,
    );
    assert_eq!(layout.problems, NONE);
    let PartKind::Grid {
        corner,
        columns,
        rows,
        legend,
        ..
    } = &layout.parts[0].kind
    else {
        panic!("grid")
    };
    assert_eq!(corner, "Token");
    assert_eq!(columns, &["The", "cat", "sat"]);
    assert_eq!(legend, &Some(("Allowed".into(), "Blocked".into())));
    assert_eq!(rows[0].label, "The");
    assert_eq!(rows[0].caption.as_deref(), Some("Sees only itself"));
    let marks: Vec<_> = rows[0].cells.iter().map(|c| c.mark).collect();
    assert_eq!(marks, [Some(YesNo::Yes), Some(YesNo::No), Some(YesNo::No)]);
    assert_eq!(rows[1].caption, None);
    assert_eq!(
        (rows[2].cells[0].text.as_str(), rows[2].cells[0].level),
        ("0.2", Some(0.25))
    );
    assert_eq!(rows[2].cells[1].level, Some(1.0));
    assert_eq!(
        (rows[2].cells[2].text.as_str(), rows[2].cells[2].tone),
        ("n/a", Some(Tone::Muted))
    );
}

#[test]
fn names_a_grid_row_with_the_wrong_number_of_cells() {
    let layout = page("root = Page([g])\ng = Grid(\"G\", [\"x | a | b\", \"one | yes\", \"two | yes | no\"])\n", true);
    let PartKind::Grid { rows, .. } = &layout.parts[0].kind else {
        panic!("grid")
    };
    assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["two"]);
    assert!(layout.problems[0].contains("one cell for each of the 2 columns"));
}

#[test]
fn reads_chips_and_a_toned_stat() {
    let layout = page("root = Page([c, s])\nc = Chips(\"Input\", [\"The | Token 1\", \"cat | Token 2\", \"sat\"])\ns = Stats([Stat(\"Failed\", 3, \"of 40\", \"bad\")])\n", true);
    assert_eq!(layout.problems, NONE);
    let PartKind::Chips { title, chips } = &layout.parts[0].kind else {
        panic!("chips")
    };
    assert_eq!(title, "Input");
    let read: Vec<_> = chips.iter().map(|c| c.item.clone()).collect();
    let item = |title: &str, caption: Option<&str>| Item {
        title: title.into(),
        caption: caption.map(Into::into),
    };
    assert_eq!(
        read,
        [
            item("The", Some("Token 1")),
            item("cat", Some("Token 2")),
            item("sat", None)
        ]
    );
    let stat = &stats(&layout.parts[1])[0];
    assert_eq!(
        (stat.value.as_str(), stat.note.as_deref(), stat.tone),
        ("3", Some("of 40"), Some(Tone::Bad))
    );
}

#[test]
fn plots_a_curve_with_no_inputs_and_drops_a_mark_with_no_value() {
    let layout = page(
        "root = Page([p])\np = Plot(\"Parabola\", [\"y | x ^ 2 - 4\"], \"x | -6 | 6\", [\"Root | 2\", \"Root | -2\", \"Nowhere | sqrt(0 - 1)\", \"Outside | 40\"])\n",
        true,
    );
    assert_eq!(layout.problems, NONE);
    let plot = plot(&layout.parts[0]);
    assert!(plot.whole);
    assert_eq!(plot.unit, None);
    assert_eq!(plot.stride, 10);
    assert_eq!(plot.series[0].points.len(), 121);
    let marks: Vec<_> = plot.marks.iter().map(|m| (m.x, m.y)).collect();
    assert_eq!(marks, [(2.0, 0.0), (-2.0, 0.0)]);
}

#[test]
fn names_a_curve_that_cannot_be_drawn_and_a_backwards_axis() {
    let curve = page("root = Page([p])\np = Plot(\"Bad\", [\"y | x * nothing\"], \"x | 0 | 10\")\n", true);
    assert!(curve.parts.is_empty());
    assert!(curve.problems[0].contains("nothing in this box is called \"nothing\""));
    let axis = page("root = Page([p])\np = Plot(\"Bad\", [\"y | x\"], \"x | 10 | 0\")\n", true);
    assert!(axis.parts.is_empty());
    assert!(axis.problems[0].contains("with to larger than from"));
}

#[test]
fn parses_row_tabs_section_callout_and_divider() {
    let source = [
        "root = Page(\"Overview\", [banner, splitRow, views, deep, sep])",
        "banner = Callout(\"Key finding\", \"Latency dropped by 42%\", tone: \"good\", badge: \"Verified\")",
        "splitRow = Row([left, right], ratios: \"1:2\")",
        "left = Facts(\"Meta\", [\"Env | Prod\"])",
        "right = Stats([Stat(\"p95\", \"42 ms\", \"Target < 100 ms\", \"good\", delta: \"-42%\", badge: \"Live\")], cols: 2)",
        "views = Tabs(\"Breakdowns\", [Tab(\"Summary\", [Text(\"Fast path\")], badge: \"1\"), Tab(\"Risks\", [Note(\"Watch\", [\"Queue | Full\"])], tone: \"warn\")])",
        "deep = Section(\"Raw details\", [Text(\"Hidden until opened\")], open: false, subtitle: \"Click to expand\", badge: \"1 item\")",
        "sep = Divider(\"Next steps\")",
    ]
    .join("\n")
        + "\n";
    let layout = page(&source, true);
    assert_eq!(layout.problems, NONE);
    assert_eq!(
        kinds(&layout),
        ["title", "callout", "row", "tabs", "section", "divider"]
    );
    let PartKind::Callout {
        title,
        body,
        tone,
        badge,
    } = &layout.parts[1].kind
    else {
        panic!("callout")
    };
    assert_eq!(
        (title.as_str(), body.as_str(), *tone, badge.as_deref()),
        ("Key finding", "Latency dropped by 42%", Tone::Good, Some("Verified"))
    );
    let PartKind::Row { parts, ratios } = &layout.parts[2].kind else {
        panic!("row")
    };
    assert_eq!(ratios, &Some(vec![1.0, 2.0]));
    assert_eq!(parts.iter().map(kind_name).collect::<Vec<_>>(), ["facts", "stats"]);
    let stat = &stats(&parts[1])[0];
    assert_eq!(
        (stat.delta.as_deref(), stat.badge.as_deref(), stat.tone),
        (Some("-42%"), Some("Live"), Some(Tone::Good))
    );
    let PartKind::Tabs { tabs, .. } = &layout.parts[3].kind else {
        panic!("tabs")
    };
    let read: Vec<_> = tabs
        .iter()
        .map(|t| (t.label.as_str(), t.badge.as_deref(), t.tone))
        .collect();
    assert_eq!(
        read,
        [("Summary", Some("1"), None), ("Risks", None, Some(Tone::Warn))]
    );
    let PartKind::Section {
        title,
        open,
        collapsible,
        subtitle,
        badge,
        ..
    } = &layout.parts[4].kind
    else {
        panic!("section")
    };
    assert_eq!(
        (title.as_str(), *open, *collapsible),
        ("Raw details", false, true)
    );
    assert_eq!(subtitle.as_deref(), Some("Click to expand"));
    assert_eq!(badge.as_deref(), Some("1 item"));
}

#[test]
fn supports_toggle_number_and_presets() {
    let source = [
        "root = Page([ctrl, out])",
        "base = Number(\"Base price\", 100, min: 10, max: 1000, step: 10, unit: \"$\")",
        "tax = Toggle(\"Include tax\", true, on: \"Yes\", off: \"No\")",
        "total = Calc(\"if(tax, base * 1.1, base)\")",
        "ctrl = Controls(\"Pricing\", [base, tax], cols: 2, presets: [Preset(\"No tax\", { base: 200, tax: 0 }), Preset(\"Premium\", { base: 500, tax: 1 })])",
        "out = Stats([Stat(\"Total\", \"{total : $ 0}\")])",
    ]
    .join("\n")
        + "\n";
    let initial = page(&source, true);
    assert_eq!(initial.problems, NONE);
    let [base, tax] = &initial.inputs[..] else {
        panic!("two inputs")
    };
    assert_eq!((base.id.as_str(), &base.kind, base.value), ("base", &InputKind::Number, 100.0));
    assert!(matches!(tax.kind, InputKind::Toggle { .. }));
    assert_eq!((tax.id.as_str(), tax.value), ("tax", 1.0));
    let PartKind::Controls { presets, .. } = &initial.parts[0].kind else {
        panic!("controls")
    };
    let read: Vec<_> = presets
        .iter()
        .map(|p| (p.label.as_str(), p.values.clone()))
        .collect();
    let both = |base: f64, tax: f64| vec![("base".to_string(), base), ("tax".to_string(), tax)];
    assert_eq!(read, [("No tax", both(200.0, 0.0)), ("Premium", both(500.0, 1.0))]);
    assert_eq!(values(&initial), ["$110"]);
    assert_eq!(values(&moved(&source, &[("base", 200.0), ("tax", 0.0)])), ["$200"]);
}

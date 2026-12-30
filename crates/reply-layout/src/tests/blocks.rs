//! `parse.test.ts`, `structures.test.ts` and `tone.test.ts`.

use crate::fence::*;
use crate::parse_fence;
use crate::text::*;

fn read(language: &str, source: &str) -> Block {
    parse_fence(language, source, true).expect("a layout language")
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn item(title: &str, caption: Option<&str>) -> Item {
    Item {
        title: title.into(),
        caption: caption.map(Into::into),
    }
}

fn run(code: bool, text: &str, tone: Option<Tone>) -> Run {
    Run {
        code,
        text: text.into(),
        tone,
    }
}

#[test]
fn splits_on_pipes_and_keeps_escaped_ones() {
    assert_eq!(
        split_fields("Framework | Next.js 16.2.3 | App Router"),
        strings(&["Framework", "Next.js 16.2.3", "App Router"])
    );
    assert_eq!(split_fields("a \\| b | c"), strings(&["a | b", "c"]));
    assert_eq!(
        split_fields("Answers | Am I near a limit? | What do I get? |"),
        strings(&["Answers", "Am I near a limit?", "What do I get?"])
    );
    assert_eq!(split_fields("a | | c"), strings(&["a", "", "c"]));
    assert_eq!(split_fields("a \\|"), strings(&["a |"]));
    assert_eq!(
        split_items("Storefront / || Admin /admin || Auth | sign-in"),
        strings(&["Storefront /", "Admin /admin", "Auth | sign-in"])
    );
}

#[test]
fn picks_code_spans_out_of_a_field() {
    assert_eq!(
        inline_runs("Gate is `proxy.ts`, not middleware"),
        [
            run(false, "Gate is ", None),
            run(true, "proxy.ts", None),
            run(false, ", not middleware", None)
        ]
    );
    assert_eq!(
        inline_runs("an unclosed ` tick"),
        [run(false, "an unclosed ` tick", None)]
    );
}

#[test]
fn reads_a_compare_whose_rows_end_in_a_pipe() {
    let block = read("aurora-compare", "Where it lives\nAspect | Card | Page |\nAnswers | Am I near a limit? | What do I get, and how does it work? |");
    assert!(block.problems.is_empty());
    let Body::Compare { rows, .. } = block.body else {
        panic!("compare")
    };
    assert_eq!(
        rows[0].values,
        strings(&["Am I near a limit?", "What do I get, and how does it work?"])
    );
}

#[test]
fn reads_facts_with_a_title_and_captions() {
    let block = read(
        "aurora-facts",
        "Framework | Next.js 16.2.3 | App Router · React 19\nDatabase | PostgreSQL\n",
    );
    assert!(block.problems.is_empty());
    let Body::Facts { title, facts } = block.body else {
        panic!("facts")
    };
    assert_eq!(title, "");
    assert_eq!(facts[0].caption.as_deref(), Some("App Router · React 19"));
    assert_eq!((facts[1].label.as_str(), &facts[1].caption), ("Database", &None));

    let titled = read("aurora-facts", "Stack\nFramework | Next.js 16 | App Router\n");
    assert!(matches!(&titled.body, Body::Facts { title, facts } if title == "Stack" && facts.len() == 1));
    let skipped = read("aurora-facts", "A | B\nJust a label\n");
    assert!(skipped.problems[0].contains("Just a label"));
}

#[test]
fn leaves_a_half_written_line_out_while_streaming() {
    let labels = |closed| {
        let block = parse_fence("aurora-facts", "A | 1\nB | 2", closed).unwrap();
        let Body::Facts { facts, .. } = block.body else {
            panic!("facts")
        };
        facts.into_iter().map(|f| f.label).collect::<Vec<_>>()
    };
    assert_eq!(labels(false), ["A"]);
    assert_eq!(labels(true), ["A", "B"]);
}

#[test]
fn reads_flow_steps_and_side_by_side_items() {
    let block = read("aurora-flow", "Incoming request\nproxy.ts | Single gate\nStorefront / || Admin /admin || API /api\nPostgreSQL | One database");
    let Body::Flow { steps } = block.body else {
        panic!("flow")
    };
    assert_eq!(steps.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 3, 1]);
    assert_eq!(steps[1][0], item("proxy.ts", Some("Single gate")));
    assert_eq!(steps[2][1], item("Admin /admin", None));

    let dropped = read("aurora-flow", "A || \n|\n");
    assert!(matches!(&dropped.body, Body::Flow { steps } if steps.len() == 1));
    assert_eq!(dropped.problems.len(), 1);

    let escaped = read("aurora-flow", "`a \\| b` | Filter || Other | Fallback");
    let Body::Flow { steps } = escaped.body else {
        panic!("flow")
    };
    assert_eq!(
        steps[0],
        [item("`a | b`", Some("Filter")), item("Other", Some("Fallback"))]
    );
}

#[test]
fn reads_bars_as_count_of_max_percent_or_number() {
    let block = read("aurora-bars", "Client component distribution\napp/*.tsx | 31 / 97\ncomponents/ | 155 of 193 | islands\nCache hit | 64%\nHandlers | 95");
    assert!(block.problems.is_empty());
    let Body::Bars { title, bars } = block.body else {
        panic!("bars")
    };
    assert_eq!(title, "Client component distribution");
    let read_back: Vec<_> = bars
        .iter()
        .map(|b| (b.value, b.max, b.shown.as_str(), b.caption.as_deref()))
        .collect();
    assert_eq!(
        read_back,
        [
            (31.0, 97.0, "31 / 97", None),
            (155.0, 193.0, "155 of 193", Some("islands")),
            (64.0, 100.0, "64%", None),
            (95.0, 95.0, "95", None),
        ]
    );
    let third = read("aurora-bars", "Client | 31 | 97 | of the app\nNo number here\n");
    let Body::Bars { bars, .. } = &third.body else {
        panic!("bars")
    };
    assert_eq!(
        (bars[0].max, bars[0].shown.as_str(), bars[0].caption.as_deref()),
        (97.0, "31 / 97", Some("of the app"))
    );
    assert!(third.problems[0].contains("No number here"));
}

#[test]
fn reads_pairs_and_notes() {
    let block = read(
        "aurora-pairs",
        "Route structure\n`app/(client)/` | Storefront\n`proxy.ts` | 4 access gates\n",
    );
    let Body::Pairs { title, pairs } = block.body else {
        panic!("pairs")
    };
    assert_eq!((title.as_str(), pairs.len()), ("Route structure", 2));
    assert!(matches!(read("aurora-pairs", "A | 1\nB | 2\n").body, Body::Pairs { title, pairs } if title.is_empty() && pairs.len() == 2));

    let note = read("aurora-note", "The route-group trap\nFile location | app/(client)/test-assets/page.tsx\nActual public URL | /test-assets\nThe folder is under the group.");
    let pair = |label: &str, value: &str| NoteLine::Pair {
        label: label.into(),
        value: value.into(),
    };
    assert_eq!(
        note.body,
        Body::Note {
            title: "The route-group trap".into(),
            lines: vec![
                pair("File location", "app/(client)/test-assets/page.tsx"),
                pair("Actual public URL", "/test-assets"),
                NoteLine::Text("The folder is under the group.".into()),
            ],
        }
    );
    assert!(matches!(read("aurora-note", "A | B\nMore.\n").body, Body::Note { title, lines } if title.is_empty() && lines.len() == 2));
}

#[test]
fn knows_when_there_is_nothing_to_draw() {
    assert!(read("aurora-note", "").is_empty());
    assert!(read("aurora-facts", "x\n").is_empty());
    assert!(!read("aurora-flow", "A\n").is_empty());
    assert!(read("aurora-bars", "Only a title\n").is_empty());
    assert!(!read("aurora-pairs", "A | 1\n").is_empty());
}

#[test]
fn keeps_compare_options_and_rejects_bad_headers_and_rows() {
    let block = read("aurora-compare", "Choices\nAspect | A | B\nCommand | `a \\| b` | `c`\nStorage | Local | Remote");
    assert!(block.problems.is_empty());
    let Body::Compare {
        title,
        heading,
        options,
        rows,
    } = block.body
    else {
        panic!("compare")
    };
    assert_eq!((title.as_str(), heading.as_str()), ("Choices", "Aspect"));
    assert_eq!(options, strings(&["A", "B"]));
    assert_eq!(rows[0].values, strings(&["`a | b`", "`c`"]));
    for header in ["Aspect | A", "Aspect | A | ", "Aspect | A | B | C | D | E"] {
        let block = read("aurora-compare", &format!("{header}\nRow | 1 | 2"));
        assert!(block.is_empty(), "{header}");
        assert_eq!(block.problems.len(), 1, "{header}");
    }
    let block = read("aurora-compare", "Aspect | A | B\nMissing | One\nEmpty | | Two\nExtra | One | Two | Three\nValid | One | Two");
    assert!(matches!(&block.body, Body::Compare { rows, .. } if rows.len() == 1 && rows[0].label == "Valid"));
    assert_eq!(block.problems.len(), 3);
}

#[test]
fn reads_checklist_states_and_reports_the_rest() {
    let block = read("aurora-checklist", "Readiness\ndone | Build | Bundle saved\ndoing | Tests\nblocked | Sign | Missing certificate\ntodo | Publish");
    assert!(block.problems.is_empty());
    let Body::Checklist { items, .. } = block.body else {
        panic!("checklist")
    };
    assert_eq!(
        items.iter().map(|i| i.status).collect::<Vec<_>>(),
        [Check::Done, Check::Doing, Check::Blocked, Check::Todo]
    );
    let bad = read("aurora-checklist", "complete | Build\ntodo |\ndone | Build | detail | hidden\nconstructor | unsafe\ntodo | Publish");
    assert!(matches!(&bad.body, Body::Checklist { items, .. } if items.len() == 1));
    assert_eq!(
        bad.problems,
        strings(&[
            "complete | Build — \"complete\" is not a status; use todo, doing, done or blocked",
            "todo | — name the item after its status",
            "done | Build | detail | hidden — this row has 4 fields; use \"Status | Item | Optional detail\", and write a pipe inside text as \\|",
            "constructor | unsafe — \"constructor\" is not a status; use todo, doing, done or blocked",
        ])
    );
    let split = read("aurora-checklist", "todo | Trailing pipe row | ends in `|`");
    assert!(split.problems[0].contains("this row has 4 fields"));
}

#[test]
fn keeps_timeline_order_and_reports_bad_rows() {
    let block = read("aurora-timeline", "Rollout\nWeek 2 | Deploy | Staging first\nWeek 1 | Prepare\nUnknown | Review");
    let Body::Timeline { items, .. } = &block.body else {
        panic!("timeline")
    };
    assert_eq!(
        items.iter().map(|i| i.when.as_str()).collect::<Vec<_>>(),
        ["Week 2", "Week 1", "Unknown"]
    );
    let bad = read("aurora-timeline", "09:10 |\n| Restart\n09:20 | Restored | Detail | Lost\n09:30 | Verified");
    assert!(matches!(&bad.body, Body::Timeline { items, .. } if items.len() == 1));
    assert_eq!(bad.problems.len(), 3);
    assert_eq!(bad.problems[2], "09:20 | Restored | Detail | Lost — this row has 4 fields; use \"Date or period | Event | Optional detail\", and write a pipe inside text as \\|");
}

fn titles(nodes: &[Node]) -> Vec<&str> {
    nodes.iter().map(|n| n.title.as_str()).collect()
}

#[test]
fn builds_trees_and_rejects_orphans() {
    let block = read("aurora-tree", "Ownership\n0 | App\n1 | Components | Views\n2 | Reply layout\n1 | Services\n0 | Kernel");
    assert!(block.problems.is_empty());
    let Body::Tree { nodes, .. } = block.body else {
        panic!("tree")
    };
    assert_eq!(titles(&nodes), ["App", "Kernel"]);
    assert_eq!(titles(&nodes[0].children), ["Components", "Services"]);
    assert_eq!(nodes[0].children[0].caption.as_deref(), Some("Views"));
    assert_eq!(titles(&nodes[0].children[0].children), ["Reply layout"]);

    let bad = read("aurora-tree", "1 | Orphan\n0 | Root\n2 | Skipped\n-1 | Negative\n1.0 | Decimal\n5 | Deep\n0 | Recovered\n1 | Valid\n2 | Child");
    assert_eq!(bad.problems.len(), 5);
    let Body::Tree { nodes, .. } = &bad.body else {
        panic!("tree")
    };
    assert_eq!(titles(&nodes[1].children), ["Valid"]);
    assert_eq!(titles(&nodes[1].children[0].children), ["Child"]);

    let rejected = read("aurora-tree", "0 | Root\n1 | Earlier sibling\n1 | | Missing parent\n2 | Orphan\n1 | Valid sibling");
    assert_eq!(rejected.problems.len(), 2);
    let Body::Tree { nodes, .. } = &rejected.body else {
        panic!("tree")
    };
    assert_eq!(titles(&nodes[0].children), ["Earlier sibling", "Valid sibling"]);
    assert!(nodes[0].children[0].children.is_empty());
}

fn count(block: &Block) -> usize {
    match &block.body {
        Body::Compare { rows, .. } => rows.len(),
        Body::Checklist { items, .. } => items.len(),
        Body::Timeline { items, .. } => items.len(),
        Body::Tree { nodes, .. } => nodes.len(),
        _ => 0,
    }
}

#[test]
fn holds_unfinished_rows_and_reports_overflow() {
    for (language, source) in [
        ("aurora-compare", "Aspect | A | B\nStorage | Local | Remote"),
        ("aurora-checklist", "Release\ndone | Build"),
        ("aurora-timeline", "History\n09:10 | Restored"),
        ("aurora-tree", "Ownership\n0 | Root"),
    ] {
        let streaming = |text: &str| parse_fence(language, text, false).unwrap();
        for (length, _) in source.char_indices() {
            assert_eq!(count(&streaming(&source[..length])), 0, "{language} {length}");
        }
        assert_eq!(count(&streaming(source)), 0);
        assert_eq!(count(&streaming(&format!("{source}\n"))), 1);
        assert_eq!(count(&read(language, source)), 1);

        let limit = if language == "aurora-tree" {
            MAX_TREE_ITEMS
        } else {
            MAX_ITEMS
        };
        let (header, row) = source.split_once('\n').unwrap();
        let long = format!("{header}{}", format!("\n{row}").repeat(limit + 2));
        let block = read(language, &long);
        assert_eq!(count(&block), limit, "{language}");
        assert_eq!(block.problems.len(), 2, "{language}");
    }
}

#[test]
fn reads_tone_words_as_the_tone_they_mean() {
    for (word, tone) in [
        ("bad", Tone::Bad),
        ("Red", Tone::Bad),
        ("critical", Tone::Bad),
        ("HIGH", Tone::Bad),
        ("medium", Tone::Warn),
        ("amber", Tone::Warn),
        ("green", Tone::Good),
        ("blue", Tone::Info),
        ("low", Tone::Muted),
    ] {
        assert_eq!(read_tone(word), Some(tone), "{word}");
    }
    assert_eq!(read_tone("optional"), None);
    assert_eq!(read_tone("0"), None);
}

#[test]
fn takes_a_tag_off_the_end_and_tones_part_of_a_field() {
    assert_eq!(split_tone("Critical [bad]"), ("Critical", Some(Tone::Bad)));
    assert_eq!(split_tone("3 / 20 [warn] "), ("3 / 20", Some(Tone::Warn)));
    for text in ["items[0]", "see [optional]", "[bad] first"] {
        assert_eq!(split_tone(text), (text, None));
    }
    let part = |text: &str, tone| (text.to_string(), tone);
    assert_eq!(
        tone_runs("Found [bad: 3 critical] and [warn: 2 high] issues"),
        [
            part("Found ", None),
            part("3 critical", Some(Tone::Bad)),
            part(" and ", None),
            part("2 high", Some(Tone::Warn)),
            part(" issues", None),
        ]
    );
    assert_eq!(
        tone_runs("a map[key: value] stays"),
        [part("a map[key: value] stays", None)]
    );
}

#[test]
fn draws_a_whole_field_tone_and_never_searches_code() {
    assert_eq!(
        inline_runs("Severity `P0` [bad]"),
        [
            run(false, "Severity ", Some(Tone::Bad)),
            run(true, "P0", Some(Tone::Bad))
        ]
    );
    assert_eq!(
        inline_runs("`arr[bad: x]` is code"),
        [run(true, "arr[bad: x]", None), run(false, " is code", None)]
    );
    let bars = read("aurora-bars", "Open issues\nCritical | 3 / 20 [bad]\nLow | 9 / 20\n");
    assert!(bars.problems.is_empty());
    let Body::Bars { bars, .. } = bars.body else {
        panic!("bars")
    };
    assert_eq!(
        (bars[0].shown.as_str(), bars[0].max, bars[0].tone),
        ("3 / 20", 20.0, Some(Tone::Bad))
    );
    assert_eq!(bars[1].tone, None);
}

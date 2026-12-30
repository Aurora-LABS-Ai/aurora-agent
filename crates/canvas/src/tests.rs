//! The reading rules, and the views in a windowless test window on a made-up
//! engine.

use std::sync::{Arc, Mutex};

use aurora_host::{FakeHost, Host};
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
// By name, not `gpui_kit::*`: the glob brings a `test` macro that recurses.
use gpui_kit::{px, size, AppContext as _, Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

use crate::model::{Kind, Record, Version};
use crate::{report, Canvas, Document, OpenDocument};

fn made(id: &str, title: &str, kind: &str, versions: &[&str]) -> Value {
    let versions: Vec<Value> = versions
        .iter()
        .enumerate()
        .map(|(at, content)| json!({ "tag": format!("v{}", at + 1), "content": content, "createdAt": "" }))
        .collect();
    json!({ "id": id, "title": title, "kind": kind, "versions": versions })
}

fn engine() -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    host.answer_with("thread_artifact_list", |args| {
        let artifacts = match args["threadId"].as_str() {
            Some("chat-1") => vec![
                made("plan", "Release plan", "markdown", &["# One", "# Two\n\nShip on Friday."]),
                made("page", "Landing page", "html", &["<h1>Hello</h1>"]),
            ],
            _ => vec![],
        };
        Ok(json!({ "threadId": args["threadId"], "artifacts": artifacts }))
    });
    host
}

fn start(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx, &theme::Settings::default());
    });
}

fn canvas<'a>(
    cx: &'a mut TestAppContext,
    host: Arc<dyn Host>,
) -> (Entity<Canvas>, &'a mut VisualTestContext) {
    start(cx);
    cx.update(|cx| crate::set_chat(Some("chat-1".into()), cx));
    let slot = Arc::new(Mutex::new(None));
    let kept = slot.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Canvas::new(host, window, cx));
        *kept.lock().unwrap() = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(520.), px(800.)));
    cx.run_until_parked();
    let view = slot.lock().unwrap().take().unwrap();
    (view, cx)
}

#[test]
fn a_reports_footnotes_become_numbered_sources() {
    let report = report::parse(
        "# Title\n\nSeen[^b] and again[^a].\n\n## First\n\ntext\n\n```\n## not a heading[^a]\n```\n\n### Deeper\n\n[^a]: Notes — https://example.test/a.\n[^b]: [The book](https://example.test/b)\n[^c]: no address",
    );
    assert_eq!(report.headings.len(), 2);
    assert_eq!((report.headings[0].part, report.headings[1].level), (1, 3));
    assert_eq!(report.parts.len(), 3);
    assert!(report.parts[0].contains("Seen[\\[1\\]](https://example.test/b)"));
    assert!(report.parts[1].contains("## not a heading[^a]"), "code is left alone");
    let sources: Vec<(usize, &str, Option<&str>)> = report
        .sources
        .iter()
        .map(|s| (s.n, s.label.as_str(), s.href.as_deref()))
        .collect();
    assert_eq!(
        sources,
        [
            (1, "The book", Some("https://example.test/b")),
            (2, "Notes", Some("https://example.test/a")),
            (3, "no address", None),
        ]
    );
}

#[test]
fn search_reads_titles_and_the_newest_text_and_names_are_safe_files() {
    let record = Record {
        id: "r".into(),
        title: "Plan: a/b?".into(),
        kind: Kind::Markdown,
        versions: vec![
            Version { tag: "v1".into(), content: "old words".into(), ..Default::default() },
            Version { tag: "v2".into(), content: "intro\nShip on Friday".into(), ..Default::default() },
        ],
    };
    assert_eq!(record.matches("plan"), Some(String::new()));
    assert_eq!(record.matches("friday"), Some("Ship on Friday".into()));
    assert_eq!(record.matches("old words"), None);
    assert_eq!(record.file_name("md"), "Plan- a-b-.md");
    assert_eq!(record.facts(), "Document · v2 · 2 versions");
    let unknown: Kind = serde_json::from_value(json!("spreadsheet")).unwrap();
    assert_eq!(unknown, Kind::Text);
}

#[gpui_kit::test]
fn the_list_shows_the_chats_documents_and_opens_one_in_the_windows_tab(cx: &mut TestAppContext) {
    let opened = Arc::new(Mutex::new(Vec::<OpenDocument>::new()));
    let seen = opened.clone();
    let (view, cx) = canvas(cx, engine());
    cx.update(|_, cx| {
        crate::on_open(move |asked, _, _| seen.lock().unwrap().push(asked), cx);
    });
    cx.update(|window, cx| {
        assert_eq!(view.read(cx).shown(cx).len(), 2);
        view.update(cx, |view, cx| view.open("plan", window, cx));
    });
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        [OpenDocument {
            chat: "chat-1".into(),
            artifact: "plan".into(),
            title: "Release plan".into()
        }]
    );
}

fn planned() -> Arc<FakeHost> {
    let host = engine();
    host.answer(
        "plan_get_active",
        json!({
            "id": "p1", "title": "Ship it", "path": "C:\\work\\.aurora\\plans\\p1.aurora.md",
            "overview": "Three steps.",
            "steps": [
                { "id": "a", "title": "Build", "status": "done" },
                { "id": "b", "title": "Test", "status": "in_progress", "runId": "chat-1" },
            ],
            "sections": [{ "stepId": "b", "content": "Run the suite." }],
        }),
    );
    host
}

/// The one table of text: a larger `Name` grows a document's title and not the
/// quiet facts under it.
#[gpui_kit::test]
fn a_larger_name_role_grows_names_and_nothing_else(cx: &mut TestAppContext) {
    let (_, cx) = canvas(cx, engine());
    let height = |cx: &mut VisualTestContext, at: &'static str| {
        cx.debug_bounds(at).expect(at).size.height
    };
    let (name, facts) = (height(cx, "document-title"), height(cx, "document-facts"));
    cx.update(|window, cx| {
        let mut spec = theme::get(cx).roles.get(theme::Role::Name).clone();
        spec.size = px(30.);
        cx.global_mut::<theme::Theme>().roles.set(theme::Role::Name, spec);
        window.refresh();
    });
    cx.run_until_parked();
    assert!(height(cx, "document-title") > name * 1.5, "a name follows its role");
    assert_eq!(height(cx, "document-facts"), facts, "a count does not");
}

#[gpui_kit::test]
fn the_plan_leads_and_a_step_left_over_reads_paused(cx: &mut TestAppContext) {
    cx.update(|cx| crate::set_project(Some("C:\\work".into()), cx));
    let host = planned();
    let (_, cx) = canvas(cx, host.clone());
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("plan").is_some());
    // No turn is running: the claimed step is paused and can be closed by hand.
    assert!(cx.update(|window, _| window.try_find("step-done-b").is_none()));
    let step = cx.debug_bounds("plan-step-1").unwrap().center();
    cx.simulate_click(step, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|window, cx| window.click("step-done-b", cx));
    cx.run_until_parked();
    let asked = host.calls().into_iter().find(|c| c.command == "plan_set_step_status");
    assert_eq!(asked.unwrap().args["request"]["status"], "done");
}

#[gpui_kit::test]
fn a_picked_version_is_saved_and_a_refusal_is_said(cx: &mut TestAppContext) {
    start(cx);
    let host = engine();
    host.fail("thread_artifact_select", "look only");
    let slot = Arc::new(Mutex::new(None));
    let kept = slot.clone();
    let asked = host.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let plan = cx.new(|cx| Document::new(host, "chat-1".into(), "plan".into(), window, cx));
        *kept.lock().unwrap() = Some(plan.clone());
        Root::new(plan, window, cx)
    });
    cx.run_until_parked();
    let view = slot.lock().unwrap().take().unwrap();
    cx.update(|_, cx| view.update(cx, |view, cx| view.choose("v1".into(), cx)));
    cx.run_until_parked();
    cx.update(|window, cx| view.update(cx, |view, cx| view.load(window, cx)));
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(view.read(cx).content(), Some("# One")));
    assert!(asked.calls().iter().any(|c| c.command == "thread_artifact_select"));
}

/// A design has the panel from edge to edge under one slim row; a kind the hook
/// does not draw keeps its card.
#[gpui_kit::test]
fn a_design_fills_the_panel_and_scrolls_inside_itself(cx: &mut TestAppContext) {
    use gpui_kit::{div, InteractiveElement as _, IntoElement as _, Styled as _};
    start(cx);
    cx.update(|cx| {
        crate::set_live_page(
            &[Kind::Html],
            |page, _, _| {
                assert_eq!(page.source, "<h1>Hello</h1>");
                Some(div().size_full().debug_selector(|| "drawn".into()).into_any_element())
            },
            cx,
        )
    });
    let host = engine();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Document::new(host, "chat-1".into(), "page".into(), window, cx));
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(500.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let drawn = cx.debug_bounds("drawn").expect("the design");
    assert_eq!((drawn.left(), drawn.right(), drawn.bottom()), (px(0.), px(500.), px(900.)));
    assert!(drawn.top() < px(60.), "the row above it is slim: {:?}", drawn.top());
    assert!(cx.debug_bounds("live-card").is_none());
}

#[gpui_kit::test]
fn a_report_inside_a_document_is_drawn_by_the_replys_reader(cx: &mut TestAppContext) {
    start(cx);
    let host = Arc::new(FakeHost::new());
    host.answer(
        "thread_artifact_list",
        json!({ "artifacts": [made("r", "Numbers", "report", &[
            "## Sales\n\n```aurora-report\n{\"title\":\"T\",\"data\":[{\"k\":\"a\",\"n\":2}],\"sections\":[{\"blocks\":[{\"type\":\"chart\",\"x\":\"k\",\"y\":[\"n\"]}]}]}\n```\n",
        ])] }),
    );
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Document::new(host, "chat-1".into(), "r".into(), window, cx));
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(700.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("report").is_some());
}

#[gpui_kit::test]
fn a_link_in_a_document_never_hands_a_file_address_to_windows(cx: &mut TestAppContext) {
    start(cx);
    let host = Arc::new(FakeHost::new());
    host.answer(
        "thread_artifact_list",
        json!({ "artifacts": [made("r", "Trap", "report", &[
            "text[^a]\n\n[^a]: run me file:///C:/Windows/System32/calc.exe",
        ])] }),
    );
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| Document::new(host, "chat-1".into(), "r".into(), window, cx));
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    // Only web addresses become sources with somewhere to go.
    let read = report::parse("x[^a]\n\n[^a]: run me file:///C:/x.bat");
    assert_eq!(read.sources[0].href, None);
    cx.update(|window, cx| {
        aurora_ui::open_link("file:///C:/Windows/System32/calc.exe", window, cx)
    });
    assert_eq!(cx.opened_url(), None);
}

#[gpui_kit::test]
fn switching_chats_lists_that_chats_documents(cx: &mut TestAppContext) {
    let (view, cx) = canvas(cx, engine());
    cx.update(|_, cx| crate::set_chat(Some("chat-2".into()), cx));
    cx.run_until_parked();
    cx.update(|_, cx| assert!(view.read(cx).shown(cx).is_empty()));
}

#[gpui_kit::test]
fn a_document_keeps_the_chosen_version_and_a_live_page_offers_its_code(cx: &mut TestAppContext) {
    start(cx);
    let host = engine();
    let slot = Arc::new(Mutex::new(None));
    let kept = slot.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let plan = cx.new(|cx| Document::new(host, "chat-1".into(), "page".into(), window, cx));
        *kept.lock().unwrap() = Some(plan.clone());
        Root::new(plan, window, cx)
    });
    cx.simulate_resize(size(px(700.), px(800.)));
    cx.run_until_parked();
    let view = slot.lock().unwrap().take().unwrap();
    cx.update(|_, cx| assert_eq!(view.read(cx).content(), Some("<h1>Hello</h1>")));
    assert!(cx.update(|window, _| window.try_find("show-code").is_some()));
    cx.update(|window, cx| window.click("show-code", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("source").is_some());
    assert!(cx.debug_bounds("live-card").is_none());
}

#[gpui_kit::test]
fn save_a_copy_writes_the_shown_version_where_asked(cx: &mut TestAppContext) {
    start(cx);
    let host = engine();
    let slot = Arc::new(Mutex::new(None));
    let kept = slot.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let plan = cx.new(|cx| Document::new(host, "chat-1".into(), "plan".into(), window, cx));
        *kept.lock().unwrap() = Some(plan.clone());
        Root::new(plan, window, cx)
    });
    cx.run_until_parked();
    let view = slot.lock().unwrap().take().unwrap();
    cx.update(|_, cx| view.update(cx, |view, cx| view.choose("v1".into(), cx)));
    let target = std::env::temp_dir().join(format!("aurora-canvas-{}.md", std::process::id()));
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_copy(window, cx)));
    let to = target.clone();
    cx.simulate_new_path_selection(move |_| Some(to));
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "# One");
    let _ = std::fs::remove_file(target);
}

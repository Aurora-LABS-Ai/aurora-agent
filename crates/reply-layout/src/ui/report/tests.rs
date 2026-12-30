//! A report drawn in a windowless test window.

use std::rc::Rc;

use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
// By name, not `gpui_kit::*`: the glob brings a `test` macro that recurses.
use gpui_kit::{
    div, px, size, AppContext as _, Context, ElementId, IntoElement, Modifiers, ParentElement as _,
    Render, SharedString, Styled as _, TestAppContext, VisualTestContext, Window,
};

use crate::{view, Inline};

const ROYALTIES: &str =
    include_str!("../../../../../engine/src/tools/canvas/report-example.json");

struct Block(String);

impl Render for Block {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inline: Inline = Rc::new(|text, _, _| text.to_string().into_any_element());
        div().w(px(900.0)).child(view(
            "block",
            "aurora-report",
            &self.0,
            false,
            px(900.0), // theme-exempt: test window
            &inline,
            window,
            cx,
        ))
    }
}

fn open<'a>(source: &str, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let source = source.to_string();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let block = cx.new(|_| Block(source));
        Root::new(block, window, cx)
    });
    cx.simulate_resize(size(px(1000.0), px(6000.0))); // theme-exempt: test window
    cx.run_until_parked();
    draw(cx);
    cx
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.render_frame(cx));
    cx.run_until_parked();
}

/// Click something that is only a plain box.
fn press(cx: &mut VisualTestContext, selector: &'static str) {
    draw(cx);
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
        .center();
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
}

fn button(cx: &mut VisualTestContext, id: &'static str) -> bool {
    let id: ElementId = SharedString::from(id).into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

#[gpui_kit::test]
fn the_royalty_report_draws_filters_from_a_mark_and_resets(cx: &mut TestAppContext) {
    let cx = open(ROYALTIES, cx);
    for part in ["report", "chart-1-0", "table-3-0"] {
        assert!(cx.debug_bounds(part).is_some(), "{part}");
    }
    assert!(!button(cx, "report-clear"));
    // The second column is Spotify.
    press(cx, "chart-1-0-mark-1");
    assert!(button(cx, "report-clear"));
    press(cx, "chart-1-0-mark-1");
    assert!(!button(cx, "report-clear"));
}

#[gpui_kit::test]
fn a_row_can_be_inspected_and_a_column_sorted(cx: &mut TestAppContext) {
    let cx = open(ROYALTIES, cx);
    press(cx, "table-3-0-sort-1");
    let inspect: ElementId = SharedString::from("table-3-0-inspect-0").into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(inspect, cx);
    });
    draw(cx);
    assert!(cx.debug_bounds("report-details").is_some());
}

/// "Inspect" has its whole room at "compact" too: the column does not shrink
/// with the spacing while the word keeps its size.
#[gpui_kit::test]
fn the_inspect_button_fits_its_column(cx: &mut TestAppContext) {
    let cx = open(ROYALTIES, cx);
    for spacing in [theme::Density::Normal, theme::Density::Compact] {
        cx.update(|_, cx| {
            let mut settings = theme::get(cx).settings.clone();
            settings.spacing = spacing;
            theme::apply(cx, &settings);
        });
        draw(cx);
        let cell = cx.debug_bounds("inspect-cell-0").expect("the column");
        let need = cx.update(|window, cx| {
            let t = theme::get(cx);
            let spec = t.roles.get(theme::Role::Strong);
            let mut face = window.text_style().font();
            face.family = spec.font.clone();
            face.weight = spec.weight;
            let word: SharedString = "Inspect".into();
            let run = gpui_kit::TextRun {
                len: word.len(),
                font: face,
                color: t.color.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(word, spec.size, &[run], None).width
                + t.control.md.pad * 2.0
        });
        assert!(cell.size.width >= need, "{spacing:?}: {:?} for {need:?}", cell.size.width);
    }
}

#[gpui_kit::test]
fn every_chart_kind_and_block_draws(cx: &mut TestAppContext) {
    let charts: Vec<String> = crate::report::ChartKind::ALL
        .iter()
        .map(|(name, _)| {
            format!(r#"{{"type":"chart","kind":"{name}","x":"k","y":["a","b"]}}"#)
        })
        .collect();
    let source = format!(
        r#"{{"title":"All","data":[{{"k":1,"a":4,"b":-3}},{{"k":2,"a":0,"b":2}},{{"k":3,"a":null,"b":1}}],
        "filters":[{{"field":"k","label":"K","kind":"select"}},{{"field":"k","label":"S","kind":"search"}},{{"field":"a","label":"R","kind":"range"}}],
        "sections":[{{"blocks":[{}]}},{{"blocks":[
        {{"type":"facts","items":[{{"label":"Owner","value":"Kernel"}}]}},
        {{"type":"tree","items":[{{"title":"Root","children":[{{"title":"Child"}}]}}]}},
        {{"type":"timeline","items":[{{"title":"Launch","when":"October","status":"done"}}]}},
        {{"type":"note","text":"One exception","tone":"warn"}},
        {{"type":"mystery","says":"still here"}}]}}]}}"#,
        charts.join(",")
    );
    let cx = open(&source, cx);
    assert!(cx.debug_bounds("report-words").is_some());
    assert!(cx.debug_bounds("chart-0-9").is_some());
}

#[gpui_kit::test]
fn a_report_that_is_not_json_keeps_its_text(cx: &mut TestAppContext) {
    let cx = open("{ \"title\": \"Cut off\", ", cx);
    assert!(cx.debug_bounds("report-source").is_some());
}

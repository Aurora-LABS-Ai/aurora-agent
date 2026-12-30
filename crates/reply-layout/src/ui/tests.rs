//! The drawn block in a windowless test window.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
// By name, not `gpui_kit::*`: the glob brings a `test` macro that recurses.
use gpui_kit::{
    div, px, size, App, AppContext as _, Context, ElementId, Entity, FontWeight, Hsla, IntoElement,
    ParentElement as _, Pixels, Render, RenderOnce, SharedString, Styled as _, TestAppContext,
    VisualTestContext, Window,
};

use super::{view, Inline};

struct Block {
    language: &'static str,
    source: String,
    streaming: bool,
    /// Scrolled out of view: not drawn at all.
    hidden: bool,
}

impl Render for Block {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.hidden {
            return div();
        }
        let inline: Inline = Rc::new(|text, _, _| text.to_string().into_any_element());
        div().w(px(900.0)).child(view(
            "block",
            self.language,
            &self.source,
            self.streaming,
            px(900.0), // theme-exempt: test window
            &inline,
            window,
            cx,
        ))
    }
}

fn open<'a>(
    language: &'static str,
    source: &str,
    streaming: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<Block>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let source = source.to_string();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let block = cx.new(|_| Block {
            language,
            source,
            streaming,
            hidden: false,
        });
        made = Some(block.clone());
        Root::new(block, window, cx)
    });
    cx.simulate_resize(size(px(1000.0), px(4000.0))); // theme-exempt: test window
    cx.run_until_parked();
    (made.unwrap(), cx)
}

fn hide(block: &Entity<Block>, hidden: bool, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        block.update(cx, |block, cx| {
            block.hidden = hidden;
            cx.notify();
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
}

fn shown(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

/// Every part at once, so each drawing path runs.
const EVERY: &str = concat!(
    "root = Page(\"All\", [st, fa, fl, nt, ba, pa, co, ch, tl, tr, ca, dv, lk, so, sp, gr, cp, dg, c, pl, rw, tb, sec])\n",
    "st = Stats([Stat(\"Failed\", 3, \"of 40\", \"bad\", delta: \"+1\", badge: \"Live\")])\n",
    "fa = Facts(\"F\", [\"a | b [good] | c\"])\n",
    "fl = Flow(\"Order\", [\"One\", \"Two || Three\"])\n",
    "nt = Note(\"N\", [\"a | b\", \"words [bad: here] and [warn: there]\"])\n",
    "ba = Bars(\"B\", [\"x | 3 / 9 [warn]\"])\n",
    "pa = Pairs([\"a | b\"])\n",
    "co = Compare(\"C\", [\"A | x | y\", \"r | 1 | 2\"])\n",
    "ch = Checklist([\"done | a\", \"doing | b\", \"blocked | c\", \"todo | d\"])\n",
    "tl = Timeline([\"Mon | a\"])\n",
    "tr = Tree([\"0 | a\", \"1 | b\"])\n",
    "ca = Callout(\"T\", \"B\", badge: \"n\")\n",
    "dv = Divider(\"Next\")\n",
    "lk = Link(\"L\", \"https://example.test/a\")\n",
    "so = Sources([\"https://example.test/b\"])\n",
    "sp = Split(\"S\", [\"a | 1\", \"b | 2\"])\n",
    "gr = Grid(\"G\", [\"x | a | b\", \"r | yes | 0.5 | cap\"], \"On | Off\")\n",
    "cp = Chips([\"a | b [bad]\"])\n",
    "dg = Diagram(\"D\", [Column(\"In\", [Node(\"a\", [\"b -> go\"])]), Column(\"Out\", [Node(\"b\"), Node(\"z\", [\"a\", \"b\"])])])\n",
    "v = Slider(\"V\", 5, 0, 10)\n",
    "c = Controls(\"Live\", [v], presets: [Preset(\"Nine\", { v: 9 })])\n",
    "pl = Plot(\"P\", [\"y | x * v\", \"z | x\"], \"x | 0 | 10\", [\"m | 2\"])\n",
    "rw = Row([Text(\"l\"), Text(\"r\")], ratios: \"1:2\")\n",
    "tb = Tabs([Tab(\"First\", [Text(\"one\")]), Tab(\"Second\", [Text(\"two\")])])\n",
    "sec = Section(\"More\", [Text(\"hidden\")], open: false)\n",
);

#[gpui_kit::test]
fn every_part_draws_and_answers_the_reader(cx: &mut TestAppContext) {
    let problems = crate::parse_ui(EVERY, true, &Default::default()).problems;
    assert_eq!(problems, Vec::<String>::new());
    let (block, cx) = open("aurora-ui", EVERY, false, cx);
    cx.update(|window, cx| window.render_frame(cx));
    // Tabs switch, a section opens, a preset applies and Reset appears.
    assert!(shown(cx, ("tab", 1usize)));
    click(cx, ("tab", 1usize));
    click(cx, "section-head");
    assert!(!shown(cx, "reset"));
    click(cx, ("preset", 0usize));
    assert!(shown(cx, "reset"));
    // Out of sight and back: what was set is still set.
    hide(&block, true, cx);
    assert!(!shown(cx, "reset"));
    hide(&block, false, cx);
    assert!(shown(cx, "reset"));
    click(cx, "reset");
    assert!(!shown(cx, "reset"));
    // A diagram node lights its path until it is cleared.
    click(cx, SharedString::from("node-0-0"));
    assert!(shown(cx, "clear-node"));
    click(cx, "clear-node");
    assert!(!shown(cx, "clear-node"));
}

#[gpui_kit::test]
fn a_half_written_block_and_an_old_fence_draw(cx: &mut TestAppContext) {
    let (_, cx) = open("aurora-facts", "Stack\nRuntime | Rust\nDatab", true, cx);
    cx.update(|window, cx| window.render_frame(cx));
}

/// The colour, weight and size each run of words was drawn in.
type Seen = Rc<RefCell<HashMap<String, (Hsla, FontWeight, Pixels)>>>;

/// Words that note the style around them where they are laid out, as the
/// transcript's inline Markdown takes it.
#[derive(IntoElement)]
struct Noted(String, Seen);

impl RenderOnce for Noted {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        self.1
            .borrow_mut()
            .insert(self.0.clone(), (style.color, style.font_weight, size));
        self.0
    }
}

struct Rows(&'static str, &'static str, Seen);

impl Render for Rows {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let seen = self.2.clone();
        let inline: Inline = Rc::new(move |text, _, _| {
            Noted(text.to_string(), seen.clone()).into_any_element()
        });
        div().w(px(900.0)).child(view(
            "rows",
            self.0,
            self.1,
            false,
            px(900.0), // theme-exempt: test window
            &inline,
            window,
            cx,
        ))
    }
}

#[gpui_kit::test]
fn the_second_line_of_an_old_fence_row_stays_behind_the_first(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let cases = [
        ("aurora-checklist", "done | first | second", "first", "second"),
        ("aurora-timeline", "Mon | first | second", "first", "second"),
        ("aurora-timeline", "Mon | first", "first", "Mon"),
        ("aurora-pairs", "first | second", "first", "second"),
        ("aurora-facts", "second | first", "first", "second"),
    ];
    for appearance in [theme::Appearance::Dark, theme::Appearance::Light] {
        cx.update(|cx| theme::init(cx, appearance));
        for (language, source, first, second) in cases {
            let seen = Seen::default();
            let drawn = seen.clone();
            let (_, cx) = cx.add_window_view(|window, cx| {
                let rows = cx.new(|_| Rows(language, source, drawn));
                Root::new(rows, window, cx)
            });
            cx.run_until_parked();
            let (text, muted) = cx.update(|window, cx| {
                window.render_frame(cx);
                let color = theme::get(cx).color;
                (color.text, color.text_muted)
            });
            let seen = seen.borrow();
            let (top, under) = (seen[first], seen[second]);
            assert_eq!((top.0, under.0), (text, muted), "{language} {appearance:?}");
            // As today: a date and a fact's name are medium too; their colour
            // and size set them apart.
            let weighted = match language {
                "aurora-facts" => top.1 == under.1,
                "aurora-timeline" => top.1 .0 >= under.1 .0,
                _ => top.1 .0 > under.1 .0,
            };
            assert!(weighted, "{language} {second}");
            assert!(top.2 >= under.2, "{language}");
        }
    }
}

#[gpui_kit::test]
fn a_block_that_cannot_be_read_still_draws_words(cx: &mut TestAppContext) {
    let (_, cx) = open("aurora-ui", "nonsense ((\n", false, cx);
    cx.update(|window, cx| window.render_frame(cx));
}

/// A reply of 2026-12-28: four layers of three and four cards, and six steps.
/// It was drawn as thirteen boxes one under another, with backticks in them.
const ARCHITECTURE: &str = include_str!("../../examples/architecture.txt");

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> gpui_kit::Bounds<Pixels> {
    cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on screen"))
}

#[gpui_kit::test]
fn a_diagram_of_four_layers_is_four_rows(cx: &mut TestAppContext) {
    let (_, cx) = open("aurora-ui", ARCHITECTURE, false, cx);
    cx.update(|window, cx| window.render_frame(cx));
    let layers: [&[&'static str]; 4] = [
        &["card-0-0", "card-0-1", "card-0-2", "card-0-3"],
        &["card-1-0", "card-1-1", "card-1-2"],
        &["card-2-0", "card-2-1", "card-2-2"],
        &["card-3-0", "card-3-1", "card-3-2"],
    ];
    let mut above = None;
    for layer in layers {
        let cards: Vec<_> = layer.iter().map(|name| bounds(cx, name)).collect();
        for pair in cards.windows(2) {
            assert_eq!(pair[0].top(), pair[1].top(), "{layer:?} is one row");
            assert_eq!(pair[0].size, pair[1].size, "{layer:?}: equal cards");
            assert!(pair[0].right() < pair[1].left(), "{layer:?}: apart");
        }
        assert!(cards.last().unwrap().right() <= px(900.0), "{layer:?} stays inside"); // theme-exempt: test window
        if let Some(foot) = above {
            assert!(cards[0].top() > foot, "room for the lines over {layer:?}");
        }
        above = Some(cards[0].bottom());
    }
    let height = above.unwrap() - bounds(cx, "card-0-0").top();
    assert!(height < px(560.0), "{height:?} tall"); // theme-exempt: test window
    // Picking a card moves nothing.
    let before = bounds(cx, "card-3-2");
    click(cx, SharedString::from("node-0-3"));
    assert!(shown(cx, "clear-node"));
    assert_eq!(bounds(cx, "card-3-2"), before);
}

#[gpui_kit::test]
fn steps_stand_three_to_a_row(cx: &mut TestAppContext) {
    let (_, cx) = open("aurora-ui", ARCHITECTURE, false, cx);
    cx.update(|window, cx| window.render_frame(cx));
    let steps: Vec<_> =
        ["step-0", "step-1", "step-2", "step-3", "step-4", "step-5"].map(|name| bounds(cx, name)).into();
    let rows: std::collections::BTreeSet<i32> = steps.iter().map(|s| f32::from(s.top()) as i32).collect();
    assert_eq!(rows.len(), 2, "{steps:?}");
    assert!(steps[0].left() < steps[1].left() && steps[1].left() < steps[2].left());
    assert_eq!(steps[0].left(), steps[3].left());
}

#[test]
fn a_card_reads_code_without_its_backticks() {
    assert_eq!(super::words::bare("`turn_build` + sub-agents [warn]"), "turn_build + sub-agents");
}

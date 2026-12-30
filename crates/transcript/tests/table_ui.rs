//! Tables in a reply: no column lost, no word broken, the wide ones scroll
//! sideways and the chat keeps the wheel.

use std::time::Duration;

use aurora_chat_model::{Item, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    point, px, size, AppContext as _, Bounds, Entity, Modifiers, MouseButton, Pixels, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext,
};

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    view: Entity<TranscriptView>,
    shown: usize,
}

fn rig(cx: &mut TestAppContext) -> Rig<'_> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    Rig {
        cx,
        view: view.expect("a view"),
        shown: 0,
    }
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

impl Rig<'_> {
    fn frames(&mut self) {
        for _ in 0..6 {
            std::thread::sleep(Duration::from_millis(4)); // theme-exempt: a test frame
            self.cx.update(|window, cx| window.render_frame(cx));
            self.cx.run_until_parked();
        }
    }

    fn find(&mut self, selector: String) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(leak(selector))
    }

    /// Show one reply and give back the name of its row.
    fn show(&mut self, width: f32, markdown: String) -> String {
        self.shown += 1;
        let id = format!("r{}", self.shown);
        self.cx.simulate_resize(size(px(width), px(900.)));
        let view = self.view.clone();
        let items = vec![Item::Assistant {
            id: id.clone(),
            markdown,
        }];
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: id.clone(),
                        title: "Tables".into(),
                        items,
                    },
                    cx,
                )
            })
        });
        self.frames();
        id
    }

    fn height(&mut self, width: f32, markdown: String) -> f32 {
        let id = self.show(width, markdown);
        let reply = self.find(format!("prose-{id}")).expect("the reply");
        f32::from(reply.size.height)
    }

    fn wheel(&mut self, at: gpui_kit::Point<Pixels>, x: f32, y: f32) {
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        });
        self.frames();
    }
}

/// `columns` headed `Heading0`…, `rows` rows of one short word each.
fn table(columns: usize, rows: usize, cell: impl Fn(usize) -> String) -> String {
    let line = |parts: Vec<String>| format!("| {} |\n", parts.join(" | "));
    let mut out = line((0..columns).map(|n| format!("Heading{n}")).collect());
    out += &line((0..columns).map(|_| "---".into()).collect());
    for _ in 0..rows {
        out += &line((0..columns).map(&cell).collect());
    }
    out
}

/// Every row one line tall, however many columns there are and whatever they
/// hold: a table that is taller has broken a word.
#[gpui_kit::test]
fn no_word_is_broken_at_any_width(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let cases: [(&str, usize, fn(usize) -> String); 4] = [
        ("five columns", 5, |_| "value".into()),
        ("fourteen columns", 14, |_| "value".into()),
        ("long names", 4, |_| "`agent_runtime_conversation_compaction`".into()),
        ("one 200-letter word", 3, |n| if n == 1 { "x".repeat(200) } else { "word".into() }),
    ];
    let one_line = rig.height(1900., table(2, 4, |_| "value".into()));
    for width in [760., 1200., 1900.] {
        for (what, columns, cell) in cases {
            let height = rig.height(width, table(columns, 4, cell));
            // Code is set in a face a little taller than the words.
            assert!(
                (height - one_line).abs() <= 8.0,
                "{what} at {width}: {height} tall, one line a row is {one_line}"
            );
        }
    }
}

#[gpui_kit::test]
fn a_wide_table_scrolls_sideways_and_the_chat_keeps_the_wheel(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let prose = (0..40).map(|n| format!("Line {n}.")).collect::<Vec<_>>().join("\n\n");
    let markdown = format!("{}\n\n{prose}", table(14, 3, |n| format!("cell {n}")));
    let id = rig.show(760., markdown);
    // The chat opens at its end; back up to the table.
    for _ in 0..2 {
        rig.wheel(point(px(300.), px(300.)), 0., 5000.);
    }
    let view = rig.find(format!("table-view-{id}")).expect("the table");
    let track = rig.find(format!("table-track-{id}")).expect("its columns");
    assert!(track.size.width > view.size.width + px(100.), "{track:?} in {view:?}");

    // The wheel over the table is the chat's.
    let over = point(view.center().x, view.center().y);
    rig.wheel(over, 0., -60.);
    let moved = rig.find(format!("table-view-{id}")).expect("still there");
    assert!(moved.top() < view.top() - px(20.), "the chat did not scroll: {view:?} {moved:?}");

    // Sideways is the table's, and reaches the last column.
    let over = point(moved.center().x, moved.center().y);
    rig.wheel(over, -5000., 0.);
    let slid = rig.find(format!("table-track-{id}")).expect("its columns");
    assert!((slid.right() - moved.right()).abs() <= px(1.), "{slid:?} in {moved:?}");
    assert_eq!(slid.top(), rig.find(format!("table-view-{id}")).expect("there").top());

    // The bar brings it back.
    let bar = point(moved.right() - px(20.), moved.bottom() - px(5.));
    let left = point(moved.left() - px(400.), bar.y);
    rig.cx.simulate_mouse_move(bar, None, Modifiers::default());
    rig.frames();
    rig.cx.simulate_mouse_down(bar, MouseButton::Left, Modifiers::default());
    rig.cx.simulate_mouse_move(left, Some(MouseButton::Left), Modifiers::default());
    rig.cx.simulate_mouse_up(left, MouseButton::Left, Modifiers::default());
    rig.frames();
    let back = rig.find(format!("table-track-{id}")).expect("its columns");
    assert!((back.left() - moved.left()).abs() <= px(1.), "{back:?} in {moved:?}");
}

/// A path may break after a `/`, as today, so a table of files and sentences
/// wraps in the chat's width instead of running off it.
#[gpui_kit::test]
fn a_path_wraps_at_its_slashes_instead_of_widening_the_table(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let markdown = "| File | Line | What is wrong | Risk |\n|---|---|---|---|\n| src/apps/agent/components/conversation/work-log/WorkLog.tsx | 214 | the card is read before it is laid out and the reader sees it move | high |\n";
    let id = rig.show(760., markdown.into());
    let view = rig.find(format!("table-view-{id}")).expect("the table");
    let track = rig.find(format!("table-track-{id}")).expect("its columns");
    assert_eq!(view.size.width, track.size.width, "it scrolls sideways");
}

#[gpui_kit::test]
fn a_table_that_fits_is_as_wide_as_the_reply(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    for columns in [2, 5] {
        let id = rig.show(1200., table(columns, 2, |_| "12".into()));
        let view = rig.find(format!("table-view-{id}")).expect("the table");
        let track = rig.find(format!("table-track-{id}")).expect("its columns");
        assert_eq!(view.size.width, track.size.width);
        let reply = rig.find(format!("prose-{id}")).expect("the reply");
        assert_eq!(view.size.width, reply.size.width);
    }
}

//! The saved transcript choices (Preferences → Transcript), each one seen in a
//! test window: work cards off, runs that fold, chapters, thoughts that open by
//! themselves, the reply's footer, layout blocks as code and the pinned
//! question.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, EventKind, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{Chip, Options, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    px, size, AppContext as _, Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext,
};

const CHAT: &str = "test";

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    view: Entity<TranscriptView>,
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
    cx.simulate_resize(size(px(820.), px(860.)));
    let mut rig = Rig {
        cx,
        view: view.expect("a view"),
    };
    rig.frames(2);
    rig
}

/// Today's defaults, without work cards.
fn plain() -> Options {
    Options {
        work_cards: false,
        spine: false,
        ..Options::default()
    }
}

impl Rig<'_> {
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
            self.cx.update(|window, cx| window.render_frame(cx));
            self.cx.run_until_parked();
        }
    }

    fn options(&mut self, options: Options) {
        let view = self.view.clone();
        self.cx
            .update(|_, cx| view.update(cx, |view, cx| view.set_options(options, cx)));
        self.frames(40);
    }

    fn show(&mut self, items: Vec<Item>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: CHAT.into(),
                        title: "Test".into(),
                        items,
                    },
                    cx,
                )
            })
        });
        self.frames(40);
    }

    fn send(&mut self, events: Vec<ChatEvent>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                for event in &events {
                    view.apply(event, cx);
                }
            })
        });
        self.frames(40);
    }

    fn find(&mut self, selector: &str) -> Option<Bounds<Pixels>> {
        self.cx
            .debug_bounds(Box::leak(selector.to_string().into_boxed_str()))
    }

    fn has(&mut self, selector: &str) -> bool {
        self.find(selector).is_some()
    }

    fn click(&mut self, selector: &str) {
        let centre = self
            .find(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"))
            .center();
        self.cx.simulate_click(centre, Modifiers::default());
        self.frames(40);
    }
}

fn upsert(item: Item) -> ChatEvent {
    ChatEvent::ItemUpsert {
        chat_id: CHAT.into(),
        item,
    }
}

fn user(id: &str, text: &str, ended: bool) -> Item {
    Item::User {
        id: id.into(),
        text: text.into(),
        started_at: Some(1_700_000_000_000),
        ended_at: ended.then_some(1_700_000_240_000),
        pictures: Vec::new(),
    }
}

fn words(id: &str, text: &str) -> Item {
    Item::Assistant {
        id: id.into(),
        markdown: text.into(),
    }
}

fn thought(id: &str) -> Item {
    Item::Thinking {
        id: id.into(),
        text: "Looking at it.".into(),
        started_at: None,
        duration_ms: Some(900),
    }
}

fn tool(id: &str, name: &str, args: &str) -> Item {
    Item::Tool {
        id: id.into(),
        name: name.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: name.into(),
            args: args.into(),
            args_complete: true,
            result: Some("ok".into()),
            ..ToolCall::default()
        }),
    }
}

fn read(id: &str) -> Item {
    tool(id, "file_read", "{\"path\":\"a.rs\"}")
}

fn started() -> ChatEvent {
    ChatEvent::TurnStarted {
        chat_id: CHAT.into(),
        turn_id: "t".into(),
        started_at: 1,
    }
}

fn finished() -> ChatEvent {
    ChatEvent::TurnFinished {
        chat_id: CHAT.into(),
        turn_id: "t".into(),
    }
}

/// The page went by where the output stands, not by the row that was clicked: a
/// long command between the two sent the row out at the top (2026-12-29).
#[gpui_kit::test]
fn an_opened_step_taller_than_the_view_keeps_its_row_in_view(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.cx.simulate_resize(size(px(820.), px(420.)));
    rig.options(plain());
    let lines = "print(1)\\n".repeat(120);
    let command = format!(r#"{{"command":"{lines}"}}"#);
    let Item::Tool { id, name, summary, status, call } = tool("long", "shell_execute", &command) else {
        unreachable!()
    };
    let result = format!(r#"{{"command":"{lines}","stdout":"{lines}","exitCode":0}}"#);
    let call = Arc::new(ToolCall { result: Some(result.into()), ..(*call).clone() });
    rig.show(vec![
        user("u", "Go", true),
        words("w", &"Some words of the answer.\n\n".repeat(12)),
        Item::Tool { id, name, summary, status, call },
    ]);
    rig.click("step-long");
    rig.frames(20);
    let row = rig.find("step-long").expect("the clicked row is drawn");
    assert!(row.top() >= px(0.) && row.top() < px(60.), "the clicked row is at {row:?}");
    assert!(rig.has("result-long"));
}

#[gpui_kit::test]
fn without_work_cards_every_step_is_a_row_and_three_calls_fold(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    rig.show(vec![
        user("u", "Go", true),
        read("a"),
        words("w", "Now the second file."),
        read("b"),
        read("c"),
        read("d"),
        words("end", "Done."),
    ]);
    assert!(!rig.has("card-head-tools-a"), "no work card");
    // One call is one row; three are one line, folded once the turn is over.
    assert!(rig.has("step-a"));
    assert!(rig.has("run-head-tools-b") && !rig.has("step-b"));
    rig.click("run-head-tools-b");
    assert!(rig.has("step-b") && rig.has("step-d"));
    rig.click("run-head-tools-b");
    assert!(!rig.has("step-b"));
}

#[gpui_kit::test]
fn a_running_run_is_open_until_something_lands_under_it(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    rig.show(Vec::new());
    rig.send(vec![started(), upsert(user("u", "Go", false))]);
    assert!(rig.has("waiting-bars"), "bars until the first row");
    rig.send(vec![upsert(read("a")), upsert(read("b")), upsert(read("c"))]);
    assert!(!rig.has("waiting-bars"));
    assert!(rig.has("step-c"), "the live edge is open");
    rig.send(vec![upsert(words("w", "Reading done."))]);
    assert!(rig.has("run-head-tools-a") && !rig.has("step-c"));
    rig.options(Options {
        runs_open: true,
        ..plain()
    });
    assert!(rig.has("step-c"), "Keep tool runs open");
}

#[gpui_kit::test]
fn the_next_chapter_folds_the_one_before(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    rig.show(vec![
        user("u", "Go", true),
        tool("c1", "chapter", r#"{"title":"Read"}"#),
        read("a"),
        tool("c2", "chapter", r#"{"title":"Change"}"#),
        read("b"),
        words("end", "Done."),
    ]);
    assert!(!rig.has("step-a") && rig.has("step-b"));
    assert!(rig.has("prose-end"), "the answer is outside the chapter's box");
    rig.click("chapter-c1");
    assert!(rig.has("step-a"));
}

#[gpui_kit::test]
fn a_thought_opens_while_it_is_written_only_when_asked(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    rig.show(Vec::new());
    rig.send(vec![started(), upsert(user("u", "Go", false)), upsert(thought("th"))]);
    assert!(rig.has("result-th"), "open while it is the live row");
    rig.send(vec![upsert(read("a"))]);
    assert!(!rig.has("result-th"), "folds once the model moves on");
    rig.options(Options {
        reasoning_live: false,
        ..plain()
    });
    rig.send(vec![upsert(thought("th2"))]);
    assert!(!rig.has("result-th2"), "Folded stays folded");
    rig.options(Options {
        hide_reasoning: true,
        ..plain()
    });
    assert!(!rig.has("step-th") && !rig.has("step-th2"));
}

#[gpui_kit::test]
fn the_footer_says_when_how_long_and_what(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    rig.show(vec![
        user("u", "Go", true),
        tool("w", "file_write", r#"{"path":"a.rs","content":"one\ntwo\n"}"#),
        Item::Request {
            id: "r".into(),
            events: 1,
            output_tokens: 120,
            ms: Some(500),
            estimated: false,
        },
        words("end", "Done."),
    ]);
    assert!(rig.has("reply-worked-r:end"), "Worked 4m is always there");
    assert!(!rig.has("reply-time-r:end") && !rig.has("turn-summary"));
    rig.options(Options {
        timestamps: true,
        turn_summary: true,
        ..plain()
    });
    assert!(rig.has("reply-time-r:end"));
    assert!(rig.has("turn-summary"));
}

#[gpui_kit::test]
fn a_layout_block_is_code_when_the_layout_switch_is_off(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(vec![
        user("u", "Go", true),
        words("end", "```aurora-ui\n{\"root\":\"a\",\"nodes\":{\"a\":{\"type\":\"Note\",\"text\":\"Hello\"}}}\n```"),
    ]);
    assert!(rig.has("reply-layout"));
    rig.options(Options {
        reply_layout: false,
        ..Options::default()
    });
    assert!(!rig.has("reply-layout"));
}

#[gpui_kit::test]
fn without_work_cards_the_question_is_pinned_only_when_asked(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let long = "A line of the answer.\n\n".repeat(60);
    let items = vec![user("u", "What is this?", true), words("end", &long)];
    rig.options(plain());
    rig.show(items.clone());
    assert!(!rig.has("pinned-question"), "off: the question scrolls away");
    rig.options(Options {
        sticky_user: true,
        ..plain()
    });
    rig.show(items);
    assert!(rig.has("pinned-question"));
}

#[gpui_kit::test]
fn reads_and_edits_wear_their_file_mark_without_growing_the_row(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    let read = tool("r", "file_read", r#"{"path":"made-up.rs"}"#);
    let edit = tool("e", "file_edit", r#"{"path":"src/made-up.tsx","old_string":"a","new_string":"b"}"#);
    let run = tool("s", "shell_execute", r#"{"command":"pnpm test"}"#);
    rig.show(vec![user("u", "Go", true), read, words("w", "Now."), edit, words("w2", "Now."), run]);
    assert!(rig.has("file-mark-made-up.rs") && rig.has("file-mark-src/made-up.tsx"));
    let (marked, plain_row) = (rig.find("step-r").expect("read"), rig.find("step-s").expect("run"));
    assert_eq!(marked.size.height, plain_row.size.height, "the row keeps its height");
    // The opened edit names its file with the mark too.
    rig.click("step-e");
    assert!(rig.has("result-e"));
}

/// "2 files" stood there, and which ones was only seen by opening the row
/// (Alvan, 2026-12-30).
#[gpui_kit::test]
fn an_edit_of_several_files_names_them(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    let edit = |id: &str, paths: &[&str]| {
        let edits: Vec<String> = paths.iter().map(|path| format!(r#"{{"path":"{path}","old_string":"a","new_string":"b"}}"#)).collect();
        tool(id, "file_edit", &format!(r#"{{"edits":[{}]}}"#, edits.join(",")))
    };
    let two = edit("two", &["src/app/MainWindowBrowser.cpp", "src/ui/BrowserFilePress.h"]);
    let many = edit("many", &["a/mod.rs", "b/mod.rs", "c.rs", "d.rs", "e.rs"]);
    let run = tool("s", "shell_execute", r#"{"command":"pnpm test"}"#);
    rig.show(vec![user("u", "Go", true), two, words("w", "Now."), many, words("w2", "Now."), run]);
    let (first, second) = (
        rig.find("step-file-MainWindowBrowser.cpp").expect("the first name"),
        rig.find("step-file-BrowserFilePress.h").expect("the second name"),
    );
    let row = rig.find("step-two").expect("the row");
    assert!(first.right() < second.left() && second.right() < row.right(), "{first:?} {second:?}");
    assert_eq!(row.size.height, rig.find("step-s").expect("run").size.height, "the row keeps its height");
    // Of five, two and how many more; two of one name by their folders.
    assert!(rig.has("step-file-a/mod.rs") && rig.has("step-file-b/mod.rs"));
    assert!(!rig.has("step-file-c.rs"));
}

/// Alvan, 2026-12-29: "whatever he ran the commands plus the output we should be
/// able to copy".
#[gpui_kit::test]
fn a_command_and_its_output_are_each_copied_by_their_own_button(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    let lines: String = (1..=200).map(|n| format!("line {n}\\n")).collect();
    let run = tool("s", "shell_execute", r#"{"command":"pnpm test","shell":"bash"}"#);
    let Item::Tool { id, name, summary, status, call } = run else { unreachable!() };
    let result = format!(r#"{{"command":"pnpm test","stdout":"{lines}","exitCode":0}}"#);
    let call = ToolCall { result: Some(result.into()), ..(*call).clone() };
    rig.show(vec![user("u", "Go", true), Item::Tool { id, name, summary, status, call: Arc::new(call) }]);
    rig.click("step-s");
    rig.cx.run_until_parked();
    let copied = |rig: &mut Rig| {
        rig.cx.update(|_, cx| cx.read_from_clipboard()).and_then(|item| item.text()).unwrap_or_default()
    };
    rig.click("copy-command:s");
    assert_eq!(copied(&mut rig), "pnpm test");
    rig.click("copy-output:s");
    let output = copied(&mut rig);
    assert!(output.starts_with("line 1\n") && output.contains("line 200"), "{output:.60}");
    // The box scrolls under the button, which stays in the corner.
    let (held, inside) = (rig.find("copy-output:s").expect("shown"), rig.find("result-s").expect("open"));
    assert!(held.right() <= inside.right() && held.top() >= inside.top());
}

/// A background command's ending is named by the whole command, and ran out of
/// the column (Alvan, 2026-12-28).
#[gpui_kit::test]
fn a_row_named_by_a_long_command_ends_where_the_column_does(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let command = "cd /c/Users/me/Documents/project && python -m pytest tests -q -p no:cacheprovider".repeat(4);
    rig.show(vec![
        user("u", "Run them", true),
        words("end", "Running."),
        Item::Event {
            id: "e".into(),
            kind: EventKind::BackgroundEnded,
            title: format!("Finished {command}"),
            text: format!("Finished {command} · exit 0").into(),
        },
    ]);
    rig.frames(10);
    for open in [false, true] {
        if open {
            rig.click("step-e");
            rig.frames(4);
        }
        let row = rig.find("step-e").expect("the row");
        let title = rig.find("step-title-e").expect("its title");
        assert!(title.right() < row.right(), "open {open}: {title:?} in {row:?}");
    }
}

#[gpui_kit::test]
fn a_chip_with_no_place_in_the_words_stands_over_them(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(vec![user("u", "Do it /tdd", true), words("end", "Done.")]);
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            let chip = |title: &str| Chip {
                kind: "skill".into(),
                title: title.into(),
                marker: None,
                hint: None,
            };
            let element = Chip {
                kind: "element".into(),
                title: "<button> Save".into(),
                marker: Some("@element:1".into()),
                hint: Some("selector: #save".into()),
            };
            let chips = [("u".to_string(), vec![chip("tdd"), chip("review"), element])];
            view.set_chips(chips.into_iter().collect(), cx);
        })
    });
    rig.frames(10);
    assert!(rig.has("chip-u-review"));
    assert!(!rig.has("chip-u-tdd"), "it is marked where it stands");
    assert!(rig.has("pill-u-0") && !rig.has("pill-u-1"));
    // Its token is not in these words, so the element stands over them.
    assert!(rig.has("chip-u-<button> Save"));
}

#[gpui_kit::test]
fn a_message_is_a_bubble_on_the_right_without_cards_and_a_band_with_them(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.options(plain());
    rig.show(vec![user("u", "Short.", true), words("end", "Done.")]);
    let bubble = rig.find("user-u").expect("the message");
    let words = rig.find("words-u").expect("its words");
    assert!(words.size.width > px(20.), "the words keep their width: {words:?}");
    assert!(bubble.size.width < px(400.), "a short message is a small bubble: {bubble:?}");
    assert!(bubble.origin.x > px(300.), "on the right: {bubble:?}");
    rig.options(Options::default());
    let band = rig.find("user-u").expect("the message");
    assert!(band.size.width > px(600.), "a band across the column: {band:?}");
}

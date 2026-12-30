//! What the Kit's inline tokens do under real key events, before pills are
//! built on them. A headless window: nothing touches the person's keyboard
//! or clipboard.

use gpui_kit::component::input::{InlineToken, Textarea, TextareaState};
use gpui_kit::{
    AppContext as _, Context, Entity, EntityInputHandler as _, IntoElement, ParentElement as _,
    Render, Styled as _, TestAppContext, VisualTestContext, Window,
};

/// "see " + pill + " now"; the pill stands for [`PILL`].
const PILL: &str = "@src/a.rs";
const FULL: &str = "see @src/a.rs now";
/// Byte positions of the pill in [`FULL`].
const FROM: usize = 4;
const TO: usize = 13;

struct Holder(Entity<TextareaState>);

impl Render for Holder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::div().size_full().child(Textarea::new(&self.0))
    }
}

struct Box_<'a> {
    input: Entity<TextareaState>,
    cx: &'a mut VisualTestContext,
}

impl Box_<'_> {
    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    fn pill(&mut self) {
        let token = InlineToken::new("file:src/a.rs", PILL).with_label("a.rs");
        let input = self.input.clone();
        self.cx.update(|window, cx| {
            input.update(cx, |s, cx| s.replace_with_token(token, window, cx)).expect("a pill");
        });
        self.cx.run_until_parked();
    }

    fn text(&mut self) -> String {
        self.input.read_with(self.cx, |s, _| s.value().to_string())
    }

    fn cursor(&mut self) -> usize {
        self.input.read_with(self.cx, |s, _| s.cursor())
    }

    fn selected(&mut self) -> std::ops::Range<usize> {
        self.input.read_with(self.cx, |s, _| s.selected_range())
    }

    fn pills(&mut self) -> Vec<(usize, usize)> {
        self.input.read_with(self.cx, |s, _| {
            s.tokens().iter().map(|t| (t.range().start, t.range().end)).collect()
        })
    }

    fn clipboard(&mut self) -> String {
        self.cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default()
    }

    /// "see [pill] now", the cursor at the end.
    fn sentence(&mut self) {
        self.type_text("see ");
        self.pill();
        self.type_text(" now");
        assert_eq!((self.text().as_str(), self.pills()), (FULL, vec![(FROM, TO)]), "setting up");
    }
}

fn open(cx: &mut TestAppContext) -> Box_<'_> {
    cx.update(gpui_kit::init);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 9));
        input.update(cx, |input, cx| input.focus(window, cx));
        made = Some(input.clone());
        Holder(input)
    });
    cx.run_until_parked();
    Box_ { input: made.expect("made"), cx }
}

#[gpui_kit::test]
fn backspace_and_delete_take_the_whole_pill(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.sentence();
    b.keys("left left left left");
    assert_eq!(b.cursor(), TO);
    b.keys("backspace");
    assert_eq!((b.text().as_str(), b.pills()), ("see  now", vec![]), "one Backspace");
    b.keys("ctrl-z");
    assert_eq!((b.text().as_str(), b.pills()), (FULL, vec![(FROM, TO)]), "undo brings the pill back");
    b.keys("ctrl-y");
    assert_eq!((b.text().as_str(), b.pills()), ("see  now", vec![]), "redo takes it again");
    b.keys("ctrl-z home right right right right");
    assert_eq!(b.cursor(), FROM);
    b.keys("delete");
    assert_eq!((b.text().as_str(), b.pills()), ("see  now", vec![]), "one Delete");
}

#[gpui_kit::test]
fn arrows_step_over_a_pill(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.sentence();
    b.keys("home right right right right right");
    assert_eq!(b.cursor(), TO, "Right over the pill");
    b.keys("left");
    assert_eq!(b.cursor(), FROM, "Left over the pill");
    b.keys("end");
    assert_eq!(b.cursor(), FULL.len());
    b.keys("ctrl-left ctrl-left");
    let at = b.cursor();
    assert!(at <= FROM || at >= TO, "Ctrl+Left never lands inside: {at}");
    b.keys("home ctrl-right ctrl-right");
    let at = b.cursor();
    assert!(at <= FROM || at >= TO, "Ctrl+Right never lands inside: {at}");
}

#[gpui_kit::test]
fn a_pill_can_be_first(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.pill();
    b.keys("home");
    assert_eq!(b.cursor(), 0);
    b.type_text("x");
    assert_eq!((b.text().as_str(), b.pills()), ("x@src/a.rs", vec![(1, 10)]), "typing before it");
    b.keys("backspace end backspace");
    assert_eq!((b.text().as_str(), b.pills()), ("", vec![]));
}

#[gpui_kit::test]
fn a_selection_takes_the_whole_pill_and_copy_is_plain_text(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.sentence();
    b.keys("home right right right right shift-right");
    assert_eq!(b.selected(), FROM..TO, "Shift+Right selects the whole pill");
    b.keys("ctrl-c");
    assert_eq!(b.clipboard(), PILL);
    b.keys("ctrl-a ctrl-c");
    assert_eq!(b.clipboard(), FULL);
    b.keys("ctrl-x");
    assert_eq!((b.text().as_str(), b.pills()), ("", vec![]), "cut");
    b.keys("ctrl-v");
    assert_eq!((b.text().as_str(), b.pills()), (FULL, vec![]), "a paste is words, not a pill");
    b.keys("ctrl-z ctrl-z");
    assert_eq!((b.text().as_str(), b.pills()), (FULL, vec![(FROM, TO)]), "undo paste, then cut");
}

#[gpui_kit::test]
fn an_input_method_composes_beside_a_pill(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.sentence();
    b.keys("left left left left");
    let input = b.input.clone();
    b.cx.update(|window, cx| {
        input.update(cx, |s, cx| {
            s.replace_and_mark_text_in_range(None, "ka", None, window, cx);
            s.replace_text_in_range(None, "か", window, cx);
        });
    });
    b.cx.run_until_parked();
    assert_eq!(b.pills(), vec![(FROM, TO)], "the pill is untouched");
    assert_eq!(b.text(), "see @src/a.rsか now");
}

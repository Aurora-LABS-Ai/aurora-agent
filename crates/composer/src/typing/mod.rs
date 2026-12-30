//! Typing help, today's `useComposerTyping`: a misspelled word is fixed as it
//! is finished, and grey text offers the rest of a word or the next one. The
//! engine is local and uses no model. Tab or → takes the grey text, Escape lets
//! it go; Ctrl+Z, or Backspace right after a fix, gives back what was typed and
//! that word is never fixed again. Nothing happens in code, paths, `@` or `/`
//! words, other languages, or while dictating.
//!
//! The grey text is painted over the box at the caret and is never part of the
//! words.

mod rules;

use std::time::{Duration, Instant};

use aurora_theme as theme;
use gpui_kit::{
    canvas, point, AnyElement, App, AppContext as _, Context, Focusable as _, IntoElement as _,
    SharedString, Styled as _, Task, TextAlign, TextRun, Window,
};
use serde_json::{json, Value};

use crate::Composer;

/// The saved choices, held by the engine.
const PREFS: &str = "aurora-agent-window-typing";
/// How long a Backspace still means "undo that fix".
const UNDO_WINDOW: Duration = Duration::from_secs(8); // theme-exempt: how long an undo is offered, not motion

#[derive(Clone, Copy, Default, PartialEq)]
struct Wanted {
    autocorrect: bool,
    completion: bool,
    next_word: bool,
    learn: bool,
}

impl Wanted {
    fn engine(self) -> bool {
        self.autocorrect || self.completion || self.next_word
    }
}

/// The grey text, and the words it was offered after.
#[derive(Clone)]
struct Ghost {
    after: String,
    insert: String,
    word: String,
}

/// A fix just made, so that it can be undone.
struct Fix {
    original: String,
    corrected: String,
    boundary: char,
    previous: String,
    at: Instant,
    /// The words as they were typed, which Ctrl+Z brings back.
    typed: String,
}

#[derive(Default)]
pub(crate) struct Typing {
    wanted: Wanted,
    ready: bool,
    /// The words at the last change.
    seen: String,
    ghost: Option<Ghost>,
    /// The words whose grey text was let go with Escape.
    dismissed: Option<String>,
    fix: Option<Fix>,
    query: Option<Task<()>>,
}

impl Composer {
    /// Take the saved switches (`client_prefs_get`'s values).
    pub(crate) fn set_typing_prefs(&mut self, values: Option<&Value>, cx: &mut Context<Self>) {
        let state = values
            .and_then(|values| values[PREFS].as_str())
            .and_then(|saved| serde_json::from_str::<Value>(saved).ok())
            .map_or(Value::Null, |saved| saved["state"].clone());
        let on = |key: &str, default: bool| state[key].as_bool().unwrap_or(default);
        let wanted = Wanted {
            autocorrect: on("autocorrect", false),
            completion: on("completion", false),
            next_word: on("nextWord", false),
            // Today's default: on.
            learn: on("learn", true),
        };
        if wanted == self.typing.wanted {
            return;
        }
        self.typing.wanted = wanted;
        self.typing.ghost = None;
        if wanted.engine() && !self.typing.ready {
            let Some(host) = self.queue.host() else { return };
            cx.spawn(async move |this, cx| {
                let loaded = host.call("typing_assist_ensure_ready", json!({})).await;
                let _ = this.update(cx, |this, cx| {
                    match loaded {
                        Ok(_) => this.typing.ready = true,
                        Err(error) => this.warn(&format!("Typing help could not start: {error}"), cx),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The grey text on show.
    pub fn suggested_words(&self) -> Option<&str> {
        self.typing.ghost.as_ref().map(|ghost| ghost.insert.as_str())
    }

    fn call_typing(&self, command: &'static str, args: Value, cx: &mut Context<Self>) {
        let Some(host) = self.queue.host() else { return };
        cx.background_spawn(async move {
            if let Err(error) = host.call(command, args).await {
                eprintln!("{command} failed: {error}");
            }
        })
        .detach();
    }

    fn learn(&self, previous: &str, word: &str, cx: &mut Context<Self>) {
        if self.typing.wanted.learn && !word.is_empty() {
            self.call_typing("typing_assist_learn", json!({ "previous": previous, "word": word }), cx);
        }
    }

    /// The caret sits at the very end of the words with nothing selected, and
    /// nothing else owns the keys.
    fn at_end(&self, cx: &App) -> bool {
        let input = self.input.read(cx);
        input.selected_range().is_empty()
            && input.cursor() == input.value().len()
            && !input.is_composing()
            && !self.recording()
            && !self.list_open()
    }

    /// The box was filled by the window, which reports no change: the next
    /// key is typing after these words.
    pub(crate) fn box_filled(&mut self, text: String) {
        self.typing.seen = text;
        self.typing.ghost = None;
        self.typing.query = None;
    }

    /// The words changed.
    pub(crate) fn typing_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let before = std::mem::replace(&mut self.typing.seen, text.clone());
        self.typing.query = None;
        if before == text {
            return;
        }
        // Ctrl+Z took the fix back: the word was wanted as typed.
        if self.typing.fix.as_ref().is_some_and(|fix| fix.typed == text) {
            if let Some(fix) = self.typing.fix.take() {
                self.teach_undo(&fix, cx);
            }
            self.typing.ghost = None;
            return;
        }
        let ghost = self.typing.ghost.take();
        let wanted = self.typing.wanted;
        if self.recording() || self.input.read(cx).is_composing() {
            return;
        }
        let caret = self.input.read(cx).cursor();
        // One character typed at the caret, not a paste or a whole new text.
        let typed = caret > 0
            && text.get(..caret).and_then(|head| head.chars().next_back()).is_some_and(|c| {
                let at = caret - c.len_utf8();
                text.len() == before.len() + c.len_utf8()
                    && before.get(..at) == text.get(..at)
                    && before.get(at..) == text.get(caret..)
            });
        if typed {
            self.finish_word(&text, caret, window, cx);
        }
        if !(wanted.completion || wanted.next_word) || !self.at_end(cx) {
            return;
        }
        // Typing what the grey text says shortens it without asking again.
        if let Some(mut ghost) = ghost {
            if let Some(rest) = text
                .strip_prefix(ghost.after.as_str())
                .and_then(|more| ghost.insert.strip_prefix(more))
                .filter(|rest| !rest.is_empty())
            {
                ghost.insert = rest.to_string();
                ghost.after = text.clone();
                self.typing.ghost = Some(ghost);
                return;
            }
        }
        if !typed || self.typing.dismissed.as_deref() == Some(text.as_str()) || !rules::may_help(&text) {
            return;
        }
        self.ask_for_words(text, cx);
    }

    /// A boundary was typed: teach the finished word, or fix it.
    fn finish_word(&mut self, text: &str, caret: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(boundary) = text[..caret].chars().next_back() else { return };
        if !" .,;:!?\n".contains(boundary) {
            return;
        }
        let head = &text[..caret - boundary.len_utf8()];
        let (word, previous) = rules::split_tail(head);
        if word.is_empty() || !rules::may_help(head) {
            return;
        }
        let (word, previous) = (word.to_string(), previous.to_string());
        if !self.typing.wanted.autocorrect {
            self.learn(&previous, &word, cx);
            return;
        }
        let Some(host) = self.queue.host() else { return };
        let asked = text[..caret].to_string();
        let args = json!({ "word": word, "previous": previous });
        cx.spawn_in(window, async move |this, cx| {
            let answer = host.call("typing_assist_correct", args).await;
            let _ = this.update_in(cx, move |this, window, cx| {
                let corrected = match &answer {
                    Ok(Value::String(fixed)) if *fixed != word => fixed.clone(),
                    Ok(_) => return this.learn(&previous, &word, cx),
                    Err(error) => return eprintln!("typing_assist_correct failed: {error}"),
                };
                // Typed on since: leave the word as it is.
                let text = this.input.read(cx).value().to_string();
                if this.input.read(cx).cursor() != asked.len() || !text.starts_with(&asked) {
                    return;
                }
                let start = asked.len() - boundary.len_utf8() - word.len();
                this.replace_words(start..asked.len(), &format!("{corrected}{boundary}"), window, cx);
                this.learn(&previous, &corrected, cx);
                this.typing.fix = Some(Fix {
                    original: word,
                    corrected,
                    boundary,
                    previous,
                    at: Instant::now(),
                    typed: text,
                });
            });
        })
        .detach();
    }

    /// One edit, so one undo step.
    fn replace_words(
        &mut self,
        range: std::ops::Range<usize>,
        with: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut text = self.input.read(cx).value().to_string();
        text.replace_range(range.clone(), with);
        // Our own change is not typing.
        self.typing.seen = text;
        self.typing.ghost = None;
        let with = with.to_string();
        self.input.update(cx, |input, cx| {
            input.set_selected_range(range, cx);
            input.replace(with, window, cx);
        });
        cx.notify();
    }

    fn ask_for_words(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(host) = self.queue.host() else { return };
        let wanted = self.typing.wanted;
        let wait = cx.background_executor().timer(theme::motion::FAST);
        self.typing.query = Some(cx.spawn(async move |this, cx| {
            wait.await;
            let args = json!({ "textBeforeCaret": text, "wantCompletion": wanted.completion, "wantNextWord": wanted.next_word });
            let answer = host.call("typing_assist_query", args).await;
            let _ = this.update(cx, |this, cx| {
                let Ok(found) = answer else { return };
                let (Some(insert), Some(word)) = (found["insert"].as_str(), found["word"].as_str()) else {
                    return;
                };
                if this.input.read(cx).value() != text.as_str() || !this.at_end(cx) || insert.is_empty() {
                    return;
                }
                this.typing.ghost = Some(Ghost { after: text, insert: insert.to_string(), word: word.to_string() });
                cx.notify();
            });
        }));
    }

    /// The caret may have moved without the words changing.
    pub(crate) fn typing_caret(&mut self, cx: &mut Context<Self>) {
        let stale = self.typing.ghost.as_ref().is_some_and(|ghost| {
            self.input.read(cx).value() != ghost.after.as_str() || !self.at_end(cx)
        });
        if stale && self.input.read(cx).value() == self.typing.seen.as_str() {
            self.typing.ghost = None;
            cx.notify();
        }
    }

    /// Tab or →: take the grey text. `false` when there is none, so the key
    /// keeps its own meaning.
    pub(crate) fn take_words(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.typing.ghost.is_none() || !self.at_end(cx) {
            return false;
        }
        let Some(ghost) = self.typing.ghost.take() else { return false };
        let (_, previous) = rules::split_tail(&ghost.after);
        let previous = previous.to_string();
        self.typing.seen = format!("{}{}", ghost.after, ghost.insert);
        self.input.update(cx, |input, cx| input.insert(ghost.insert, window, cx));
        self.learn(&previous, &ghost.word, cx);
        cx.notify();
        true
    }

    /// Escape: let the grey text go.
    pub(crate) fn drop_words(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(ghost) = self.typing.ghost.take() else { return false };
        self.typing.dismissed = Some(ghost.after);
        self.typing.query = None;
        cx.notify();
        true
    }

    /// Backspace right after a fix: put back what was typed.
    pub(crate) fn undo_fix(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(fix) = self.typing.fix.take() else { return false };
        let input = self.input.read(cx);
        let tail = format!("{}{}", fix.corrected, fix.boundary);
        let caret = input.cursor();
        let here = input.selected_range().is_empty()
            && input.value().get(..caret).is_some_and(|head| head.ends_with(&tail));
        if !here || fix.at.elapsed() > UNDO_WINDOW {
            return false;
        }
        let words = format!("{}{}", fix.original, fix.boundary);
        self.replace_words(caret - tail.len()..caret, &words, window, cx);
        self.teach_undo(&fix, cx);
        true
    }

    fn teach_undo(&self, fix: &Fix, cx: &mut Context<Self>) {
        self.call_typing(
            "typing_assist_undo_correct",
            json!({ "previous": fix.previous, "original": fix.original }),
            cx,
        );
    }

    /// The grey text after the caret. Painted after the words are laid out, so
    /// it never changes the box's size; one that would not fit the line is not
    /// shown.
    pub(crate) fn ghost_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ghost = self.typing.ghost.clone()?;
        let color = theme::get(cx).color;
        let input = self.input.clone();
        Some(
            canvas(
                |_, _, _| (),
                move |area, (), window, cx| {
                    let state = input.read(cx);
                    let value = state.value();
                    if value.as_ref() != ghost.after.as_str() || !state.focus_handle(cx).is_focused(window) {
                        return;
                    }
                    // The right edge of the last character; a text ending in a
                    // new line has none on its line.
                    let Some(last) = value.chars().next_back().filter(|c| *c != '\n') else { return };
                    let Some(at) = state.range_to_bounds(&(value.len() - last.len_utf8()..value.len())) else {
                        return;
                    };
                    let style = window.text_style();
                    let size = style.font_size.to_pixels(window.rem_size());
                    let words: SharedString = format!("{} →", ghost.insert).into();
                    let run = |len, color| TextRun {
                        len,
                        font: style.font(),
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = window.text_system().shape_line(
                        words.clone(),
                        size,
                        &[run(ghost.insert.len(), color.text_subtle), run(words.len() - ghost.insert.len(), color.accent)],
                        None,
                    );
                    if at.right() + shaped.width() > area.right() {
                        return;
                    }
                    let origin = point(at.right(), at.top());
                    if let Err(error) = shaped.paint(origin, at.size.height, TextAlign::Left, None, window, cx) {
                        eprintln!("the suggested words could not be drawn: {error}");
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }
}

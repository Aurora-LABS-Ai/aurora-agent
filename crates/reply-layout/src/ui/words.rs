//! Fields of text with their colour tags, and the small pieces every part
//! shares. A tone is a dot beside the words; the words keep their colour.

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::Draw;
use crate::text::{inline_runs, split_tone, tone_runs, Tone};

/// The theme's colour for a meaning.
pub(crate) fn tone_color(tone: Tone, color: &theme::Colors) -> Hsla {
    match tone {
        Tone::Good => color.added,
        Tone::Warn => color.warning,
        Tone::Bad => color.removed,
        Tone::Info => color.accent,
        Tone::Muted => color.text_muted,
    }
}

pub(crate) fn dot(tone: Tone, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex_none()
        .size(t.space.s1h)
        .rounded(t.radius.pill)
        .bg(tone_color(tone, &t.color))
}

/// The words with a dot before them.
pub(crate) fn dotted(tone: Option<Tone>, words: AnyElement, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    match tone {
        None => words,
        Some(tone) => div()
            .flex()
            .items_center()
            .gap(t.space.s1h)
            .min_w_0()
            .child(dot(tone, cx))
            .child(div().min_w_0().child(words))
            .into_any_element(),
    }
}

/// A field as written: inline Markdown, each tagged stretch with its own dot.
pub(crate) fn words(draw: &Draw, text: &str, window: &mut Window, cx: &mut App) -> AnyElement {
    let (rest, whole) = split_tone(text);
    let runs = tone_runs(rest);
    if runs.iter().all(|(_, tone)| tone.is_none()) {
        let inner = (draw.inline)(rest, window, cx);
        return dotted(whole, inner, cx);
    }
    let space = theme::get(cx).space.s1;
    // A gap only where the sentence had a space, so "doc." stays together.
    let mut spaced = false;
    let mut pieces = Vec::new();
    for (run, tone) in runs {
        let before = spaced || run.starts_with(char::is_whitespace);
        spaced = run.ends_with(char::is_whitespace);
        let inner = (draw.inline)(run.trim(), window, cx);
        let piece = dotted(tone.or(whole), inner, cx);
        pieces.push(
            div()
                .min_w_0()
                .when(before && !pieces.is_empty(), |d| d.ml(space))
                .child(piece),
        );
    }
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .min_w_0()
        .children(pieces)
        .into_any_element()
}

/// A part's frame: its title and line under it, then the body.
pub(crate) fn framed(
    draw: &Draw,
    title: &str,
    subtitle: Option<&str>,
    body: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let head = (!title.is_empty()).then(|| words(draw, title, window, cx));
    let under = subtitle.map(|s| words(draw, s, window, cx));
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(t.space.s2)
        .when_some(head, |d, head| {
            d.child(div().font_weight(t.roles.get(Role::Section).weight).child(head))
        })
        .when_some(under, |d, under| {
            d.child(
                div()
                    .text_role(Role::Help, cx)
                    .text_color(t.color.text_subtle)
                    .child(under),
            )
        })
        .child(body)
        .into_any_element()
}

/// A quiet card.
pub(crate) fn card(cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .min_w_0()
        .rounded(t.radius.lg)
        .bg(t.color.card)
        .border(theme::stroke::HAIRLINE)
        .border_color(t.color.card_line)
}

/// A small tag such as "Live" or "p95".
pub(crate) fn tag(text: &str, cx: &App) -> Div {
    let t = theme::get(cx);
    div()
        .flex_none()
        .px(t.space.s1h)
        .rounded(t.radius.sm)
        .bg(t.color.quiet)
        .text_role(Role::Quiet, cx)
        .text_color(t.color.text_muted)
        .child(text.to_string())
}

/// Quiet words.
pub(crate) fn quiet(draw: &Draw, text: &str, window: &mut Window, cx: &mut App) -> Div {
    let inner = words(draw, text, window, cx);
    let t = theme::get(cx);
    div()
        .min_w_0()
        .text_role(Role::Help, cx)
        .line_height(relative(theme::LINE_BODY))
        .text_color(t.color.text_muted)
        .child(inner)
}

/// Rows of `per` equal cells.
pub(crate) fn equal_rows(mut cells: Vec<AnyElement>, per: usize, cx: &App) -> Div {
    let t = theme::get(cx);
    let per = per.max(1);
    let mut grid = div().flex().flex_col().w_full().gap(t.space.s2);
    while !cells.is_empty() {
        let row: Vec<AnyElement> = cells.drain(..per.min(cells.len())).collect();
        let missing = per - row.len();
        grid = grid.child(
            div()
                .flex()
                .w_full()
                .gap(t.space.s2)
                .children(
                    row.into_iter()
                        .map(|cell| div().flex_1().min_w_0().flex().flex_col().child(cell)),
                )
                .children((0..missing).map(|_| div().flex_1().min_w_0())),
        );
    }
    grid
}

/// A field's words with nothing drawn: for a screen reader's name.
pub(crate) fn bare(text: &str) -> String {
    inline_runs(text).into_iter().map(|run| run.text).collect()
}

/// One text of a card: `code` in the code face, never as backticks. Unlike
/// [`words`] it holds nothing that takes the pointer, so its card is one button.
pub(crate) struct Field {
    text: String,
    runs: Vec<TextRun>,
    /// The stretches of `text` that should stay in one piece.
    pieces: Vec<std::ops::Range<usize>>,
    size: Pixels,
    line: f32,
}

impl Field {
    pub fn new(text: &str, role: Role, weight: FontWeight, color: Hsla, cx: &App) -> Self {
        let t = theme::get(cx);
        let spec = t.roles.get(role);
        let mut made = Field {
            text: String::new(),
            runs: Vec::new(),
            pieces: Vec::new(),
            size: spec.size,
            line: spec.line,
        };
        for run in inline_runs(text) {
            let start = made.text.len();
            made.text.push_str(&run.text);
            let family = if run.code { &t.code_font } else { &spec.font };
            made.runs.push(TextRun {
                len: run.text.len(),
                font: Font {
                    features: theme::font_features(),
                    weight,
                    ..font(family.clone())
                },
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            if run.code {
                made.pieces.push(start..made.text.len());
            } else {
                let mut at = start;
                for word in run.text.split_inclusive(char::is_whitespace) {
                    made.pieces.push(at..at + word.trim_end().len());
                    at += word.len();
                }
            }
        }
        made
    }

    /// The width of its widest word or piece of code: with less it breaks inside one.
    pub fn widest(&self, window: &Window) -> Pixels {
        let mut widest = Pixels::ZERO;
        for piece in self.pieces.iter().filter(|p| !p.is_empty()) {
            // A piece lies in one run: they are cut run by run.
            let mut end = 0;
            let run = self.runs.iter().find(|run| {
                end += run.len;
                piece.end <= end
            });
            let Some(run) = run else { continue };
            let word = self.text[piece.clone()].to_string();
            let run = TextRun { len: word.len(), ..run.clone() };
            widest = widest.max(window.text_system().layout_line(word, self.size, &[run], None).width);
        }
        widest
    }

    pub fn draw(self) -> Div {
        div()
            .w_full()
            .min_w_0()
            .text_size(self.size)
            .line_height(relative(self.line))
            .child(StyledText::new(self.text).with_runs(self.runs))
    }
}

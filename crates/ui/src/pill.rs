//! What was put into a message with `@` or `/`, or picked in the browser: one
//! pill for the message box and the sent message, and the tooltip that says what
//! a picked element is.

use std::ops::Range;

use aurora_theme::{self as theme, Appearance, Rgb, Role, SyntaxColors, TextRole as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The pill's shape and colours, empty. `selected`: the caret's selection is
/// over it.
pub fn pill(selected: bool, cx: &App) -> Div {
    let t = theme::get(cx);
    let (fill, line) = if selected {
        (t.color.selection, t.color.selection.alpha(1.0))
    } else {
        (t.color.hover, t.color.outline_strong)
    };
    div().rounded(t.radius.md).border(theme::stroke::HAIRLINE).border_color(line).bg(fill)
}

/// Icon and words in a pill `height` tall, cut off at `most`.
pub fn pill_with(icon: AnyElement, words: &str, height: Pixels, most: Pixels, selected: bool, cx: &App) -> Div {
    let t = theme::get(cx);
    pill(selected, cx)
        .flex()
        .items_center()
        .gap(t.space.s1)
        .px(t.space.s1h)
        .h(height)
        .max_w(most)
        .text_color(t.color.text)
        .child(div().flex_none().text_color(t.color.text_subtle).child(icon))
        .child(div().min_w_0().truncate().child(StyledText::new(words.to_string()).with_highlights(tag_colors(words, cx))))
}

/// Code colours for what they stand on: a light window's tooltip is dark.
fn colors(on: Hsla) -> SyntaxColors {
    theme::syntax_colors(if on.l < 0.5 { Appearance::Dark } else { Appearance::Light })
}

fn painted(color: Rgb) -> HighlightStyle {
    HighlightStyle { color: Some(theme::color_of(color)), ..Default::default() }
}

/// Where the `<tag>` a text starts with ends.
fn tag_end(words: &str) -> Option<usize> {
    let end = words.strip_prefix('<')?.find('>')?;
    (end > 0 && words[1..1 + end].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '_' | '\u{2060}'))).then_some(end + 2)
}

/// The colour of the `<tag>` a pill's words start with, as code draws it.
pub fn tag_colors(words: &str, cx: &App) -> Vec<(Range<usize>, HighlightStyle)> {
    let colors = colors(theme::get(cx).color.conversation);
    tag_end(words).map(|end| (0..end, painted(colors.tag))).into_iter().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Tag,
    Id,
    Class,
    State,
    Joint,
}

/// A CSS selector in its parts: `section#top > div.card:nth-of-type(2)`.
fn selector_parts(text: &str) -> Vec<(Range<usize>, Part)> {
    let mut parts = Vec::new();
    let mut from = 0;
    let mut now = Part::Tag;
    let mut depth = 0usize;
    let mut close = |from: usize, to: usize, part: Part| {
        if from < to {
            parts.push((from..to, part));
        }
    };
    for (at, c) in text.char_indices() {
        // Whatever stands inside brackets belongs to what opened them.
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth = depth.saturating_sub(1);
                continue;
            }
            _ => {}
        }
        let next = match c {
            _ if depth > 1 || (depth == 1 && !matches!(c, '(' | '[')) => continue,
            '#' => Part::Id,
            '.' => Part::Class,
            ':' | '[' => Part::State,
            '>' | '+' | '~' | ',' => Part::Joint,
            c if c.is_whitespace() => Part::Joint,
            _ if now == Part::Joint => Part::Tag,
            _ => continue,
        };
        if next != now || matches!(c, '.' | '#') {
            close(from, at, now);
            (from, now) = (at, next);
        }
    }
    close(from, text.len(), now);
    parts
}

/// `key: value`, as the engine and the message box write an element's facts.
fn fact(line: &str) -> Option<(&'static str, &str)> {
    let (key, value) = line.split_once(": ")?;
    let label = match key {
        "component" => "Component",
        "in" => "Inside",
        "selector" => "Selector",
        "class" => "Class",
        "size" => "Size",
        "url" => "Page",
        _ => return None,
    };
    Some((label, value))
}

/// The first line of a picked element's tooltip: its tag, with its id or the
/// start of its words, never the tag twice.
fn heading(title: &str, head: &str) -> String {
    match title.strip_prefix(head) {
        Some(_) => title.to_string(),
        // `<button> Save` and `<button>#save`.
        None => match tag_end(title) {
            Some(end) => format!("{head}{}", &title[end..]),
            None => head.to_string(),
        },
    }
}

/// The tooltip of a picked element: `title` is its pill, `facts` one a line, the
/// tag first.
pub fn element_tooltip(
    title: impl Into<SharedString>,
    facts: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let (title, facts) = (title.into(), facts.into());
    move |window, cx| {
        let t = theme::get(cx);
        let (title, facts) = (title.clone(), facts.clone());
        Tooltip::element(move |_, cx| {
            let t = theme::get(cx);
            let (color, space) = (t.color, t.space);
            let ink = colors(color.tooltip_bg);
            let quiet = color.tooltip_text.opacity(theme::opacity::LABEL);
            // One picked while a reply ran carries its selector alone.
            let mut lines = facts.lines().peekable();
            let head = match lines.next_if(|line| fact(line).is_none()) {
                Some(head) => heading(&title, head),
                None => title.to_string(),
            };
            let more = lines.peek().is_some();
            let tag = tag_end(&head).map(|end| (0..end, painted(ink.tag)));
            let rows = lines.map(|line| {
                let Some((label, value)) = fact(line) else {
                    return div().child(line.to_string());
                };
                let paint: Vec<_> = match label {
                    "Inside" | "Selector" => selector_parts(value)
                        .into_iter()
                        .map(|(range, part)| {
                            let style = match part {
                                Part::Tag => painted(ink.tag),
                                Part::Id => painted(ink.number),
                                Part::Class => painted(ink.function),
                                Part::State => painted(ink.type_name),
                                Part::Joint => HighlightStyle { color: Some(quiet), ..Default::default() },
                            };
                            (range, style)
                        })
                        .collect(),
                    "Component" => vec![(0..value.len(), painted(ink.type_name))],
                    "Class" => vec![(0..value.len(), painted(ink.function))],
                    "Page" => vec![(0..value.len(), painted(ink.link))],
                    _ => vec![(0..value.len(), painted(ink.number))],
                };
                div()
                    .flex()
                    .gap(space.s3)
                    .child(div().flex_none().w(theme::TOOLTIP_LABEL_WIDTH).text_color(quiet).child(label))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(t.code_font.clone())
                            .line_clamp(FACT_LINES)
                            .text_ellipsis()
                            .child(StyledText::new(value.to_string()).with_highlights(paint)),
                    )
            });
            div()
                .debug_selector(|| "element-tooltip".into())
                .w(theme::TOOLTIP_FACTS_WIDTH)
                .whitespace_normal()
                .flex()
                .flex_col()
                .gap(space.s1)
                .py(space.s1)
                .child(
                    div()
                        .truncate()
                        .font_family(t.code_font.clone())
                        .child(StyledText::new(head).with_highlights(tag)),
                )
                .when(more, |this| {
                    this.child(div().h(theme::stroke::HAIRLINE).bg(color.tooltip_line))
                })
                .children(rows)
        })
        .bg(t.color.tooltip_bg)
        .text_color(t.color.tooltip_text)
        .border_color(t.color.tooltip_line)
        .rounded(t.radius.md)
        .text_role(Role::Label, cx)
        .font_features(theme::font_features())
        .build(window, cx)
    }
}

/// The most lines one fact of an element takes.
const FACT_LINES: usize = 4;

#[cfg(test)]
mod tests {
    use super::{fact, heading, selector_parts, tag_end, Part};

    #[test]
    fn a_selector_comes_apart_where_code_colours_it() {
        let text = "section#top > div.mx-auto.grid > svg:nth-of-type(2)";
        let parts: Vec<_> = selector_parts(text).into_iter().map(|(range, part)| (&text[range], part)).collect();
        assert_eq!(
            parts,
            [
                ("section", Part::Tag),
                ("#top", Part::Id),
                (" > ", Part::Joint),
                ("div", Part::Tag),
                (".mx-auto", Part::Class),
                (".grid", Part::Class),
                (" > ", Part::Joint),
                ("svg", Part::Tag),
                (":nth-of-type(2)", Part::State),
            ]
        );
        // What stands in brackets is not a selector of its own.
        let odd = "a[href=\"x.y > z\"] b";
        let whole: String = selector_parts(odd).into_iter().map(|(range, _)| &odd[range]).collect();
        assert_eq!(whole, odd);
        assert_eq!(selector_parts(odd).len(), 4);
        assert!(selector_parts("").is_empty());
    }

    #[test]
    fn the_first_line_names_the_element_once() {
        assert_eq!(heading("<circle>", "<circle>"), "<circle>");
        assert_eq!(heading("<span> How it works", "<span>"), "<span> How it works");
        assert_eq!(heading("<button> Save", "<button>#save"), "<button>#save Save");
        assert_eq!(tag_end("<h2> x"), Some(4));
        assert_eq!(tag_end("a < b > c"), None);
        assert_eq!(tag_end("<>"), None);
        assert_eq!(fact("in: main > form"), Some(("Inside", "main > form")));
        assert_eq!(fact("anything else"), None);
    }
}

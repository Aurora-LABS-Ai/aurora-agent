//! One short run of inline Markdown, for the parts of a reply layout: `code`,
//! **bold**, *italic* and links. Plain words take the colour around them.

use std::ops::Range;

use aurora_theme as theme;
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Code,
    Bold,
    Italic,
    Link,
}

/// The words without their marks, which ranges carry which, and where the
/// links go.
#[allow(clippy::type_complexity)]
fn parse(source: &str) -> (String, Vec<(Range<usize>, Mark)>, Vec<(Range<usize>, String)>) {
    let mut text = String::with_capacity(source.len());
    let mut marks = Vec::new();
    let mut links = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        let found = [("`", Mark::Code), ("**", Mark::Bold), ("__", Mark::Bold), ("*", Mark::Italic)]
            .into_iter()
            .find_map(|(fence, mark)| {
                let inside = rest.strip_prefix(fence)?;
                let end = inside.find(fence)?;
                // A lone star with a space beside it is a star.
                let spaced = mark != Mark::Code
                    && (inside.starts_with(' ') || inside[..end].ends_with(' '));
                (end > 0 && !spaced).then(|| (&inside[..end], &inside[end + fence.len()..], mark))
            });
        if let Some((inner, after, mark)) = found {
            let from = text.len();
            text.push_str(inner);
            marks.push((from..text.len(), mark));
            rest = after;
            continue;
        }
        if let Some((label, url, after)) = rest
            .strip_prefix('[')
            .and_then(|inside| inside.split_once("]("))
            .and_then(|(label, url)| url.split_once(')').map(|(url, after)| (label, url, after)))
        {
            let from = text.len();
            text.push_str(label);
            marks.push((from..text.len(), Mark::Link));
            links.push((from..text.len(), url.to_string()));
            rest = after;
            continue;
        }
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            text.push(c);
        }
        rest = chars.as_str();
    }
    (text, marks, links)
}

/// `source` as a part of a layout in `chat`. A file it names as code opens on a
/// click, as in the reply's own text.
pub(crate) fn inline(chat: &SharedString, source: &str, cx: &mut App) -> AnyElement {
    let (text, marks, mut links) = parse(source);
    for (range, mark) in &marks {
        if *mark == Mark::Code {
            if let Some(file) = crate::file_names::file_of(chat, &text[range.clone()], cx) {
                links.push((range.clone(), file));
            }
        }
    }
    Inline { chat: chat.clone(), text, marks, links }.into_any_element()
}

/// Built where it is laid out, so it takes the colour, size and weight of what
/// holds it: a caption set quiet stays quiet.
#[derive(IntoElement)]
struct Inline {
    chat: SharedString,
    text: String,
    marks: Vec<(Range<usize>, Mark)>,
    links: Vec<(Range<usize>, String)>,
}

impl RenderOnce for Inline {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { chat, text, marks, links } = self;
        let base = window.text_style();
        let t = theme::get(cx);
        let mut runs = Vec::new();
        let mut at = 0;
        for (range, mark) in marks {
            if range.start > at {
                runs.push(base.to_run(range.start - at));
            }
            let mut run = base.to_run(range.len());
            match mark {
                Mark::Code => run.font.family = t.code_font.clone(),
                Mark::Bold => run.font.weight = t.roles.get(theme::Role::Section).weight,
                Mark::Italic => run.font.style = FontStyle::Italic,
                Mark::Link => run.color = t.color.link,
            }
            // A file named as code.
            if links.iter().any(|(link, _)| *link == range) {
                run.color = t.color.link;
            }
            at = range.end;
            runs.push(run);
        }
        if text.len() > at {
            runs.push(base.to_run(text.len() - at));
        }
        let id = SharedString::from(format!("inline:{chat}:{text}"));
        let words = StyledText::new(text).with_runs(runs);
        if links.is_empty() {
            return words.into_any_element();
        }
        let (ranges, hrefs): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        let hrefs: std::rc::Rc<[String]> = hrefs.into();
        let (over, tips) = (ranges.clone(), hrefs.clone());
        let to = chat.clone();
        InteractiveText::new(id, words)
            .on_click(ranges, move |at, window, cx| {
                cx.stop_propagation();
                crate::links::open(&chat, &hrefs[at], window, cx)
            })
            .tooltip(move |at, window, cx| {
                let link = over.iter().position(|range| range.contains(&at))?;
                Some(crate::links::hint(&to, &SharedString::from(tips[link].clone()), window, cx))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{parse, Mark};

    #[test]
    fn marks_come_off_and_say_where_they_were() {
        let (text, marks, links) = parse("Run `a*b` **now**, *soon*, see [the docs](https://x.y) 2 * 3 * 4");
        assert_eq!(text, "Run a*b now, soon, see the docs 2 * 3 * 4");
        let shown: Vec<(&str, Mark)> = marks.iter().map(|(r, m)| (&text[r.clone()], *m)).collect();
        assert_eq!(
            shown,
            [
                ("a*b", Mark::Code),
                ("now", Mark::Bold),
                ("soon", Mark::Italic),
                ("the docs", Mark::Link),
            ]
        );
        assert_eq!(links, [(23..31, "https://x.y".to_string())]);
    }
}

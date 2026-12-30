//! A table in a reply. The Kit draws it (today's "open rows"), but it lets a
//! column shrink to a few letters and clips what does not fit: words broke in
//! the middle and columns at the right were lost. So each table is a text view
//! of its own in a box that knows the least width at which no word breaks. One
//! that fits is drawn exactly as before; a wider one scrolls sideways, by the
//! bar or a sideways wheel. The up and down wheel stays the chat's.

use std::sync::Arc;

use aurora_theme::{self as theme, Role};
use gpui_kit::base::text::{markdown_ast, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView};
use gpui_kit::*;

use aurora_ui::reply_style;

const TABLE: &str = "aurora-table";
/// The Kit's own floor under a column.
const COLUMN_FLOOR: f32 = 64.0;

/// Draws the tables of one reply.
pub(crate) struct Tables {
    pub row: SharedString,
    /// Whose links these are (`links.rs`).
    pub chat: SharedString,
}

/// A run of a cell's words in one face.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    text: String,
    code: bool,
    strong: bool,
}

struct Table {
    source: SharedString,
    /// Rows of cells; the first row is the headings.
    rows: Vec<Vec<Vec<Run>>>,
}

/// The widest a column is on one line, and its longest word.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Column {
    line: f32,
    word: f32,
}

/// The least width at which every word is whole. The Kit gives each column the
/// same share until it has all it needs, so the share must reach the longest
/// word of any column.
fn needed(columns: &[Column], pad: f32) -> f32 {
    let level = columns.iter().fold(COLUMN_FLOOR, |level, c| level.max(c.word));
    columns.iter().map(|c| c.line.max(c.word).min(level) + pad).sum()
}

fn runs(node: &markdown_ast::Node, code: bool, strong: bool, out: &mut Vec<Run>) {
    use markdown_ast::Node;
    let (text, code) = match node {
        Node::Text(text) => (Some(text.value.as_str()), code),
        Node::InlineCode(inline) => (Some(inline.value.as_str()), true),
        Node::InlineMath(math) => (Some(math.value.as_str()), true),
        Node::Html(html) => (Some(html.value.as_str()), code),
        _ => (None, code),
    };
    if let Some(text) = text {
        out.push(Run {
            text: text.to_string(),
            code,
            strong,
        });
    }
    let strong = strong || matches!(node, Node::Strong(_));
    for child in node.children().into_iter().flatten() {
        runs(child, code, strong, out);
    }
}

/// The text cut where the line may break, each piece with whether a break
/// follows it: at a space, after a `/` or `-` before a letter (not before a
/// digit, where the Unicode rule keeps them together), and beside any
/// ideograph. Cutting in fewer places only makes a column wider than it had to
/// be; cutting in more would break a word.
fn pieces(text: &str) -> Vec<(&str, bool)> {
    let ideograph = |c: char| ('\u{2E80}'..='\u{9FFF}').contains(&c);
    let mut out = Vec::new();
    let mut from = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let end = at + c.len_utf8();
        let next = chars.peek().map(|&(_, next)| next);
        if c.is_whitespace() {
            out.push((&text[from..at], true));
            from = end;
        } else if (matches!(c, '/' | '-') && next.is_some_and(char::is_alphabetic))
            || ideograph(c)
            || next.is_some_and(ideograph)
        {
            out.push((&text[from..end], true));
            from = end;
        }
    }
    out.push((&text[from..], false));
    out
}

fn measure(rows: &[Vec<Vec<Run>>], window: &mut Window, cx: &mut App) -> Vec<Column> {
    let t = theme::get(cx);
    let body = t.roles.get(Role::Table).clone();
    let code = t.roles.get(Role::CodeInline).clone();
    // A boxed code word has its box's room too.
    let around_code = if t.settings.inline_code_box {
        f32::from(t.space.s1) * 2.0
    } else {
        0.0
    };
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut columns = vec![Column::default(); count];
    for (row, cells) in rows.iter().enumerate() {
        for (cell, column) in cells.iter().zip(&mut columns) {
            let mut line = 0.0_f32;
            // A word can run across two faces (`a` and then plain letters).
            let mut word = 0.0_f32;
            for run in cell {
                let spec = if run.code { &code } else { &body };
                let mut face = font(spec.font.clone());
                face.weight = if run.strong {
                    t.roles.get(Role::Section).weight
                } else if row == 0 {
                    t.roles.get(Role::Strong).weight
                } else {
                    spec.weight
                };
                let width = |text: &str| {
                    if text.is_empty() {
                        return 0.0;
                    }
                    let style = TextRun {
                        len: text.len(),
                        font: face.clone(),
                        color: black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    f32::from(
                        window
                            .text_system()
                            .layout_line(text, spec.size, &[style], None)
                            .width,
                    )
                };
                let room = if run.code { around_code } else { 0.0 };
                line += width(&run.text) + room;
                for (part, ends) in pieces(&run.text) {
                    word += width(part) + if part.is_empty() { 0.0 } else { room };
                    column.word = column.word.max(word);
                    if ends {
                        word = 0.0;
                    }
                }
            }
            column.line = column.line.max(line);
        }
    }
    // Widths are rounded to device pixels on the way to the screen.
    for column in &mut columns {
        column.line = column.line.ceil() + 1.0;
        column.word = column.word.ceil() + 1.0;
    }
    columns
}

impl MarkdownPlugin for Tables {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        TABLE
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Table(table) = node else {
            return None;
        };
        let source = cx.node_source(node)?;
        let rows = table
            .children
            .iter()
            .map(|row| {
                row.children()
                    .into_iter()
                    .flatten()
                    .map(|cell| {
                        let mut out = Vec::new();
                        runs(cell, false, false, &mut out);
                        out
                    })
                    .collect()
            })
            .collect();
        let data = Table {
            source: source.to_string().into(),
            rows,
        };
        Some(
            MarkdownNode::new(TABLE, data)
                .text(source.to_string())
                .markdown(source.to_string()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(table) = node.data::<Table>() else {
            return div().into_any_element();
        };
        let start = node.source_range().map_or(0, |range| range.start);
        let key = SharedString::from(format!("table:{}:{start}", self.row));
        let kept = window.use_keyed_state(key.clone(), cx, |_, _| {
            (ScrollHandle::default(), None::<(Arc<str>, Vec<Column>)>)
        });
        // Measured again only when the words or the faces change.
        let stamp: Arc<str> = {
            let t = theme::get(cx);
            let spec = t.roles.get(Role::Table);
            format!("{}|{}|{:?}|{}", table.source, spec.font, spec.size, t.settings.inline_code_box)
                .into()
        };
        let (scroll, seen) = kept.read(cx).clone();
        let columns = match seen {
            Some((was, columns)) if was == stamp => columns,
            _ => {
                let columns = measure(&table.rows, window, cx);
                let found = columns.clone();
                kept.update(cx, |kept, _| kept.1 = Some((stamp, found)));
                columns
            }
        };
        let space = theme::get(cx).space;
        // Each cell has its air to the right and a line's width of divider.
        let need = needed(&columns, f32::from(space.s3) + 1.0);
        let style = reply_style(false, window, cx);
        let view = TextView::markdown(key.clone(), table.source.clone())
            .on_link_click({
                let chat = self.chat.clone();
                move |href, _, window, cx| crate::links::open(&chat, href, window, cx)
            })
            .link_tooltip({
                let chat = self.chat.clone();
                move |href, window, cx| crate::links::hint(&chat, href, window, cx)
            })
            .style(style)
            .selectable(true);
        let (wheel, name) = (scroll.clone(), self.row.clone());
        let track = name.clone();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .id(SharedString::from(format!("view:{key}")))
                    .debug_selector(move || format!("table-view-{name}"))
                    .w_full()
                    // Not `overflow_x_scroll`: that turns the plain wheel into a
                    // sideways one and takes it from the chat.
                    .overflow_hidden()
                    .track_scroll(&scroll)
                    .on_scroll(move |event, window, cx| {
                        let by = event.delta.pixel_delta(window.line_height());
                        let more = wheel.max_offset().x;
                        if by.x.abs() <= by.y.abs() || more <= px(0.) {
                            return;
                        }
                        let at = wheel.offset();
                        let to = (at.x + by.x).clamp(-more, px(0.));
                        if to != at.x {
                            wheel.set_offset(point(to, at.y));
                            cx.stop_propagation();
                            window.refresh();
                        }
                    })
                    .child(
                        div()
                            .debug_selector(move || format!("table-track-{track}"))
                            .w_full()
                            .min_w(px(need))
                            .child(view),
                    ),
            )
            .child(aurora_ui::scroll_bars(SharedString::from(format!("bar:{key}")), &scroll))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{needed, pieces, Column};

    #[test]
    fn a_path_breaks_after_its_slashes_and_nowhere_inside_a_name() {
        let cut: Vec<&str> = pieces("src/work-log/pin.ts a/1").iter().map(|p| p.0).collect();
        assert_eq!(cut, ["src/", "work-", "log/", "pin.ts", "a/1"]);
    }

    fn column(line: f32, word: f32) -> Column {
        Column { line, word }
    }

    #[test]
    fn the_width_asked_for_leaves_every_longest_word_whole() {
        // Short columns ask only for their words.
        assert_eq!(needed(&[column(80., 80.), column(90., 90.)], 10.), 190.);
        // A long sentence may wrap, down to the longest word of the table.
        assert_eq!(needed(&[column(900., 100.), column(200., 200.)], 0.), 400.);
    }
}

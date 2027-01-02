//! The drawing: the file's name with its counts, then numbered lines, added and
//! removed ones on a tinted row. Long lines wrap; text is selectable.

use std::ops::Range;
use std::rc::Rc;

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::base::{SelectableText, TextSelection};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::near::{Near, Piece};
use super::{FileDiff, Kind, Line, Spans, Token};

/// `DiffView::new("review", diff.clone())`
#[derive(IntoElement)]
pub struct DiffView {
    id: SharedString,
    file: Rc<FileDiff>,
    title: bool,
    /// The first line drawn.
    from: usize,
    limit: usize,
    near: Option<Near>,
}

impl DiffView {
    /// `id` makes the selectable lines unique among the diffs on screen.
    pub fn new(id: impl Into<SharedString>, file: Rc<FileDiff>) -> Self {
        Self {
            id: id.into(),
            file,
            title: true,
            from: 0,
            limit: usize::MAX,
            near: None,
        }
    }

    /// Leave out the file name and counts, where the caller shows them.
    pub fn untitled(mut self) -> Self {
        self.title = false;
        self
    }

    /// Draw at most this many lines and say how many are left.
    pub fn limit(mut self, lines: usize) -> Self {
        self.limit = lines;
        self
    }

    /// Draw these lines, and of them only what is near the view.
    pub(crate) fn part(mut self, lines: Range<usize>, near: Near) -> Self {
        self.from = lines.start;
        self.limit = lines.len();
        self.near = Some(near);
        self
    }
}

impl RenderOnce for DiffView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // A line that is not made cannot be copied: selected words keep all.
        let near = self.near.filter(|_| !TextSelection::has_selection(window, cx));
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let file = &self.file;
        let above = self.from.min(file.rows.len());
        let part = above..file.rows.len().min(above.saturating_add(self.limit));
        let below = file.rows.len() - part.end;
        let title = self.title.then(|| {
            div()
                .flex()
                .gap(space.s2)
                .child(
                    crate::work_log::file_mark::file_line(&file.path, cx)
                        .flex_1()
                        .text_color(color.text),
                )
                // In the row's own order, and never "−0".
                .children((file.added > 0).then(|| {
                    div().flex_none().text_color(color.added).child(format!("+{}", file.added))
                }))
                .children((file.removed > 0).then(|| {
                    div().flex_none().text_color(color.removed).child(format!("−{}", file.removed))
                }))
        });
        let id = self.id;
        let pieces = match &near {
            Some(near) => near.pieces(part),
            None => part.map(Piece::Row).collect(),
        };
        let drawn = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Row(number) => Some(*number),
                Piece::Room(_) => None,
            })
            .collect();
        let rows = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .children(pieces.into_iter().map(|piece| match piece {
                Piece::Row(number) => line(&file.rows[number], file.colors.get(number), &id, number, cx),
                Piece::Room(height) => div().flex_none().h(px(height)).into_any_element(),
            }))
            .map(|this| match near {
                Some(near) => this.on_children_prepainted(near.listen(drawn)),
                None => this,
            });
        let t = theme::get(cx);
        let note = |text: String, cx: &App| {
            div()
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child(text)
        };
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_role(Role::Quiet, cx)
            .font_family(t.code_font.clone())
            .line_height(relative(theme::LINE_BODY))
            .text_color(t.color.text_muted)
            .children(title)
            .when(above > 0, |this| this.child(note(format!("{above} earlier lines hidden"), cx)))
            .child(rows)
            .when(file.rows.is_empty(), |this| this.child(note("No content changes".into(), cx)))
            .when(below > 0, |this| this.child(note(format!("{below} more lines"), cx)))
    }
}

fn line(
    row: &Line,
    colors: Option<&Spans>,
    id: &SharedString,
    number: usize,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let (color, space) = (t.color, t.space);
    if row.kind == Kind::Gap {
        return div()
            .px(space.s2)
            .text_role(Role::Label, cx)
            .text_color(color.text_subtle)
            .child(row.text.clone())
            .into_any_element();
    }
    let (sign, fill) = match row.kind {
        Kind::Added => ("+", Some(color.added_surface)),
        Kind::Removed => ("−", Some(color.removed_surface)),
        _ => (" ", None),
    };
    let gutter = |n: Option<usize>| {
        div()
            .flex_none()
            .w(space.s6 + space.s2)
            .flex()
            .justify_end()
            .text_color(color.text_subtle)
            .child(n.map(|n| n.to_string()).unwrap_or_default())
    };
    let syntax = theme::syntax_colors(t.appearance);
    let paint = |token: Token| {
        let found = match token {
            Token::Keyword => syntax.keyword,
            Token::Str => syntax.string,
            Token::Comment => syntax.comment,
            Token::Number => syntax.number,
            Token::Function => syntax.function,
            Token::Type => syntax.type_name,
            Token::Constant => syntax.constant,
            Token::Operator => syntax.operator,
            Token::Tag => syntax.tag,
            Token::Attribute => syntax.attribute,
        };
        theme::color_of(found)
    };
    let highlights: Vec<_> = colors
        .into_iter()
        .flatten()
        .filter(|(range, _)| row.text.get(range.clone()).is_some())
        .map(|(range, token)| {
            let style = HighlightStyle {
                color: Some(paint(*token)),
                ..Default::default()
            };
            (range.clone(), style)
        })
        .collect();
    let words = SelectableText::new(
        SharedString::from(format!("diff-{id}-{number}")),
        row.text.clone(),
    )
    .highlights(highlights)
    .selection_color(color.selection);
    div()
        .w_full()
        .flex()
        .gap(space.s2)
        .when_some(fill, |this, fill| this.bg(fill))
        .child(gutter(row.old))
        .child(gutter(row.new))
        .child(div().flex_none().w(space.s2).child(sign))
        .child(div().flex_1().min_w_0().text_color(color.text).child(words))
        .into_any_element()
}

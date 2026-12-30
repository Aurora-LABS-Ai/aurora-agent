//! The same rows as [`DiffView`](super::DiffView), side by side: the old file on
//! the left, the new one on the right. A run of removed lines sits beside the
//! run of added lines that replaced it; the shorter side is left empty.

use std::rc::Rc;

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::base::SelectableText;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{FileDiff, Kind, Line, Spans, Token};

/// `SplitDiff::new("review", diff.clone())`
#[derive(IntoElement)]
pub struct SplitDiff {
    id: SharedString,
    file: Rc<FileDiff>,
    limit: usize,
}

impl SplitDiff {
    /// `id` makes the selectable lines unique among the diffs on screen.
    pub fn new(id: impl Into<SharedString>, file: Rc<FileDiff>) -> Self {
        Self {
            id: id.into(),
            file,
            limit: usize::MAX,
        }
    }

    /// Draw at most this many rows of the file and say how many are left.
    pub fn limit(mut self, lines: usize) -> Self {
        self.limit = lines;
        self
    }
}

/// One drawn row: indexes into the file's rows, old side and new side.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pair {
    /// A fold, across both sides.
    Gap(usize),
    Sides(Option<usize>, Option<usize>),
}

pub(crate) fn pairs(rows: &[Line]) -> Vec<Pair> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < rows.len() {
        match rows[at].kind {
            Kind::Gap => {
                out.push(Pair::Gap(at));
                at += 1;
            }
            Kind::Same => {
                out.push(Pair::Sides(Some(at), Some(at)));
                at += 1;
            }
            Kind::Removed | Kind::Added => {
                let run = |from: usize, kind: Kind| {
                    from + rows[from..].iter().take_while(|r| r.kind == kind).count()
                };
                let removed = run(at, Kind::Removed);
                let added = run(removed, Kind::Added);
                for n in 0..(removed - at).max(added - removed) {
                    out.push(Pair::Sides(
                        (at + n < removed).then_some(at + n),
                        (removed + n < added).then_some(removed + n),
                    ));
                }
                at = added;
            }
        }
    }
    out
}

impl RenderOnce for SplitDiff {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let file = &self.file;
        let shown = file.rows.len().min(self.limit);
        let id = &self.id;
        let t = theme::get(cx);
        let rows: Vec<AnyElement> = pairs(&file.rows[..shown])
            .into_iter()
            .map(|pair| match pair {
                Pair::Gap(n) => div()
                    .px(t.space.s2)
                    .text_role(Role::Label, cx)
                    .text_color(t.color.text_subtle)
                    .child(file.rows[n].text.clone())
                    .into_any_element(),
                Pair::Sides(old, new) => div()
                    .flex()
                    .w_full()
                    .gap(t.space.s1)
                    .child(side(file, old, true, id, cx))
                    .child(side(file, new, false, id, cx))
                    .into_any_element(),
            })
            .collect();
        let note = |text: String, cx: &App| {
            div()
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child(text)
        };
        div()
            .debug_selector(|| "diff-split".into())
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_role(Role::Quiet, cx)
            .font_family(t.code_font.clone())
            .line_height(relative(theme::LINE_BODY))
            .text_color(t.color.text_muted)
            .children(rows)
            .when(file.rows.is_empty(), |this| {
                this.child(note("No content changes".into(), cx))
            })
            .when(shown < file.rows.len(), |this| {
                this.child(note(format!("{} more lines", file.rows.len() - shown), cx))
            })
    }
}

fn paint(token: Token, syntax: &theme::SyntaxColors) -> Hsla {
    theme::color_of(match token {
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
    })
}

/// One half of a row. Empty where the other side has no partner.
fn side(file: &FileDiff, row: Option<usize>, old: bool, id: &SharedString, cx: &App) -> Div {
    let t = theme::get(cx);
    let half = div().flex().flex_1().min_w_0().gap(t.space.s2);
    let Some(n) = row else {
        return half;
    };
    let line = &file.rows[n];
    let (sign, fill) = match line.kind {
        Kind::Added => ("+", Some(t.color.added_surface)),
        Kind::Removed => ("−", Some(t.color.removed_surface)),
        _ => (" ", None),
    };
    let syntax = theme::syntax_colors(t.appearance);
    let highlights: Vec<_> = file
        .colors
        .get(n)
        .into_iter()
        .flat_map(|spans: &Spans| spans.iter())
        .filter(|(range, _)| line.text.get(range.clone()).is_some())
        .map(|(range, token)| {
            let style = HighlightStyle {
                color: Some(paint(*token, &syntax)),
                ..Default::default()
            };
            (range.clone(), style)
        })
        .collect();
    let number = if old { line.old } else { line.new };
    let words = SelectableText::new(
        SharedString::from(format!("split-{id}-{}-{n}", if old { "old" } else { "new" })),
        line.text.clone(),
    )
    .highlights(highlights)
    .selection_color(t.color.selection);
    half.when_some(fill, |this, fill| this.bg(fill))
        .child(
            div()
                .flex_none()
                .w(t.space.s6 + t.space.s2)
                .flex()
                .justify_end()
                .text_color(t.color.text_subtle)
                .child(number.map(|n| n.to_string()).unwrap_or_default()),
        )
        .child(div().flex_none().w(t.space.s2).child(sign))
        .child(div().flex_1().min_w_0().text_color(t.color.text).child(words))
}

#[cfg(test)]
mod tests {
    use super::{pairs, Pair};
    use crate::diff::lines_of;

    #[test]
    fn removed_runs_sit_beside_what_replaced_them() {
        let (rows, ..) = lines_of("a\nb\nc\nd\n", "a\nB\nd\ne\n");
        assert_eq!(
            pairs(&rows),
            [
                Pair::Sides(Some(0), Some(0)),
                // b and c went, B came.
                Pair::Sides(Some(1), Some(3)),
                Pair::Sides(Some(2), None),
                Pair::Sides(Some(4), Some(4)),
                Pair::Sides(None, Some(5)),
            ]
        );
    }
}

//! How a Markdown table looks, in replies and in documents: "open rows", a
//! strong line over and under the column names, a line under each row, no frame
//! and nothing between columns.

use aurora_theme::{self as theme, Role, TextRole};
use gpui_kit::base::text::TextViewStyle;
use gpui_kit::*;

/// `ui::open_tables(TextViewStyle::default()..., cx)`
pub fn open_tables(style: TextViewStyle, cx: &App) -> TextViewStyle {
    let t = theme::get(cx);
    let (color, space, radius) = (t.color, t.space, t.radius);
    let table = StyleRefinement::default()
        .bg(color.transparent)
        .border_0()
        .border_t_1()
        .border_color(color.border_strong)
        .rounded(radius.none);
    let head = StyleRefinement::default()
        .bg(color.transparent)
        .text_color(color.text_muted)
        // As large as the rows under it.
        .text_role(Role::Table, cx)
        .font_weight(t.roles.get(Role::Strong).weight)
        .border_color(color.border_strong);
    let cell = StyleRefinement::default()
        .pl(px(0.))
        .pr(space.s3)
        .py(space.s2h)
        .line_height(relative(theme::LINE_TABLE))
        .border_color(color.transparent);
    style
        .with_table(table)
        .with_table_head(head)
        .with_table_cell(cell)
}

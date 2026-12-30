//! The look of a reply's Markdown (headings, inline code, the open-rows table),
//! used by replies and by documents, so a document reads like a reply.

use aurora_theme::{self as theme, TextRole as _};
use gpui_kit::base::text::TextViewStyle;
use gpui_kit::*;

/// The block kind of a fenced code block drawn by the caller's own plugin.
pub const CODE_BLOCK: &str = "aurora-code";

fn rems_of(pixels: f32, window: &Window) -> Rems {
    rems(pixels / f32::from(window.rem_size()))
}

/// The style of a reply. `starts_with_heading` leaves the Kit's own heading
/// gaps in place, so a reply that opens with a heading has no space above it.
pub fn reply_style(starts_with_heading: bool, window: &Window, cx: &App) -> TextViewStyle {
    let t = theme::get(cx);
    let color = t.color;
    let (space, radius) = (t.space, t.radius);
    let code = t.roles.get(theme::Role::CodeInline).clone();

    // Font, size, weight and line of each level come from the one table.
    let levels = [
        theme::Role::ReplyHead1,
        theme::Role::ReplyHead2,
        theme::Role::ReplyHead3,
        theme::Role::ReplyHead4,
    ]
    .map(|role| StyleRefinement::default().text_role(role, cx));
    let heading = move |level: u8| {
        let style = levels[usize::from(level.clamp(1, 4)) - 1].clone();
        if starts_with_heading {
            style
        } else {
            // Room above and below, less the gap the block before left.
            style.pt(space.s3).pb(space.s2)
        }
    };


    let boxed = t.settings.inline_code_box;
    let inline_code = if boxed {
        StyleRefinement::default()
            .font_family(code.font.clone())
            .text_size(code.size)
            .bg(color.quiet)
            .rounded(radius.sm)
            .px(space.s1)
            .py(space.half)
    } else {
        StyleRefinement::default()
            .font_family(code.font.clone())
            .text_size(code.size)
            .text_color(color.inline_code_text)
            .bg(color.transparent)
            // No box, no room around it: it starts where a word would.
            .px(px(0.))
            .py(px(0.))
    };
    let code_fill = if boxed { color.quiet } else { color.transparent };

    let style = TextViewStyle::default()
        .with_foreground(color.text)
        .with_muted_foreground(color.text_muted)
        .with_link(color.link)
        .with_selection(color.selection)
        .with_code_background(color.code_surface)
        .with_border(color.border)
        .with_paragraph_gap(rems_of(f32::from(space.s2h), window))
        .with_heading(heading)
        .with_strong(HighlightStyle {
            color: Some(color.text),
            font_weight: Some(t.roles.get(theme::Role::Section).weight),
            ..Default::default()
        })
        .with_inline_code(HighlightStyle {
            background_color: Some(code_fill),
            ..Default::default()
        })
        .with_inline_code_style(inline_code)
        .with_blockquote_style(StyleRefinement::default().border_color(color.border_strong))
        .with_block_style(CODE_BLOCK, StyleRefinement::default().pb(space.s3))
        .with_dark(t.appearance.is_dark());
    crate::open_tables(style, cx)
}

//! The list above the box: groups of rows, the keys it answers to.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::{
    div, relative, Context, FontWeight, HighlightStyle, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, ScrollHandle, StatefulInteractiveElement as _, Styled as _, StyledText,
};

use crate::Composer;

/// One row, whatever it stands for.
pub struct Item {
    /// The row's mark, unless it is a file or folder.
    pub icon: ui::Name,
    /// The project path of a file or folder row (and whether a folder): drawn
    /// with the person's file icons.
    pub path: Option<(String, bool)>,
    pub name: String,
    /// Character places of the name that matched, drawn heavier.
    pub matches: Vec<usize>,
    /// What kind of thing it is ("Project Skill"); none for a file.
    pub source: Option<&'static str>,
    pub detail: String,
    /// The detail is a path.
    pub code: bool,
}

pub struct Section {
    pub label: &'static str,
    pub rows: Vec<Item>,
}

/// The place of row `selected` among the list's children, labels counted.
pub fn child_of(sizes: impl Iterator<Item = usize>, selected: usize) -> usize {
    let (mut child, mut left) = (0, selected);
    for size in sizes {
        if left < size {
            return child + 1 + left;
        }
        left -= size;
        child += size + 1;
    }
    0
}

pub fn render(
    sections: Vec<Section>,
    selected: usize,
    empty_text: String,
    scroll: &ScrollHandle,
    tallest: Pixels,
    cx: &mut Context<Composer>,
) -> impl IntoElement {
    let t = theme::get(cx);
    let (color, space, radius) = (t.color, t.space, t.radius);
    let strong_weight = t.roles.get(Role::Section).weight;
    let shadow = t.shadow.menu.clone();
    let count: usize = sections.iter().map(|s| s.rows.len()).sum();
    let code_font = theme::get(cx).code_font.clone();

    let mut list = div()
        .id("composer-menu-list")
        .flex()
        .flex_col()
        .max_h(tallest)
        .overflow_y_scroll()
        .track_scroll(scroll)
        .p(space.s1);
    let mut index = 0;
    for section in sections {
        list = list.child(
            div()
                .px(space.s2)
                .pt(space.s2)
                .pb(space.s1)
                .text_role(Role::Label, cx)
                .text_color(color.text_subtle)
                .child(section.label),
        );
        for row in section.rows {
            let at = index;
            index += 1;
            // A long name is cut with "…"; pointing at the row says it whole.
            let whole = match row.source {
                Some(source) => format!("{} · {source}", row.name),
                None => row.name.clone(),
            };
            let marks = highlights(&row.name, &row.matches, strong_weight);
            let name = StyledText::new(row.name).with_highlights(marks);
            list = list.child(
                div()
                    .id(("composer-menu-row", at))
                    .debug_selector(move || format!("menu-row-{at}"))
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .px(space.s2)
                    .py(space.s1h)
                    .rounded(radius.sm)
                    .cursor_pointer()
                    .bg(if at == selected { color.hover } else { color.transparent })
                    // Movement, not mere entry: scrolling under a resting
                    // pointer must not take the highlight from the keys.
                    .on_mouse_move(cx.listener(move |this, _, _, cx| this.highlight(at, cx)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            // The box keeps the keyboard.
                            cx.stop_propagation();
                            window.prevent_default();
                            this.pick_row(at, window, cx);
                        }),
                    )
                    .tooltip(ui::tooltip(whole))
                    .child(match row.path {
                        Some((path, folder)) => div()
                            .debug_selector(move || format!("menu-file-{at}"))
                            .flex_none()
                            .child(if folder { ui::folder_icon(path, false) } else { ui::file_icon(path) }.size(theme::icon::LG))
                            .into_any_element(),
                        None => ui::icon(row.icon).size(theme::icon::LG).into_any_element(),
                    })
                    .child(div().min_w_0().max_w(relative(0.6)).truncate().text_role(Role::Name, cx).child(name))
                    .children(row.source.map(|source| {
                        div().flex_none().text_role(Role::Quiet, cx).text_color(color.text_muted).child(source)
                    }))
                    .child({
                        let detail = div()
                            .flex_1()
                            .min_w_0()
                            // The end tells two apart.
                            .truncate()
                            .text_role(Role::Quiet, cx)
                            .text_color(color.text_subtle)
                            .child(row.detail);
                        if row.code {
                            detail.font_family(code_font.clone())
                        } else {
                            detail
                        }
                    }),
            );
        }
    }

    let empty = (count == 0).then(|| {
        div()
            .px(space.s2)
            .py(space.s2)
            .text_role(Role::Help, cx)
            .text_color(color.text_subtle)
            .child(empty_text)
    });

    let foot = div()
        .flex()
        .gap(space.s3)
        .px(space.s3)
        .py(space.s1h)
        .border_t(theme::stroke::HAIRLINE)
        .border_color(color.border)
        .text_role(Role::Quiet, cx)
        .text_color(color.text_subtle)
        .child("↑↓ move")
        .child("↵ add")
        .child("esc close")
        .child(div().flex_1())
        .child(if count == 1 { "1 match".to_string() } else { format!("{count} matches") });

    div()
        .id("composer-menu")
        .debug_selector(|| "composer-menu".into())
        .occlude()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(radius.md)
        .border(theme::stroke::HAIRLINE)
        .border_color(color.outline_strong)
        .bg(color.popover)
        .text_color(color.text)
        .shadow(shadow)
        // Beside the list, not in it: the keys scroll to a row by its place
        // among the list's children.
        .child(div().relative().child(list).child(ui::scroll_bars("composer-menu-bar", scroll)))
        .children(empty)
        .child(foot)
}

/// The matched characters of a name, as byte ranges drawn heavier.
fn highlights(
    name: &str,
    matches: &[usize],
    weight: FontWeight,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    name.char_indices()
        .enumerate()
        .filter(|(n, _)| matches.contains(n))
        .map(|(_, (at, c))| {
            let style = HighlightStyle { font_weight: Some(weight), ..HighlightStyle::default() };
            (at..at + c.len_utf8(), style)
        })
        .collect()
}

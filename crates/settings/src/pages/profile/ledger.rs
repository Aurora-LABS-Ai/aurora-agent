//! "Where it goes": one card, four lists, sortable by any figure, filterable,
//! with a row opening in place.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::base::Button;
use gpui_kit::*;

use super::data::UsageStats;
use super::rows::{self, Row};
use super::Profile;
use crate::block::{setting, Block};

/// How many rows a list shows before "Show all".
const PAGE: usize = 10;
const LISTS: [(&str, &str); 4] = [
    ("models", "Models"),
    ("providers", "Providers"),
    ("projects", "Projects"),
    ("tools", "Tool calls"),
];

/// How wide one column of figures is when there is room; they give way
/// before the name does.
fn column_width() -> Pixels {
    theme::MENU_WIDTH * 0.3
}

/// What a row's name keeps in a narrow window.
fn name_width() -> Pixels {
    theme::MENU_WIDTH * 0.65
}

impl Profile {
    /// `(id, name)` of the providers still set up.
    pub(super) fn provider_names(&self, cx: &App) -> Vec<(String, String)> {
        self.store
            .read(cx)
            .providers()
            .iter()
            .map(|p| {
                let name = p.name.trim();
                let name = if name.is_empty() { &p.id } else { name };
                (p.id.clone(), name.to_string())
            })
            .collect()
    }

    fn rows_of(&self, stats: &UsageStats, cx: &App) -> Vec<Row> {
        let providers = self.provider_names(cx);
        let store = self.store.read(cx);
        let label = |key: &str| {
            store
                .models()
                .iter()
                .find(|m| m.model_key == key && m.label.is_some())
                .map(|m| m.display_label())
                .unwrap_or_else(|| aurora_models::names::model_display_name(key))
        };
        match self.list {
            "providers" => rows::provider_rows(&stats.requests_by_provider, &providers, label).0,
            "projects" => rows::project_rows(&stats.projects),
            "tools" => rows::tool_rows(&stats.top_tools),
            _ => rows::model_rows(&stats.models, label, &providers),
        }
    }

    /// Choosing the sorted column turns it around.
    fn sort_by(&mut self, column: usize, sorted: usize, cx: &mut Context<Self>) {
        let ascending = column == sorted && !self.sort.is_some_and(|(_, up)| up);
        self.sort = Some((column, ascending));
        cx.notify();
    }

    pub(super) fn lists_block(&self, stats: &UsageStats, cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let page = cx.entity();
        let needle = self.filter.read(cx).value().trim().to_lowercase();
        let priced = stats.models.iter().any(|m| m.priced_requests > 0);
        let (columns, start) = rows::columns(self.list, priced);
        let (column, ascending) = self
            .sort
            .filter(|(c, _)| *c < columns.len())
            .unwrap_or((start, false));
        let mut all = self.rows_of(stats, cx);
        rows::sort(&mut all, column, ascending);
        let value = |r: &Row| r.cells.get(column).map_or(0, |c| c.value);
        let max = all.iter().map(value).max().unwrap_or(0).max(1);
        let matches: Vec<&Row> = all
            .iter()
            .filter(|r| {
                format!("{} {} {}", r.name, r.note, r.lines.join(" "))
                    .to_lowercase()
                    .contains(&needle)
            })
            .collect();
        // A filter searches the whole list; the cap is only for browsing.
        let shown = if self.all || !needle.is_empty() {
            matches.len()
        } else {
            matches.len().min(PAGE)
        };

        let pick = ui::segmented("profile-list", "List", LISTS, self.list).on_change({
            let page = page.clone();
            move |v, _, cx| {
                page.update(cx, |this, cx| {
                    this.list = LISTS
                        .iter()
                        .map(|(k, _)| *k)
                        .find(|k| *k == v.as_ref())
                        .unwrap_or("models");
                    this.all = false;
                    this.sort = None;
                    this.open = None;
                    cx.notify();
                });
            }
        });
        let head = div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap(t.space.s2)
            .px(t.space.s4)
            .py(t.space.s3)
            .child(pick)
            .child(ui::search(&self.filter).width(theme::MENU_WIDTH));
        let mut block = Block::new("Where it goes")
            .line("models providers projects tool calls most used list filter", head);
        if shown == 0 {
            let words = if needle.is_empty() {
                "Nothing recorded yet.".to_string()
            } else {
                format!("Nothing matches “{needle}”.")
            };
            return block.row(setting(words), cx);
        }

        let heads = columns.iter().enumerate().map(|(at, label)| {
            let on = at == column;
            let arrow = match (on, ascending) {
                (false, _) => "",
                (true, false) => " ↓",
                (true, true) => " ↑",
            };
            Button::new(("sort", at))
                .accessibility_label(format!("Sort by {label}"))
                .flex()
                .flex_shrink(1.0)
                .min_w_0()
                .justify_end()
                .whitespace_nowrap()
                .w(column_width())
                .py(t.space.s1)
                .rounded(t.radius.xxs)
                .border(theme::stroke::HAIRLINE)
                .border_color(t.color.transparent)
                .text_role(Role::Label, cx)
                .text_color(if on { t.color.text } else { t.color.text_subtle })
                .cursor_pointer()
                .hover(|s| s.text_color(t.color.text))
                .focus_visible(|s| s.border_color(t.color.focus))
                .on_click(cx.listener(move |this, _, _, cx| this.sort_by(at, column, cx)))
                .child(format!("{label}{arrow}"))
        });
        let heads = div()
            .flex()
            .gap(t.space.s2)
            .px(t.space.s4)
            .py(t.space.s1)
            .child(div().flex_1().min_w(name_width()))
            .children(heads);
        block = block.line("sort columns", heads);

        for (at, row) in matches.iter().take(shown).enumerate() {
            let opens = row.opens();
            let open = opens && self.open.as_deref() == Some(row.id.as_str());
            let name = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(name_width())
                .overflow_hidden()
                .gap(t.space.s1)
                .child(
                    div()
                        .flex()
                        .gap(t.space.s2)
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_role(Role::Strong, cx)
                                .child(row.name.clone()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_role(Role::Quiet, cx)
                                .text_color(t.color.text_subtle)
                                .child(row.note.clone()),
                        ),
                )
                .child(ui::progress(
                    ("bar", at),
                    row.name.clone(),
                    value(row) as f32 / max as f32,
                    cx,
                ));
            let cells = row.cells.iter().map(|c| {
                div()
                    .flex()
                    .flex_shrink(1.0)
                    .min_w_0()
                    .justify_end()
                    .whitespace_nowrap()
                    .w(column_width())
                    .text_role(Role::Name, cx)
                    .text_color(t.color.text_muted)
                    .child(c.text.clone())
            });
            let mut line = div().flex().flex_col().w_full();
            let face = div()
                .flex()
                .items_center()
                .gap(t.space.s2)
                .w_full()
                .px(t.space.s4)
                .py(t.space.s2)
                .child(name)
                .children(cells);
            if opens {
                let id = row.id.clone();
                line = line.child(
                    Button::new(("usage-row", at))
                        .accessibility_label(row.name.clone())
                        .flex()
                        .w_full()
                        .text_role(Role::Name, cx)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.color.hover))
                        .focus_visible(|s| s.bg(t.color.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open = (this.open.as_deref() != Some(id.as_str()))
                                .then(|| id.clone());
                            cx.notify();
                        }))
                        .child(face),
                );
            } else {
                line = line.child(face);
            }
            if open {
                let quiet = |text: String| {
                    div()
                        .text_role(Role::Help, cx)
                        .text_color(t.color.text_subtle)
                        .child(text)
                };
                line = line.child(
                    div()
                        .id("usage-detail")
                        .flex()
                        .flex_col()
                        .gap(t.space.s1)
                        .px(t.space.s6)
                        .py(t.space.s2)
                        .bg(t.color.quiet)
                        .children(row.facts.iter().map(|(label, value)| {
                            div()
                                .flex()
                                .justify_between()
                                .gap(t.space.s3)
                                .child(quiet((*label).to_string()))
                                .child(div().text_role(Role::Name, cx).child(value.clone()))
                        }))
                        .children(row.lines.iter().cloned().map(quiet)),
                );
            }
            block = block.line(format!("{} {}", row.name, row.note), line);
        }
        if needle.is_empty() && matches.len() > PAGE {
            let words = if self.all {
                format!("Show the first {PAGE}")
            } else {
                format!("Show all {}", matches.len())
            };
            let more = ui::button("profile-all", words, ui::ButtonKind::Ghost, cx).on_click(
                move |_, _, cx| {
                    page.update(cx, |this, cx| {
                        this.all = !this.all;
                        cx.notify();
                    });
                },
            );
            block = block.line("show all", div().px(t.space.s2).py(t.space.s1).child(more));
        }
        block
    }
}

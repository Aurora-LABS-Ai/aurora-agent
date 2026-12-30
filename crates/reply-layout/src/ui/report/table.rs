//! A report's table: search, sort, pages, totals and one row's details. Open
//! rows as in a reply: a line over and under the names, one under each row.

use std::cmp::Ordering;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use super::filters::search_box;
use super::{text_line, Draw};
use crate::report::{aggregate, format_value, Column, Row, Table};

fn compare(a: &Value, b: &Value) -> Ordering {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        _ => {
            let text = |v: &Value| match v {
                Value::String(s) => s.to_lowercase(),
                other => other.to_string(),
            };
            text(a).cmp(&text(b))
        }
    }
}

fn numbers(rows: &[&Row], column: &Column) -> bool {
    let mut present = rows
        .iter()
        .filter_map(|r| r.get(&column.key))
        .filter(|v| !v.is_null())
        .peekable();
    present.peek().is_some() && present.all(Value::is_number)
}

/// The rows the search keeps, in the chosen order. Missing values go last.
pub(super) fn arranged<'a>(
    rows: &[&'a Row],
    table: &Table,
    query: &str,
    sort: Option<(usize, bool)>,
) -> Vec<&'a Row> {
    let query = query.to_lowercase();
    let mut kept: Vec<&Row> = rows
        .iter()
        .copied()
        .filter(|row| {
            query.is_empty()
                || table.columns.iter().any(|c| {
                    row.get(&c.key).is_some_and(|v| {
                        !v.is_null()
                            && format_value(Some(v), &c.format)
                                .to_lowercase()
                                .contains(&query)
                    })
                })
        })
        .collect();
    if let Some((column, descending)) = sort.filter(|(c, _)| *c < table.columns.len()) {
        let key = &table.columns[column].key;
        kept.sort_by(|a, b| {
            let cell = |r: &'a Row| r.get(key).filter(|v| !v.is_null());
            match (cell(a), cell(b)) {
                (Some(a), Some(b)) if descending => compare(b, a),
                (Some(a), Some(b)) => compare(a, b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        });
    }
    kept
}

fn cell(number: bool, words: impl Into<SharedString>) -> Div {
    let cell = div().flex_1().min_w_0().overflow_hidden().child(words.into());
    if number {
        cell.text_right()
    } else {
        cell
    }
}

pub(super) fn table(
    draw: &Draw,
    at: &str,
    spec: &Table,
    rows: &[&Row],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let key = format!("table-{at}");
    let search = spec.searchable.then(|| {
        let owned = key.clone();
        search_box(draw, &key, "Search rows", window, cx, move |draw, text, cx| {
            let owned = owned.clone();
            draw.change(cx, |state| {
                state.report.page.remove(&owned);
                state.report.query.insert(owned, text);
            });
        })
    });
    let (query, sort, page, inspected, totals_off) = {
        let state = &draw.state.read(cx).report;
        (
            state.query.get(&key).cloned().unwrap_or_default(),
            state.sort.get(&key).copied(),
            state.page.get(&key).copied().unwrap_or(0),
            state.inspected.get(&key).copied(),
            state.totals_off.contains(&key),
        )
    };
    let kept = arranged(rows, spec, &query, sort);
    let size = spec.page_size;
    let pages = kept.len().div_ceil(size).max(1);
    let page = page.min(pages - 1);
    let number: Vec<bool> = spec.columns.iter().map(|c| numbers(rows, c)).collect();
    let inspect = !spec.details.is_empty();
    let has_totals = spec.columns.iter().any(|c| c.total.is_some());
    let t = theme::get(cx).clone();

    let line = |d: Div| {
        d.flex()
            .w_full()
            .items_center()
            .gap(t.space.s3)
            .py(t.space.s2)
            .border_b_1()
            .border_color(t.color.border_subtle)
    };
    // Holds "Inspect" and its side pads; a width from the spacing scale would
    // shrink on "compact" while the word does not.
    let narrow_button = theme::MENU_WIDTH * 0.4;
    let names = line(div())
        .border_t_1()
        .border_color(t.color.border_strong)
        .text_role(Role::Name, cx)
        .font_weight(t.roles.get(Role::Section).weight)
        .text_color(t.color.text_subtle)
        .children(spec.columns.iter().enumerate().map(|(i, c)| {
            let arrow = match sort {
                Some((column, down)) if column == i => {
                    if down {
                        " ↓"
                    } else {
                        " ↑"
                    }
                }
                _ => "",
            };
            let (held, owned) = (draw.clone(), key.clone());
            let id = SharedString::from(format!("{key}-sort-{i}"));
            let selector = id.to_string();
            cell(number[i], format!("{}{arrow}", c.label))
                .id(id)
                .debug_selector(move || selector.clone())
                .cursor_pointer()
                .hover(|s| s.text_color(t.color.text))
                .on_click(move |_, _, cx| {
                    let owned = owned.clone();
                    held.change(cx, |state| {
                        let down = matches!(state.report.sort.get(&owned), Some((c, false)) if *c == i);
                        state.report.page.remove(&owned);
                        state.report.sort.insert(owned, (i, down));
                    });
                })
        }))
        .when(inspect, |d| d.child(div().flex_none().w(narrow_button)));

    let body = kept
        .iter()
        .skip(page * size)
        .take(size)
        .enumerate()
        .map(|(n, row)| {
            // A row is remembered by its place among the rows given.
            let place = rows.iter().position(|r| std::ptr::eq(*r, *row)).unwrap_or(n);
            let button = inspect.then(|| {
                let (held, owned) = (draw.clone(), key.clone());
                let open = inspected == Some(place);
                let words = if open { "Close" } else { "Inspect" };
                let id = SharedString::from(format!("{key}-inspect-{n}"));
                div().debug_selector(move || format!("inspect-cell-{n}")).flex_none().w(narrow_button).child(
                    ui::button(id, words, ui::ButtonKind::Ghost, cx).on_click(move |_, _, cx| {
                        let owned = owned.clone();
                        held.change(cx, |state| {
                            if open {
                                state.report.inspected.remove(&owned);
                            } else {
                                state.report.inspected.insert(owned, place);
                            }
                        });
                    }),
                )
            });
            line(div())
                .children(spec.columns.iter().enumerate().map(|(i, c)| {
                    cell(number[i], format_value(row.get(&c.key), &c.format))
                }))
                .children(button)
        });

    let totals = (has_totals && !totals_off && !kept.is_empty()).then(|| {
        line(div())
            .font_weight(t.roles.get(Role::Section).weight)
            .children(spec.columns.iter().enumerate().map(|(i, c)| {
                let words = match c.total {
                    Some(how) => {
                        let sum = aggregate(&kept, Some(&c.key), how).map(Value::from);
                        format_value(sum.as_ref(), &c.format)
                    }
                    None if i == 0 => "Total".into(),
                    None => String::new(),
                };
                cell(c.total.is_some(), words)
            }))
            .when(inspect, |d| d.child(div().flex_none().w(narrow_button)))
    });

    let show_totals = has_totals.then(|| {
        let (held, owned) = (draw.clone(), key.clone());
        let id = SharedString::from(format!("{key}-totals"));
        div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .child(
                ui::switch(id, !totals_off, "Show totals").on_change(move |on, _, cx| {
                    let owned = owned.clone();
                    held.change(cx, |state| {
                        if on {
                            state.report.totals_off.remove(&owned);
                        } else {
                            state.report.totals_off.insert(owned);
                        }
                    });
                }),
            )
            .child(text_line("Show totals", t.color.text_muted, Role::Name, cx))
    });

    let count = if kept.is_empty() {
        "0 rows".to_string()
    } else {
        format!(
            "{}–{} of {} rows",
            page * size + 1,
            ((page + 1) * size).min(kept.len()),
            kept.len()
        )
    };
    let turn = |name: &str, label: &'static str, to: Option<usize>, cx: &App| {
        let (held, owned) = (draw.clone(), key.clone());
        let id = SharedString::from(format!("{key}-{name}"));
        ui::Disableable::disabled(
            ui::button(id, label, ui::ButtonKind::Ghost, cx),
            to.is_none(),
        )
        .on_click(move |_, _, cx| {
            if let Some(to) = to {
                let owned = owned.clone();
                held.change(cx, |state| {
                    state.report.page.insert(owned, to);
                });
            }
        })
    };
    let turning = (pages > 1).then(|| {
        div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .child(turn("previous", "Previous", page.checked_sub(1), cx))
            .child(text_line(
                format!("Page {} of {pages}", page + 1),
                t.color.text_subtle,
                Role::Quiet,
                cx,
            ))
            .child(turn("next", "Next", (page + 1 < pages).then_some(page + 1), cx))
    });

    // Every column and named field of the inspected row.
    let details = inspected
        .filter(|_| inspect)
        .and_then(|place| rows.get(place))
        .map(|row| {
            div()
                .debug_selector(|| "report-details".into())
                .flex()
                .flex_col()
                .gap(t.space.s1)
                .pl(t.space.s3)
                .border_l_2()
                .border_color(t.color.border_strong)
                .child(div().font_weight(t.roles.get(Role::Section).weight).child("Selected row"))
                .children(spec.details.iter().map(|field| {
                    let column = spec.columns.iter().find(|c| &c.key == field);
                    let label = column.map_or(field.as_str(), |c| c.label.as_str());
                    let format = column.map(|c| c.format.clone()).unwrap_or_default();
                    div()
                        .flex()
                        .gap(t.space.s3)
                        .child(
                            text_line(label.to_string(), t.color.text_subtle, Role::Name, cx)
                                .flex_none()
                                .w(t.space.s6 * 5.),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(format_value(row.get(field), &format)),
                        )
                }))
        });

    div()
        .debug_selector({
            let key = key.clone();
            move || key.clone()
        })
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(t.space.s2)
        .child(
            div()
                .font_weight(t.roles.get(Role::Section).weight)
                .child(spec.title.clone()),
        )
        .children(search)
        .children(show_totals)
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(names)
                .children(body)
                .children(totals),
        )
        .when(kept.is_empty(), |d| {
            let words = if query.is_empty() {
                "No rows match the current filters.".to_string()
            } else {
                format!("No rows match \"{query}\".")
            };
            d.child(text_line(words, t.color.text_muted, Role::Help, cx))
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(t.space.s2)
                .child(text_line(count, t.color.text_subtle, Role::Quiet, cx))
                .children(turning),
        )
        .children(details)
        .into_any_element()
}

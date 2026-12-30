//! The parts of an `aurora-ui` page, and the ones that hold other parts.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::base::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::words::{card, dot, dotted, equal_rows, framed, quiet, tag, tone_color, words};
use super::{blocks, controls, diagram, plot, Draw};
use crate::lang::model::{Chip, GridRow, Part, PartKind, Segment, Source, Stat, Tab, YesNo};
use crate::text::Tone;

fn stats(draw: &Draw, cols: Option<u8>, stats: &[Stat], window: &mut Window, cx: &mut App) -> Div {
    let cells: Vec<AnyElement> = stats
        .iter()
        .map(|stat| {
            let label = quiet(draw, &stat.label, window, cx);
            let value = words(draw, &stat.value, window, cx);
            let note = stat.note.as_deref().map(|n| quiet(draw, n, window, cx));
            let t = theme::get(cx);
            card(cx)
                .flex()
                .flex_col()
                .gap(t.space.half)
                .px(t.space.s3)
                .py(t.space.s2)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap(t.space.s2)
                        .child(label)
                        .children(stat.badge.as_deref().map(|b| tag(b, cx))),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(t.space.s2)
                        .text_role(Role::Group, cx)
                        .font_weight(t.roles.get(Role::Section).weight)
                        .child(dotted(stat.tone, value, cx))
                        .children(stat.delta.as_deref().map(|d| tag(d, cx))),
                )
                .when_some(note, |d, n| d.child(n))
                .into_any_element()
        })
        .collect();
    let room = if draw.narrow() { 2 } else { 4 };
    let per = cols.map_or(cells.len().min(4), usize::from).min(room);
    equal_rows(cells, per, cx)
}

/// A button that opens an address in the reader's browser.
fn open_link(id: SharedString, source: &Source, label: String, cx: &App) -> Button {
    let t = theme::get(cx);
    let url = source.url.clone();
    Button::new(id)
        .accessibility_label(format!("Open {url}"))
        .flex()
        .items_center()
        .gap(t.space.s1h)
        .rounded(t.radius.sm)
        .border(theme::stroke::HAIRLINE)
        .border_color(t.color.transparent)
        .text_color(t.color.link)
        .text_role(Role::Name, cx)
        .cursor_pointer()
        .focus_visible(|s| s.border_color(t.color.focus))
        .hover(|s| s.bg(t.color.hover))
        .on_click(move |_, window, cx| ui::open_link(&url, window, cx))
        .child(label)
        .child(ui::icon(ui::Name::External).size(theme::icon::SM))
}

fn split(
    draw: &Draw,
    segments: &[Segment],
    total: f64,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let t = theme::get(cx).clone();
    // One hue at falling strength, so shares read as parts of one whole.
    let shade = |at: usize| {
        let strength = [
            1.0,
            theme::opacity::SOFT,
            theme::opacity::DIM,
            theme::opacity::FAINT,
        ];
        let base = if at < strength.len() {
            t.color.accent
        } else {
            t.color.text_muted
        };
        base.opacity(strength[at % strength.len()])
    };
    let mut bar = div()
        .flex()
        .w_full()
        .h(t.space.s2)
        .gap(theme::stroke::THICK)
        .rounded(t.radius.pill)
        .overflow_hidden();
    let mut legend = div().flex().flex_col().w_full().gap(t.space.s1);
    for (at, segment) in segments.iter().enumerate() {
        let share = (segment.value / total) as f32;
        let fill = segment
            .tone
            .map_or_else(|| shade(at), |tone| tone_color(tone, &t.color));
        bar = bar.child(div().h_full().w(relative(share)).bg(fill));
        let label = words(draw, &segment.label, window, cx);
        legend = legend.child(
            div()
                .flex()
                .items_center()
                .gap(t.space.s2)
                .child(div().flex_none().size(t.space.s2).rounded(t.radius.pill).bg(fill))
                .child(div().flex_1().min_w_0().child(label))
                .child(dotted(
                    segment.tone,
                    segment.shown.clone().into_any_element(),
                    cx,
                ))
                .child(
                    div()
                        .flex_none()
                        .text_color(t.color.text_subtle)
                        .child(format!("{:.0}%", share * 100.0)),
                ),
        );
    }
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(t.space.s2)
        .child(bar)
        .child(legend)
}

struct Grid<'a> {
    corner: &'a str,
    columns: &'a [String],
    rows: &'a [GridRow],
    legend: &'a Option<(String, String)>,
}

fn grid(draw: &Draw, key: &str, grid: Grid, window: &mut Window, cx: &mut App) -> AnyElement {
    let t = theme::get(cx).clone();
    let picked = draw
        .state
        .read(cx)
        .row
        .as_ref()
        .filter(|(k, _)| k == key)
        .map(|(_, at)| *at);
    // Inside the card's and a row's lines and the row's own padding: counted
    // without them every table was a little too wide and had a bar.
    let room = draw.width - t.space.s2 * 2.0 - theme::stroke::HAIRLINE * 4.0;
    let name_width = room * 0.24;
    let share = (room - name_width) / grid.columns.len() as f32;
    // A wide matrix scrolls inside its own card.
    let least = t.control.xl.height * 1.5;
    let wide = share < least;
    let cell_width = share.max(least);
    let cell = || div().flex().flex_none().justify_center().w(cell_width);
    let head: Vec<Div> = grid
        .columns
        .iter()
        .map(|c| cell().child(quiet(draw, c, window, cx)))
        .collect();
    let corner = quiet(draw, grid.corner, window, cx)
        .flex_none()
        .w(name_width);
    let mut table = div().flex().flex_col().child(
        div()
            .flex()
            .px(t.space.s2)
            .py(t.space.s1)
            .child(corner)
            .children(head),
    );
    for (at, row) in grid.rows.iter().enumerate() {
        let cells: Vec<Div> = row
            .cells
            .iter()
            .map(|c| {
                let inner = match c.mark {
                    Some(mark) => {
                        let square = div()
                            .size(t.space.s2h)
                            .rounded(t.radius.xxs)
                            .border(theme::stroke::HAIRLINE);
                        match mark {
                            YesNo::Yes => square.bg(t.color.accent).border_color(t.color.accent),
                            YesNo::No => square.border_color(t.color.border_strong),
                        }
                        .into_any_element()
                    }
                    None => words(draw, &c.text, window, cx),
                };
                let inner = dotted(c.tone, inner, cx);
                let shaded = c.level.map(|level| {
                    t.color
                        .accent
                        .opacity(level as f32 * theme::opacity::FAINT)
                });
                cell().child(
                    div()
                        .flex()
                        .justify_center()
                        .px(t.space.s1h)
                        .rounded(t.radius.xxs)
                        .when_some(shaded, |d, shade| d.bg(shade).w_full())
                        .child(inner),
                )
            })
            .collect();
        let label = words(draw, &row.label, window, cx);
        let on = picked == Some(at);
        let line = div()
            .flex()
            .items_center()
            .w_full()
            .px(t.space.s2)
            .py(t.space.s1)
            .child(div().flex_none().w(name_width).min_w_0().child(label))
            .children(cells);
        let held = draw.clone();
        let owned = key.to_string();
        table = table.child(
            Button::new(("grid-row", at))
                .accessibility_label(row.label.clone())
                .flex()
                .w_full()
                .text_role(Role::Name, cx)
                .rounded(t.radius.sm)
                .cursor_pointer()
                .border(theme::stroke::HAIRLINE)
                .border_color(if on {
                    t.color.accent
                } else {
                    t.color.transparent
                })
                .hover(|s| s.bg(t.color.hover))
                .focus_visible(|s| s.border_color(t.color.focus))
                .on_click(move |_, _, cx| {
                    let key = owned.clone();
                    held.change(cx, |state| {
                        state.row = (state.row != Some((key.clone(), at))).then_some((key, at));
                    });
                })
                .child(line),
        );
    }
    let caption = picked
        .and_then(|at| grid.rows.get(at))
        .and_then(|row| row.caption.as_deref())
        .map(|c| quiet(draw, c, window, cx));
    let legend = grid.legend.as_ref().map(|(yes, no)| {
        let square = |filled: bool| {
            let square = div()
                .size(t.space.s2h)
                .rounded(t.radius.xxs)
                .border(theme::stroke::HAIRLINE);
            if filled {
                square.bg(t.color.accent).border_color(t.color.accent)
            } else {
                square.border_color(t.color.border_strong)
            }
        };
        div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .text_role(Role::Name, cx)
            .text_color(t.color.text_subtle)
            .child(square(true))
            .child(yes.clone())
            .child(square(false))
            .child(no.clone())
    });
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(t.space.s2)
        .child(if wide {
            card(cx)
                .id("grid-scroll")
                // The bar lies along the foot, under the last row.
                .child(table.pb(t.space.s3))
                // A wide table shows its bar; the wheel stays with the chat.
                .overflow_x_scrollbar()
                .into_any_element()
        } else {
            card(cx).child(table).into_any_element()
        })
        .when_some(legend, |d, l| d.child(l))
        .when_some(caption, |d, c| d.child(c))
        .into_any_element()
}

fn chips(draw: &Draw, chips: &[Chip], window: &mut Window, cx: &mut App) -> Div {
    let drawn: Vec<AnyElement> = chips
        .iter()
        .map(|chip| {
            let title = words(draw, &chip.item.title, window, cx);
            let caption = chip
                .item
                .caption
                .as_deref()
                .map(|c| quiet(draw, c, window, cx));
            let t = theme::get(cx);
            card(cx)
                .flex()
                .flex_col()
                .px(t.space.s2h)
                .py(t.space.s1)
                .child(dotted(chip.tone, title, cx))
                .when_some(caption, |d, c| d.child(c))
                .into_any_element()
        })
        .collect();
    let t = theme::get(cx);
    div()
        .flex()
        .flex_wrap()
        .w_full()
        .gap(t.space.s2)
        .children(drawn)
}

fn several(draw: &Draw, parts: &[Part], window: &mut Window, cx: &mut App) -> Div {
    let drawn: Vec<AnyElement> = parts
        .iter()
        .map(|p| part(draw, p, window, cx))
        .collect();
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(t.space.s3)
        .children(drawn)
}

fn row(
    draw: &Draw,
    parts: &[Part],
    ratios: Option<&Vec<f64>>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let gap = theme::get(cx).space.s3;
    if draw.narrow() {
        return several(draw, parts, window, cx);
    }
    let total: f64 = ratios.map_or(parts.len() as f64, |r| r.iter().sum());
    let room = draw.width - gap * (parts.len() - 1) as f32;
    let cells: Vec<Div> = parts
        .iter()
        .enumerate()
        .map(|(at, p)| {
            let ratio = ratios.map_or(1.0, |r| r[at]);
            let width = room * (ratio / total) as f32;
            let inner = part(&draw.with_width(width), p, window, cx);
            div().flex_none().w(width).min_w_0().child(inner)
        })
        .collect();
    div().flex().items_start().w_full().gap(gap).children(cells)
}

fn tabs(
    draw: &Draw,
    key: &str,
    tabs: &[Tab],
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let chosen = draw
        .state
        .read(cx)
        .tabs
        .get(key)
        .copied()
        .unwrap_or(0)
        .min(tabs.len() - 1);
    let t = theme::get(cx).clone();
    let heads: Vec<Button> = tabs
        .iter()
        .enumerate()
        .map(|(at, tab)| {
            let on = at == chosen;
            let held = draw.clone();
            let owned = key.to_string();
            Button::new(("tab", at))
                .selected(on)
                .accessibility_label(tab.label.clone())
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space.s1h)
                .py(t.space.s1h)
                .border_b(theme::stroke::THICK)
                .border_color(if on {
                    t.color.accent
                } else {
                    t.color.transparent
                })
                .text_role(Role::Name, cx)
                .font_weight(t.roles.get(Role::Section).weight)
                .text_color(if on { t.color.text } else { t.color.text_subtle })
                .cursor_pointer()
                .focus_visible(|s| s.bg(t.color.hover))
                .on_click(move |_, _, cx| {
                    let key = owned.clone();
                    held.change(cx, |state| {
                        state.tabs.insert(key, at);
                    });
                })
                .children(tab.tone.map(|tone| dot(tone, cx)))
                .child(tab.label.clone())
                .children(tab.badge.as_deref().map(|b| tag(b, cx)))
        })
        .collect();
    let body = several(draw, &tabs[chosen].parts, window, cx);
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(t.space.s3)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(t.space.s4)
                .border_b(theme::stroke::HAIRLINE)
                .border_color(t.color.border)
                .children(heads),
        )
        .child(body)
}

struct Section<'a> {
    title: &'a str,
    subtitle: Option<&'a str>,
    badge: Option<&'a str>,
    tone: Option<Tone>,
    open: bool,
    collapsible: bool,
    parts: &'a [Part],
}

fn section(draw: &Draw, key: &str, s: Section, window: &mut Window, cx: &mut App) -> Div {
    let open = !s.collapsible || draw.state.read(cx).open.get(key).copied().unwrap_or(s.open);
    let title = words(draw, s.title, window, cx);
    let subtitle = s.subtitle.map(|t| quiet(draw, t, window, cx));
    let body = open.then(|| several(draw, s.parts, window, cx));
    let t = theme::get(cx).clone();
    let head = div()
        .flex()
        .items_center()
        .gap(t.space.s2)
        .children(s.collapsible.then(|| {
            ui::chevron(SharedString::from(format!("section-arrow-{key}")), open)
                .size(theme::icon::MD)
        }))
        .children(s.tone.map(|tone| dot(tone, cx)))
        .child(div().font_weight(t.roles.get(Role::Section).weight).child(title))
        .children(s.badge.map(|b| tag(b, cx)))
        .when_some(subtitle, |d, s| d.child(s));
    let head: AnyElement = if s.collapsible {
        let held = draw.clone();
        let owned = key.to_string();
        Button::new("section-head")
            .accessibility_label(format!(
                "{} {}",
                if open { "Close" } else { "Open" },
                s.title
            ))
            .flex()
            .justify_start()
            .w_full()
            .py(t.space.s1)
            .rounded(t.radius.sm)
            .border(theme::stroke::HAIRLINE)
            .border_color(t.color.transparent)
            .text_role(Role::Name, cx)
            .cursor_pointer()
            .hover(|s| s.bg(t.color.hover))
            .active(|s| s.bg(t.color.press))
            .focus_visible(|s| s.border_color(t.color.focus))
            .on_click(move |_, _, cx| {
                let key = owned.clone();
                held.change(cx, |state| {
                    state.open.insert(key, !open);
                });
            })
            .child(head)
            .into_any_element()
    } else {
        head.into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(t.space.s2)
        .child(head)
        .when_some(body, |d, b| d.child(b))
}

pub(crate) fn part(draw: &Draw, part: &Part, window: &mut Window, cx: &mut App) -> AnyElement {
    let key = part.key.as_str();
    let t = theme::get(cx).clone();
    let element: AnyElement = match &part.kind {
        PartKind::Title(title) => div()
            .text_role(Role::Group, cx)
            .font_weight(t.roles.get(Role::Section).weight)
            .child(words(draw, title, window, cx))
            .into_any_element(),
        PartKind::Text(text) => div()
            .line_height(relative(theme::LINE_BODY))
            .child(words(draw, text, window, cx))
            .into_any_element(),
        PartKind::Link {
            title,
            source,
            caption,
            badge,
        } => {
            let link = open_link("open".into(), source, title.clone(), cx);
            let caption = caption.as_deref().map(|c| quiet(draw, c, window, cx));
            card(cx)
                .flex()
                .flex_col()
                .items_start()
                .gap(t.space.s1)
                .p(t.space.s3)
                .child(link)
                .when_some(caption, |d, c| d.child(c))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s2)
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_subtle)
                        .child(source.host.clone())
                        .children(badge.as_deref().map(|b| tag(b, cx))),
                )
                .into_any_element()
        }
        PartKind::Sources(sources) => div()
            .flex()
            .flex_wrap()
            .gap(t.space.s2)
            .children(sources.iter().enumerate().map(|(at, source)| {
                let label = source.title.clone().unwrap_or_else(|| source.host.clone());
                open_link(format!("source-{at}").into(), source, label, cx)
                    .px(t.space.s2)
                    .py(t.space.half)
                    .bg(t.color.quiet)
            }))
            .into_any_element(),
        PartKind::Stats {
            title,
            cols,
            stats: all,
        } => {
            let body = stats(draw, *cols, all, window, cx);
            framed(draw, title.as_deref().unwrap_or_default(), None, body, window, cx)
        }
        PartKind::Diagram {
            title,
            subtitle,
            columns,
            edges,
        } => {
            diagram::diagram(draw, key, title, subtitle.as_deref(), columns, edges, window, cx)
        }
        PartKind::Controls {
            title,
            subtitle,
            cols,
            inputs,
            presets,
        } => {
            let body = controls::controls(draw, *cols, inputs, presets, window, cx);
            framed(draw, title, subtitle.as_deref(), body, window, cx)
        }
        PartKind::Plot(data) => {
            let body = plot::plot(draw, key, data, window, cx);
            framed(draw, &data.title, data.subtitle.as_deref(), body, window, cx)
        }
        PartKind::Split {
            title,
            segments,
            total,
        } => {
            let body = split(draw, segments, *total, window, cx);
            framed(draw, title, None, body, window, cx)
        }
        PartKind::Grid {
            title,
            corner,
            columns,
            rows,
            legend,
        } => {
            let data = Grid {
                corner,
                columns,
                rows,
                legend,
            };
            let body = grid(draw, key, data, window, cx);
            framed(draw, title, None, body, window, cx)
        }
        PartKind::Chips { title, chips: all } => {
            let body = chips(draw, all, window, cx);
            framed(draw, title, None, body, window, cx)
        }
        PartKind::Row { parts, ratios } => {
            row(draw, parts, ratios.as_ref(), window, cx).into_any_element()
        }
        PartKind::Tabs { title, tabs: all } => {
            let body = tabs(draw, key, all, window, cx);
            framed(draw, title.as_deref().unwrap_or_default(), None, body, window, cx)
        }
        PartKind::Section {
            title,
            subtitle,
            badge,
            tone,
            open,
            collapsible,
            parts,
        } => {
            let data = Section {
                title,
                subtitle: subtitle.as_deref(),
                badge: badge.as_deref(),
                tone: *tone,
                open: *open,
                collapsible: *collapsible,
                parts,
            };
            section(draw, key, data, window, cx).into_any_element()
        }
        PartKind::Callout {
            title,
            body,
            tone,
            badge,
        } => {
            let head = (!title.is_empty()).then(|| words(draw, title, window, cx));
            let body = words(draw, body, window, cx);
            card(cx)
                .flex()
                .gap(t.space.s2)
                .p(t.space.s3)
                .child(div().pt(t.space.s1h).child(dot(*tone, cx)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .when_some(head, |d, h| {
                            d.child(div().font_weight(t.roles.get(Role::Section).weight).child(h))
                        })
                        .child(div().line_height(relative(theme::LINE_BODY)).child(body)),
                )
                .children(badge.as_deref().map(|b| tag(b, cx)))
                .into_any_element()
        }
        PartKind::Divider(label) => {
            let line = || {
                div()
                    .flex_1()
                    .h(theme::stroke::HAIRLINE)
                    .bg(t.color.border)
            };
            div()
                .flex()
                .items_center()
                .gap(t.space.s3)
                .child(line())
                .when_some(label.clone(), |d, label| {
                    d.child(
                        div()
                            .text_role(Role::Help, cx)
                            .text_color(t.color.text_subtle)
                            .child(label),
                    )
                    .child(line())
                })
                .into_any_element()
        }
        PartKind::Block { heading, block } => {
            let body = blocks::block(draw, "row-block", block, window, cx);
            framed(draw, heading.as_deref().unwrap_or_default(), None, body, window, cx)
        }
    };
    div()
        .id(SharedString::from(part.key.clone()))
        .w_full()
        .min_w_0()
        .child(element)
        .into_any_element()
}

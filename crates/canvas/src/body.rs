//! A document's inside, by kind: what both its tab and a reply draw.

use std::rc::Rc;

use aurora_reply_layout::split::{split, Segment};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::base::text::{TextView, TextViewStyle};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model::{Kind, Picture};
use crate::report::{self, Report};

/// Text written by a model: its links go through the one safe way out
/// (`ui::open_link`), and its tables look as a reply's do.
fn markdown(id: impl Into<ElementId>, source: impl Into<SharedString>, cx: &App) -> TextView {
    // A style of its own replaces the theme's, and the plain default is the
    // light one: every colour is given.
    let t = theme::get(cx);
    let color = t.color;
    let style = TextViewStyle::default()
        .with_foreground(color.text)
        .with_muted_foreground(color.text_muted)
        .with_link(color.link)
        .with_selection(color.selection)
        .with_code_background(color.code_surface)
        .with_border(color.border)
        .with_dark(t.appearance.is_dark());
    TextView::markdown(id, source.into())
        .style(ui::open_tables(style, cx))
        .selectable(true)
        .on_link_click(|href, _, window, cx| ui::open_link(href, window, cx))
}

/// The room a layout inside a document may count on. The panel is at most
/// this much of the window, so a layout stacks early rather than late.
pub(crate) fn room(window: &Window, cx: &App) -> Pixels {
    let t = theme::get(cx);
    (window.viewport_size().width - t.space.s4 * 2.).min(theme::COLUMN_WIDTH)
}

/// Markdown with its layout fences (`aurora-report` and the others) drawn by
/// the same reader a reply uses.
pub(crate) fn markdown_parts(
    id: &str,
    source: &str,
    width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let inline: aurora_reply_layout::Inline = Rc::new(|text, _, cx| {
        let id = SharedString::from(format!("inline:{text}"));
        markdown(id, text.to_string(), cx).into_any_element()
    });
    split(source)
        .into_iter()
        .enumerate()
        .map(|(at, part)| match part {
            Segment::Markdown(text) => {
                markdown(SharedString::from(format!("{id}:{at}")), text, cx).into_any_element()
            }
            Segment::Layout {
                language,
                source,
                closed,
            } => div()
                .debug_selector(|| "layout".into())
                .child(aurora_reply_layout::view(
                    SharedString::from(format!("{id}:{at}")),
                    &language,
                    &source,
                    !closed,
                    width,
                    &inline,
                    window,
                    cx,
                ))
                .into_any_element(),
        })
        .collect()
}

/// A document that is nothing but a report's JSON.
fn bare_report(content: &str) -> bool {
    content.trim_start().starts_with('{')
        && serde_json::from_str::<serde_json::Value>(content)
            .is_ok_and(|v| v["sections"].is_array())
}

fn column(parts: Vec<AnyElement>, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .gap(t.space.s3)
        .text_role(Role::Reply, cx)
        .children(parts)
        .into_any_element()
}

/// A fence longer than any run of backticks inside.
fn fenced(language: &str, code: &str) -> String {
    let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let ticks = "`".repeat(longest.max(2) + 1);
    format!("{ticks}{language}\n{code}\n{ticks}")
}

pub(crate) fn source(id: &str, kind: Kind, content: &str, cx: &App) -> AnyElement {
    let text = markdown(
        SharedString::from(format!("source:{id}")),
        fenced(kind.language(), content),
        cx,
    );
    div()
        .debug_selector(|| "source".into())
        .text_role(Role::Code, cx)
        .child(text)
        .into_any_element()
}

fn missing(words: &str, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    div()
        .text_role(Role::Help, cx)
        .text_color(t.color.text_muted)
        .child(words.to_string())
        .into_any_element()
}

fn picture(content: &str, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    let Some(picture) = Picture::read(content) else {
        return missing("The record of this picture could not be read.", cx);
    };
    let facts = picture.facts().into_iter().map(|(name, value)| {
        div()
            .flex()
            .gap(t.space.s3)
            .text_role(Role::Name, cx)
            .child(
                div()
                    .flex_none()
                    .w(t.space.s6 * 5.)
                    .text_color(t.color.text_subtle)
                    .child(name),
            )
            .child(div().min_w_0().child(value))
    });
    let shown = if std::path::Path::new(&picture.path).is_file() {
        img(std::path::PathBuf::from(&picture.path))
            .max_w_full()
            .object_fit(ObjectFit::ScaleDown)
            .rounded(t.radius.lg)
            .into_any_element()
    } else {
        missing("The picture's file is no longer there.", cx)
    };
    div()
        .flex()
        .flex_col()
        .gap(t.space.s3)
        .child(shown)
        .when_some(picture.prompt.clone(), |d, prompt| {
            d.child(div().text_role(Role::Help, cx).child(prompt))
        })
        .children(facts)
        .into_any_element()
}

fn drawing(svg: &str, cx: &App) -> AnyElement {
    if !svg.contains("<svg") {
        return missing("There is no drawing in this graphic. Its source says why.", cx);
    }
    let image = std::sync::Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec()));
    div()
        .debug_selector(|| "drawing".into())
        .flex()
        .justify_center()
        .child(img(image).max_w_full().object_fit(ObjectFit::ScaleDown))
        .into_any_element()
}

/// The contents list, the body and the sources. `scroll` is the box this is a
/// direct child list of, so a contents row can jump to its part.
fn report_parts(
    id: &str,
    report: Report,
    scroll: &ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let width = room(window, cx);
    let bodies: Vec<AnyElement> = report
        .parts
        .iter()
        .enumerate()
        .map(|(at, text)| {
            let parts = markdown_parts(&format!("report:{id}:{at}"), text, width, window, cx);
            column(parts, cx)
        })
        .collect();
    let t = theme::get(cx);
    let mut parts: Vec<AnyElement> = Vec::new();
    let contents = report.headings.len() > 1;
    if contents {
        let rows = report.headings.iter().enumerate().map(|(at, heading)| {
            let (scroll, part) = (scroll.clone(), heading.part);
            div()
                .id(("contents", at))
                .debug_selector(move || format!("contents-{at}"))
                .when(heading.level > 2, |d| d.pl(t.space.s4))
                .text_role(Role::Name, cx)
                .text_color(t.color.text_muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.color.text))
                // The list itself is the first child.
                .on_click(move |_, window, _| {
                    scroll.scroll_to_top_of_item(part + 1);
                    window.refresh();
                })
                .child(heading.text.clone())
        });
        parts.push(
            div()
                .flex()
                .flex_col()
                .gap(t.space.s1)
                .pb(t.space.s3)
                .border_b_1()
                .border_color(t.color.border)
                .child(
                    div()
                        .text_role(Role::Label, cx)
                        .text_color(t.color.text_subtle)
                        .child("Contents"),
                )
                .children(rows)
                .into_any_element(),
        );
    } else {
        // Keeps a part's place in the list the same either way.
        parts.push(div().into_any_element());
    }
    parts.extend(bodies);
    if !report.sources.is_empty() {
        let rows = report.sources.into_iter().map(|source| {
            let href = source.href.clone();
            div()
                .id(("source", source.n))
                .flex()
                .gap(t.space.s2)
                .text_role(Role::Name, cx)
                .child(
                    div()
                        .flex_none()
                        .text_color(t.color.text_subtle)
                        .child(format!("{}.", source.n)),
                )
                .child(div().min_w_0().flex_1().child(source.label))
                .when_some(href, |d, href| {
                    d.cursor_pointer()
                        .hover(|s| s.text_color(t.color.link))
                        .child(ui::icon(ui::Name::External).size(theme::icon::SM))
                        .on_click(move |_, window, cx| ui::open_link(&href, window, cx))
                })
        });
        parts.push(
            div()
                .flex()
                .flex_col()
                .gap(t.space.s2)
                .pt(t.space.s3)
                .border_t_1()
                .border_color(t.color.border)
                .child(
                    div()
                        .text_role(Role::Strong, cx)
                        .child("Sources"),
                )
                .children(rows)
                .into_any_element(),
        );
    }
    parts
}

/// The preview of a kind that needs no web engine, as the children of a
/// scrolling column.
pub(crate) fn preview(
    id: &str,
    kind: Kind,
    content: &str,
    scroll: &ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    if matches!(kind, Kind::Report | Kind::Text) && bare_report(content) {
        let fenced = fenced("aurora-report", content);
        let width = room(window, cx);
        return markdown_parts(id, &fenced, width, window, cx);
    }
    match kind {
        Kind::Report => report_parts(id, report::parse(content), scroll, window, cx),
        Kind::Markdown => {
            let width = room(window, cx);
            let parts = markdown_parts(&format!("markdown:{id}"), content, width, window, cx);
            vec![column(parts, cx)]
        }
        Kind::Svg => vec![drawing(content, cx)],
        Kind::Image => vec![picture(content, cx)],
        // Live kinds never come here; plain text has only its source.
        _ => vec![source(id, kind, content, cx)],
    }
}

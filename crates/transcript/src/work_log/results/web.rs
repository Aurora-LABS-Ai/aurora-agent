//! A web search (a ranked list, the title first, then where it comes from) or a
//! page that was read, as the document it is (`WebResultsView.tsx`).
//!
//! The engine answers `{search: {query, results, …}}` or `{document: {…}}`.
//! Read one level too high, every search and every page fell through to its raw
//! data (Alvan, 2026-12-28).

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::base::text::TextView;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use super::{head_of, json, string, Draw, Shown};
use crate::work_log::model::Call;

/// A web address that may be opened: http or https, with no name or password in
/// it. Anything else a page claims is not a result.
fn web(address: Option<&str>) -> Option<&str> {
    let address = address?.trim();
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    let site = rest.split(['/', '?', '#']).next()?;
    (!site.is_empty() && !site.contains('@')).then_some(address)
}

/// Which site an address is on, without `www.`.
fn site(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let site = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    site.strip_prefix("www.").unwrap_or(site)
}

pub(super) fn show(call: &Call, draw: &Draw<'_>) -> Option<Shown> {
    let result = json(call.result.as_deref())?;
    if let Some(search) = result.get("search").filter(|v| v.is_object()) {
        return Some(found(search, draw));
    }
    let document = result.get("document").filter(|v| v.is_object())?;
    Some(page(document, draw))
}

/// The line over a result, which does not scroll away: what it is, what was
/// asked, and how much came back.
fn head(icon: ui::Name, title: String, words: AnyElement, amount: String, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    div()
        .flex()
        .items_center()
        .gap(t.space.s2)
        .text_role(Role::Quiet, cx)
        .child(
            div()
                .flex_none()
                .text_color(t.color.text_subtle)
                .child(ui::icon(icon).size(theme::icon::MD)),
        )
        // The title gives way first: the site and how much came back are short.
        .child(div().flex_initial().min_w_0().truncate().text_color(t.color.text).child(title))
        .child(div().debug_selector(|| "web-place".into()).flex_none().max_w(relative(0.4)).truncate().text_color(t.color.text_subtle).child(words))
        .child(div().flex_1())
        .child(div().debug_selector(|| "web-amount".into()).flex_none().text_color(t.color.text_subtle).child(amount))
        .into_any_element()
}

fn found(search: &Value, draw: &Draw<'_>) -> Shown {
    let cx = draw.cx;
    let t = theme::get(cx);
    let (color, space, radius) = (t.color, t.space, t.radius);
    let engine = string(search, "engine").unwrap_or_default();
    let pictures = engine == "wikimedia-commons";
    let hits: Vec<(&Value, &str)> = search
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|hit| Some((hit, web(string(hit, "url"))?)))
        .collect();

    let rows = hits.iter().enumerate().map(|(number, (hit, url))| {
        let title = string(hit, "title").unwrap_or(url).to_string();
        let place = string(hit, "displayUrl").map_or_else(|| site(url).to_string(), str::to_string);
        let rank = hit.get("rank").and_then(Value::as_u64).unwrap_or(number as u64 + 1);
        let rights = hit.get("image").map(|image| {
            let license = string(image, "license").unwrap_or("License not supplied");
            [string(image, "creator"), Some(license)].into_iter().flatten().collect::<Vec<_>>().join(" / ")
        });
        let under = |words: String| {
            div()
                .w_full()
                .line_clamp(2)
                .text_ellipsis()
                .text_color(color.text_muted)
                .child(words)
        };
        div()
            .id(SharedString::from(format!("hit-{}-{number}", draw.id)))
            .debug_selector(move || format!("web-hit-{number}"))
            .w_full()
            .flex()
            .gap(space.s2)
            .px(space.s2)
            .py(space.s1h)
            .rounded(radius.md)
            .cursor_pointer()
            .hover(move |row| row.bg(color.hover))
            .on_click({
                let url = url.to_string();
                move |_, window, cx| ui::open_link(&url, window, cx)
            })
            .child(
                div()
                    .flex_none()
                    .w(space.s4)
                    .text_right()
                    .text_color(color.text_subtle)
                    .child(rank.to_string()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_role(Role::Strong, cx).text_color(color.text).child(title))
                    .child(
                        div()
                            .truncate()
                            .font_family(t.code_font.clone())
                            .text_color(color.text_subtle)
                            .child(place),
                    )
                    .children(string(hit, "snippet").map(|words| under(words.to_string())))
                    .children(rights.map(under)),
            )
    });

    // Why there are fewer than usual, or why they answer another question.
    let mut notes = Vec::new();
    if pictures {
        notes.push("Wikimedia Commons. Open a source page for attribution and reuse terms.".to_string());
    }
    notes.extend(search.get("relaxed").and_then(|r| string(r, "note")).map(str::to_string));
    let missed: Vec<String> = search
        .get("fallbacks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|attempt| {
            format!(
                "{}: {}",
                string(attempt, "engine").unwrap_or("Another source"),
                string(attempt, "reason").unwrap_or("could not return results")
            )
        })
        .collect();
    if !missed.is_empty() {
        notes.push(missed.join("; "));
    }

    let title = if pictures {
        "Image Search"
    } else if engine.starts_with("scholar") {
        "Research Papers"
    } else {
        "Web Search"
    };
    let amount = format!("{} {}", hits.len(), if hits.len() == 1 { "result" } else { "results" });
    let query = string(search, "query").unwrap_or_default().to_string();
    Shown {
        head: Some(head(ui::Name::Search, title.into(), query.into_any_element(), amount, cx)),
        body: div()
            .w_full()
            .flex()
            .flex_col()
            .text_role(Role::Quiet, cx)
            .line_height(relative(theme::LINE_BODY))
            .when(hits.is_empty(), |body| body.child(draw.note("No results came back for this search.")))
            .children(rows)
            .children(notes.into_iter().map(|note| draw.note(note).px(space.s2).pt(space.s2)))
            .into_any_element(),
    }
}

/// `12400` as `12,400`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// How much of the page this is.
fn length(document: &Value, read: u64) -> Option<String> {
    let total = document.get("totalChars")?.as_u64()?;
    let offset = document.get("offset").and_then(Value::as_u64).unwrap_or(0);
    let more = document.get("hasMore").and_then(Value::as_bool) == Some(true);
    Some(if !more && offset == 0 {
        format!("{} characters", grouped(total))
    } else if read == 0 {
        format!("0 of {} characters", grouped(total))
    } else {
        let end = (offset + read).min(total);
        format!("{}-{} of {}", grouped(offset + 1), grouped(end), grouped(total))
    })
}

fn page(document: &Value, draw: &Draw<'_>) -> Shown {
    let cx = draw.cx;
    let t = theme::get(cx);
    let (color, space) = (t.color, t.space);
    let address = web(string(document, "finalUrl")).or_else(|| web(string(document, "url")));
    let content = string(document, "content").unwrap_or_default();
    let kind = match string(document, "kind") {
        Some("article") => Some("Article"),
        Some("page") => Some("Full page"),
        Some("text") => Some("Text file"),
        Some("data") => Some("Data"),
        Some("unsupported") => Some("Not readable"),
        _ => None,
    };
    let amount = [kind.map(str::to_string), length(document, content.chars().count() as u64)];
    let title = string(document, "title").or_else(|| address.map(site)).unwrap_or("Web page");
    let place = address.map(|address| {
        let open = address.to_string();
        div()
            .id(SharedString::from(format!("page-{}", draw.id)))
            .cursor_pointer()
            .truncate()
            .font_family(t.code_font.clone())
            .hover(move |place| place.text_color(color.text))
            .on_click(move |_, window, cx| ui::open_link(&open, window, cx))
            .child(site(address).to_string())
    });

    let by: Vec<&str> = ["byline", "published"].iter().filter_map(|key| string(document, key)).collect();
    let (shown, left) = head_of(content);
    let more = document.get("hasMore").and_then(Value::as_bool) == Some(true);
    Shown {
        head: Some(head(
            ui::Name::WebPage,
            title.to_string(),
            div().children(place).into_any_element(),
            amount.into_iter().flatten().collect::<Vec<_>>().join(" · "),
            cx,
        )),
        body: div()
            .w_full()
            .flex()
            .flex_col()
            .gap(space.s2)
            .px(space.s1)
            .when(!by.is_empty(), |body| body.child(draw.note(by.join(" / "))))
            .map(|body| {
                if shown.is_empty() {
                    return body.child(draw.note("Nothing on this page could be read as text."));
                }
                body.child(Page {
                    id: SharedString::from(format!("result-{}-page", draw.id)),
                    text: shown.to_string().into(),
                })
            })
            .when(left > 0, |body| body.child(draw.note(format!("{left} more lines"))))
            .when(more, |body| body.child(draw.note("More of this page is available after this excerpt.")))
            .children(string(document, "note").map(|note| draw.note(note.to_string())))
            .into_any_element(),
    }
}

/// The page's own words, drawn like a document. Its style needs the window.
#[derive(IntoElement)]
struct Page {
    id: SharedString,
    text: SharedString,
}

impl RenderOnce for Page {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = ui::reply_style(self.text.starts_with('#'), window, cx);
        div()
            .debug_selector(|| "web-page".into())
            .w_full()
            .min_w_0()
            .text_role(Role::Table, cx)
            .text_color(theme::get(cx).color.text)
            .child(
                TextView::markdown(self.id, self.text)
                    .style(style)
                    .selectable(true)
                    // A page's own relative links lead nowhere here, least of all
                    // to a file on this PC.
                    .on_link_click(|href, _, window, cx| {
                        if let Some(address) = web(Some(href)) {
                            ui::open_link(address, window, cx);
                        }
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    // By name: `gpui_kit::*` brings a `test` of its own.
    use super::{length, site, web, Value};

    #[test]
    fn only_a_plain_web_address_is_opened() {
        assert_eq!(web(Some("https://www.rust-lang.org/learn")), Some("https://www.rust-lang.org/learn"));
        for not in ["file:///C:/x", "javascript:alert(1)", "https://me:pw@site.test/", "https://", "/learn", ""] {
            assert_eq!(web(Some(not)), None, "{not}");
        }
        assert_eq!(site("https://www.rust-lang.org/learn?x=1"), "rust-lang.org");
        assert_eq!(site("http://127.0.0.1:80#a"), "127.0.0.1:80");
    }

    #[test]
    fn a_page_says_how_much_of_it_was_read() {
        let page = |json: &str| serde_json::from_str::<Value>(json).unwrap();
        assert_eq!(length(&page(r#"{"totalChars":12400,"offset":0,"hasMore":false}"#), 12400).unwrap(), "12,400 characters");
        assert_eq!(length(&page(r#"{"totalChars":50000,"offset":10000,"hasMore":true}"#), 10000).unwrap(), "10,001-20,000 of 50,000");
        assert_eq!(length(&page("{}"), 5), None);
    }
}

//! The New tab page's addresses: what Enter opens, the local servers the agent
//! started ("Running"), and the pages opened before ("Recent"). The page itself
//! belongs to the window, which hands in [`Browsing`].

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aurora_theme::{self as theme, Role, TextRole};
use aurora_ui as ui;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::json;

use super::{Dock, Kind};

/// What the window does for the browser tabs. A page is named by its tab's
/// key: empty for the open chat's own page, `user-1`, … for the person's.
pub struct Browsing {
    /// Load `url` in the page `key`. Its tab is already in front.
    pub open: Box<dyn Fn(&str, &str, &mut Window, &mut App)>,
    /// The tab of page `key` was closed, and its page goes with it.
    pub closed: Box<dyn Fn(&str, &mut App)>,
    /// Addresses opened before, newest first.
    pub recent: Box<dyn Fn() -> Vec<String>>,
}

/// How often "Running" is read again. A dev server starts in seconds.
const SERVERS_EVERY: Duration = Duration::from_secs(5); // theme-exempt: polling, not motion
const MOST_RECENT: usize = 6;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Server {
    process_id: String,
    #[serde(default)]
    name: Option<String>,
    command: String,
    url: String,
    answering: bool,
    started_at_ms: u64,
}

#[derive(Default)]
pub(super) struct Addresses {
    servers: Vec<Server>,
    /// Said only while nothing was ever read.
    error: Option<String>,
    read: bool,
    recent: Vec<String>,
    /// Running while a New tab is on screen.
    poll: Option<Task<()>>,
}

impl Addresses {
    pub(super) fn stop(&mut self) {
        self.poll = None;
    }
}

/// `localhost:5173` → `http://…`, a name with a dot → `https://…`, anything
/// else is a search. The same rule as today's address bar.
pub fn normalize_address(input: &str) -> String {
    let text = input.trim();
    if text.is_empty() {
        return "about:blank".into();
    }
    let schemed = text.split_once("://").is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    if schemed || text.starts_with("about:") {
        return text.into();
    }
    let authority = text.split('/').next().unwrap_or_default();
    let local = ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
        let head = authority.get(..host.len());
        head.is_some_and(|head| head.eq_ignore_ascii_case(host))
            && match authority[host.len()..].strip_prefix(':') {
                Some(port) => !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()),
                None => authority.len() == host.len(),
            }
    });
    if local {
        return format!("http://{text}");
    }
    let dotted = !text.contains(char::is_whitespace)
        && text
            .char_indices()
            .any(|(at, c)| c == '.' && at > 0 && text[at + 1..].chars().take(2).count() == 2);
    if dotted {
        return format!("https://{text}");
    }
    let mut words = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            words.push(byte as char);
        } else {
            words.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("https://www.google.com/search?q={words}")
}

/// The host, with the port: what tells local servers apart.
fn address_title(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if host.is_empty() {
        url
    } else {
        host
    }
}

/// `4m`, `2h 10m`, `3d`.
fn run_time(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds % 86_400 / 3_600, seconds % 3_600 / 60);
    match (days, hours, minutes) {
        (0, 0, _) => format!("{}m", minutes.max(1)),
        (0, _, 0) => format!("{hours}h"),
        (0, ..) => format!("{hours}h {minutes}m"),
        (_, 0, _) => format!("{days}d"),
        _ => format!("{days}d {hours}h"),
    }
}

impl Dock {
    /// Whether this New tab offers addresses: Build, in a window with a browser.
    pub(super) fn browsing(&self) -> bool {
        self.registry.browsing.is_some()
            && self.registry.supports(Kind::Browser)
            && self.layout.surface == super::Surface::Build
    }

    /// Read "Recent" once and "Running" until the New tab leaves the screen.
    pub(super) fn follow_addresses(&mut self, cx: &mut Context<Self>) {
        let Some(browsing) = self.registry.browsing.as_ref().filter(|_| self.browsing()) else {
            self.addresses.stop();
            return;
        };
        if self.addresses.poll.is_some() {
            return;
        }
        self.addresses.recent = (browsing.recent)();
        let host = self.host.clone();
        self.addresses.poll = Some(cx.spawn(async move |this, cx| loop {
            let answer = host
                .call("browser_local_servers", json!({}))
                .await
                .and_then(|v| serde_json::from_value::<Vec<Server>>(v).map_err(|e| e.to_string()));
            let kept = this.update(cx, |dock, cx| {
                match answer {
                    Ok(servers) => {
                        dock.addresses.servers = servers;
                        dock.addresses.read = true;
                        dock.addresses.error = None;
                    }
                    // The list stays as last read: an empty one would claim
                    // that nothing runs.
                    Err(error) if !dock.addresses.read => {
                        dock.addresses.error =
                            Some(format!("Could not look for running servers: {error}"))
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
            if kept.is_err() {
                break;
            }
            cx.background_executor().timer(SERVERS_EVERY).await;
        }));
    }

    /// The New tab becomes the Browser tab, and the window loads the address.
    pub(super) fn open_address(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.browsing() {
            return;
        }
        let Some(browsing) = self.registry.browsing.clone() else {
            return;
        };
        let Some(key) = self.launch(Kind::Browser, window, cx) else {
            return;
        };
        // The tab is named by the address until the page says its own name.
        self.retitle(Kind::Browser, &key, address_title(&url), cx);
        // After this update: the window may read the panel while it loads.
        window.defer(cx, move |window, cx| (browsing.open)(&key, &url, window, cx));
    }

    /// "Running" then "Recent", narrowed by the search; each only when it has
    /// rows. The second value is whether anything was added.
    pub(super) fn address_sections(&self, query: &str, cx: &Context<Self>) -> (Vec<AnyElement>, bool) {
        let mut sections = Vec::new();
        if !self.browsing() {
            return (sections, false);
        }
        let t = theme::get(cx);
        let has = |text: &str| text.to_lowercase().contains(query);
        if let Some(error) = &self.addresses.error {
            sections.push(
                div()
                    .flex_none()
                    .child(ui::inline_error(error.clone(), cx))
                    .into_any_element(),
            );
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64);
        let running: Vec<&Server> = self
            .addresses
            .servers
            .iter()
            .filter(|s| has(&s.url) || has(&s.command))
            .collect();
        let row = |id: ElementId, mark: AnyElement, title: String, about: String, hint: String, url: String| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space.s2)
                .w_full()
                .px(t.space.s2)
                .h(t.control.lg.height)
                .rounded(t.control.md.radius)
                .cursor_pointer()
                .tab_index(0)
                .focus_visible(|d| d.bg(t.color.hover))
                .hover(|d| d.bg(t.color.hover))
                .tooltip(ui::tooltip(hint))
                .child(mark)
                .child(
                    div()
                        .min_w_0()
                        .max_w(relative(0.6))
                        .truncate()
                        .text_color(t.color.text)
                        .child(title),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_muted)
                        .child(about),
                )
                .on_click(cx.listener(move |dock, _, window, cx| {
                    dock.open_address(url.clone(), window, cx)
                }))
        };
        let found = !running.is_empty();
        if found {
            let rows = running.iter().enumerate().map(|(i, server)| {
                let what = server
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&server.command);
                let state = if server.answering {
                    run_time(now.saturating_sub(server.started_at_ms) / 1000)
                } else {
                    "not answering".into()
                };
                let dot = div()
                    .flex_none()
                    .size(t.space.s1h)
                    .rounded(t.radius.pill)
                    .bg(if server.answering {
                        t.color.added
                    } else {
                        t.color.text_subtle
                    });
                let id = SharedString::from(format!("server-{}-{}", server.process_id, server.url));
                div()
                    .debug_selector(move || format!("running-{i}"))
                    .flex_none()
                    .child(row(
                        id.into(),
                        dot.into_any_element(),
                        address_title(&server.url).to_string(),
                        format!("{what} · {state}"),
                        if server.answering {
                            server.url.clone()
                        } else {
                            format!("{} is not answering", server.url)
                        },
                        server.url.clone(),
                    ))
            });
            sections.push(
                section("Running", Some("started by the agent"), cx)
                    .children(rows)
                    .into_any_element(),
            );
        }
        let recent: Vec<&String> = self
            .addresses
            .recent
            .iter()
            .filter(|url| has(url))
            .take(MOST_RECENT)
            .collect();
        let any = found || !recent.is_empty();
        if !recent.is_empty() {
            let rows = recent.into_iter().enumerate().map(|(i, url)| {
                let mark = div()
                    .flex_none()
                    .text_color(t.color.text_subtle)
                    .child(ui::icon(ui::Name::Browser).size(theme::icon::MD));
                div()
                    .debug_selector(move || format!("recent-{i}"))
                    .flex_none()
                    .child(row(
                        ("recent", i).into(),
                        mark.into_any_element(),
                        address_title(url).to_string(),
                        url.clone(),
                        url.clone(),
                        url.clone(),
                    ))
            });
            sections.push(section("Recent", None, cx).children(rows).into_any_element());
        }
        (sections, any)
    }
}

/// A heading, with its aside, over the rows added to it.
fn section(title: &'static str, aside: Option<&'static str>, cx: &App) -> Div {
    let t = theme::get(cx);
    div().flex().flex_col().flex_none().gap(t.space.s1).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(t.space.s2)
            .child(Dock::heading(title, cx))
            .children(aside.map(|words| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_subtle)
                    .child(words)
            })),
    )
}

#[cfg(test)]
mod tests {
    // Named one by one: `gpui_kit::*` has a `test` of its own.
    use super::{address_title, normalize_address, run_time};

    #[test]
    fn what_is_typed_becomes_an_address_as_today() {
        for (typed, url) in [
            ("localhost:5173", "http://localhost:5173"),
            ("127.0.0.1:80/a", "http://127.0.0.1:80/a"),
            ("example.com/docs", "https://example.com/docs"),
            ("HTTPS://a.b", "HTTPS://a.b"),
            ("about:blank", "about:blank"),
            ("how to rust", "https://www.google.com/search?q=how%20to%20rust"),
            ("localhostel", "https://www.google.com/search?q=localhostel"),
            ("a.b", "https://www.google.com/search?q=a.b"),
        ] {
            assert_eq!(normalize_address(typed), url, "{typed}");
        }
        assert_eq!(address_title("http://localhost:5173/x?y"), "localhost:5173");
        assert_eq!([run_time(5), run_time(7_800), run_time(90_000)], ["1m", "2h 10m", "1d 1h"]);
    }
}

//! Diagnostics (today's `DiagnosticsSettings.tsx`): what has failed, where the
//! log is, and what the agent reported about Aurora itself.

use std::rc::Rc;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use chrono::{DateTime, Local};
use gpui_kit::*;

use crate::block::{setting, Block};
use crate::commands::{self, IssueReport, LogEntry, LogSnapshot};
use crate::store::Store;

/// How many log entries are read; the file holds the rest.
const READ_LIMIT: usize = 300;
/// How many "Send to agent" puts into the message box.
const SEND_LIMIT: usize = 40;

fn is_problem(entry: &LogEntry) -> bool {
    matches!(entry.level.as_str(), "ERROR" | "PANIC" | "WARN" | "RAW")
}

/// The log's own line shape, so what is copied matches the file.
fn log_line(e: &LogEntry) -> String {
    if e.level == "RAW" {
        e.message.clone()
    } else {
        format!("[{}] [{}] [{}] {}", e.at, e.level, e.component, e.message)
    }
}

fn for_the_agent(problems: &[LogEntry]) -> String {
    let mut lines = vec![
        "Aurora logged these failures. Find the cause and fix it.".to_string(),
        String::new(),
        "```".to_string(),
    ];
    lines.extend(problems.iter().take(SEND_LIMIT).map(log_line));
    let omitted = problems.len().saturating_sub(SEND_LIMIT);
    if omitted > 0 {
        let word = if omitted == 1 { "entry" } else { "entries" };
        lines.push(format!("… {omitted} older {word} not shown"));
    }
    lines.push("```".to_string());
    lines.join("\n")
}

#[derive(Debug, PartialEq)]
struct Issue {
    heading: String,
    summary: String,
    body: String,
}

/// The agent's append-only report file: one entry per `## ` heading.
fn parse_issues(content: &str) -> Vec<Issue> {
    let mut entries: Vec<(String, Vec<&str>)> = Vec::new();
    for line in content.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            entries.push((heading.trim().to_string(), Vec::new()));
        } else if let Some((_, body)) = entries.last_mut() {
            body.push(line);
        }
    }
    entries
        .into_iter()
        .map(|(heading, body)| {
            let body = body.join("\n").trim().to_string();
            let summary = body
                .lines()
                .find(|l| !l.trim().is_empty())
                .map_or("(empty report)", str::trim)
                .to_string();
            Issue {
                heading,
                summary,
                body,
            }
        })
        .collect()
}

/// "2026-08-13 07:41:02Z · thread `abc`" → when, and which conversation.
fn split_heading(heading: &str) -> (String, String) {
    let mut parts = heading.split('·').map(str::trim);
    let when = parts.next().filter(|w| !w.is_empty()).unwrap_or(heading);
    let thread = parts
        .next()
        .unwrap_or("")
        .trim_start_matches("thread")
        .trim()
        .replace('`', "");
    (when.to_string(), thread)
}

fn bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.0} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

fn local(at: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|t| t.with_timezone(&Local))
}

fn clock(at: &str) -> String {
    local(at).map_or_else(|| "—".into(), |t| t.format("%H:%M:%S").to_string())
}

fn day(at: &str) -> String {
    local(at).map_or_else(String::new, |t| {
        if t.date_naive() == Local::now().date_naive() {
            "Today".into()
        } else {
            t.format("%b %-d").to_string()
        }
    })
}

pub(crate) type SendToAgent = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[derive(Default)]
struct Reads {
    log: Option<Result<LogSnapshot, String>>,
    issues: Option<Result<IssueReport, String>>,
}

pub(crate) struct Diagnostics {
    store: Entity<Store>,
    reads: Reads,
    reading: bool,
    open: Option<String>,
    /// Why clearing did not work.
    clear_error: Option<String>,
    pub send: Option<SendToAgent>,
}

impl Diagnostics {
    pub fn new(store: Entity<Store>) -> Self {
        Self {
            store,
            reads: Reads::default(),
            reading: false,
            open: None,
            clear_error: None,
            send: None,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        self.reading = true;
        cx.notify();
        let host = self.store.read(cx).host.clone();
        cx.spawn(async move |this, cx| {
            // Read apart: failing to read one must not blank the other.
            let log = commands::recent_logs(&*host, READ_LIMIT).await;
            let issues = commands::agent_issues(&*host).await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.reading = false;
                this.reads = Reads {
                    log: Some(log),
                    issues: Some(issues),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn clear(&mut self, what: &'static str, cx: &mut Context<Self>) {
        self.clear_error = None;
        self.open = None;
        let host = self.store.read(cx).host.clone();
        cx.spawn(async move |this, cx| {
            let done = if what == "log" {
                commands::clear_logs(&*host).await
            } else {
                commands::clear_agent_issues(&*host).await
            };
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.clear_error = done.err().map(|e| format!("Could not clear the {what}: {e}"));
                this.reload(cx);
            });
        })
        .detach();
    }

    fn entry_row(
        &self,
        id: String,
        lead: Vec<AnyElement>,
        message: String,
        detail: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = theme::get(cx).clone();
        let open = self.open.as_deref() == Some(id.as_str());
        let page = cx.entity();
        let key = id.clone();
        let toggle = ui::chevron_button(
            SharedString::from(format!("entry-{id}")),
            open,
            "Show the whole entry",
            t.control.xs,
            cx,
        )
        .on_click(move |_, _, cx| {
            let key = key.clone();
            page.update(cx, |this, cx| {
                this.open = if this.open.as_ref() == Some(&key) {
                    None
                } else {
                    Some(key)
                };
                cx.notify();
            });
        });
        let head = div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .child(toggle)
            .children(lead)
            .child(
                div()
                    .flex_1()
                    .min_w(aurora_theme::MENU_WIDTH * 0.6)
                    .truncate()
                    .debug_selector(|| "diag-message".into())
                    .text_role(Role::Name, cx)
                    .child(message),
            );
        let mut out = div().flex().flex_col().gap(t.space.s1).child(head);
        if open {
            let mut lines = detail.into_iter();
            out = out
                .children(lines.next().map(|meta| {
                    div()
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_subtle)
                        .child(meta)
                }))
                .child(
                    div()
                        .w_full()
                        .p(t.space.s3)
                        .rounded(t.radius.md)
                        .bg(t.color.field)
                        .text_role(Role::Code, cx)
                        .text_color(t.color.text_muted)
                        .children(lines),
                );
        }
        out
    }

    fn list(rows: Vec<Div>, id: &'static str, cx: &App) -> impl IntoElement {
        let t = theme::get(cx);
        let list = div()
            .flex()
            .flex_col()
            .gap(t.space.s1)
            .w_full()
            .max_h(theme::BLOCK_MAX_HEIGHT)
            .children(rows);
        // Two lists are made here; each keeps its own place.
        ui::scroll_list(id, list)
    }

    fn reveal(
        &self,
        id: &'static str,
        path: String,
        enabled: bool,
        cx: &App,
    ) -> impl IntoElement {
        ui::button(id, "Show in folder", ui::ButtonKind::Secondary, cx)
            .icon(ui::menu::icon(ui::Name::Folder))
            .disabled(!enabled)
            .on_click(move |_, _, cx| cx.reveal_path(std::path::Path::new(&path)))
    }

    fn clear_button(
        &self,
        id: &'static str,
        (what, title, message, action): (&'static str, &'static str, &'static str, &'static str),
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let page = cx.entity();
        ui::button(id, "Clear", ui::ButtonKind::Danger, cx)
            .icon(ui::menu::icon(ui::Name::Trash))
            .disabled(!enabled)
            .on_click(move |_, window, cx| {
                let page = page.clone();
                ui::confirm(
                    window,
                    cx,
                    ui::Confirm {
                        title: title.into(),
                        message: message.into(),
                        action: action.into(),
                        destructive: true,
                    },
                    move |_, cx| page.update(cx, |this, cx| this.clear(what, cx)),
                );
            })
    }

    pub fn blocks(&mut self, cx: &mut Context<Self>) -> Vec<Block> {
        if self.reads.log.is_none() {
            self.reload(cx);
        }
        vec![
            self.problems_block(cx),
            self.file_block(cx),
            self.issues_block(cx),
        ]
    }

    fn problems_block(&self, cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let snapshot = match &self.reads.log {
            Some(Ok(s)) => Some(s),
            _ => None,
        };
        let problems: Vec<LogEntry> = snapshot
            .map(|s| s.entries.iter().rev().filter(|e| is_problem(e)).cloned().collect())
            .unwrap_or_default();
        let started = snapshot.and_then(|s| {
            s.entries
                .iter()
                .rev()
                .find(|e| e.component == "startup")
                .map(|e| format!("{} {}", day(&e.at), clock(&e.at)))
        });
        let count = problems.len();

        let page = cx.entity();
        let refresh = ui::button(
            "diag-refresh",
            if self.reading { "Reading…" } else { "Refresh" },
            ui::ButtonKind::Secondary,
            cx,
        )
        .loading(self.reading)
        .on_click(move |_, _, cx| page.update(cx, |this, cx| this.reload(cx)));
        let text = problems.iter().map(log_line).collect::<Vec<_>>().join("\n");
        let copy = ui::button("diag-copy", "Copy all", ui::ButtonKind::Secondary, cx)
            .icon(ui::menu::icon(ui::Name::Copy))
            .disabled(count == 0)
            .on_click(move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                ui::toast(window, cx, ui::Tone::Success, "Copied");
            });
        let send = self.send.clone().map(|send| {
            let text = for_the_agent(&problems);
            ui::button("diag-send", "Send to agent", ui::ButtonKind::Primary, cx)
                .icon(ui::menu::icon(ui::Name::Send))
                .disabled(count == 0)
                .on_click(move |_, window, cx| send(text.clone(), window, cx))
        });
        let badge = match (&self.reads.log, count) {
            (Some(Ok(_)), 0) => Some(ui::badge("All clear", ui::Tone::Success, cx).into_any_element()),
            (Some(Ok(_)), n) => {
                let words = format!("{n} {}", if n == 1 { "problem" } else { "problems" });
                Some(ui::badge(words, ui::Tone::Danger, cx).into_any_element())
            }
            _ => None,
        };

        let mut head = setting("Failures")
            .words("log error crash failure diagnostics copy send to agent refresh")
            .control(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space.s2)
                    .children(badge)
                    .child(refresh)
                    .child(copy)
                    .children(send),
            )
            .stacked();
        head = match &self.reads.log {
            None => head.hint("Reading the log…"),
            Some(Err(error)) => head.problem(Some(format!("Could not read the log: {error}"))),
            Some(Ok(_)) if count == 0 => head.hint("Nothing has failed."),
            Some(Ok(_)) => head,
        };
        let description = match started {
            Some(at) => format!("Since this window opened at {at}."),
            None => "Newest first.".to_string(),
        };
        let mut block = Block::new("Recent problems")
            .description(description)
            .row(head, cx);

        if count > 0 {
            let rows: Vec<Div> = problems
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    let (tone, level) = match entry.level.as_str() {
                        "PANIC" | "ERROR" => (ui::Tone::Danger, entry.level.clone()),
                        "WARN" => (ui::Tone::Warning, entry.level.clone()),
                        // A torn line is not a level.
                        _ => (ui::Tone::Neutral, "UNPARSED".to_string()),
                    };
                    let lead = vec![
                        ui::badge(level, tone, cx).into_any_element(),
                        div()
                            // A long component name gives way to the message;
                            // the opened entry names it in full.
                            .min_w_0()
                            .max_w(aurora_theme::MENU_WIDTH * 1.25)
                            .truncate()
                            .debug_selector(|| "diag-when".into())
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_subtle)
                            .child(format!("{}  {}", clock(&entry.at), entry.component))
                            .into_any_element(),
                    ];
                    let mut detail =
                        vec![format!("{} · {} · {}", day(&entry.at), entry.at, entry.component)];
                    // Stored `\n` escapes are put back: a stack trace on one
                    // line is not a stack trace.
                    detail.extend(entry.message.split("\\n").map(str::to_string));
                    self.entry_row(
                        format!("log-{index}"),
                        lead,
                        entry.message.clone(),
                        detail,
                        cx,
                    )
                })
                .collect();
            let truncated = snapshot.is_some_and(|s| s.truncated);
            let list = Self::list(rows, "diag-problems", cx);
            let note = truncated.then(|| {
                div()
                    .text_role(Role::Help, cx)
                    .text_color(t.color.text_subtle)
                    .child(format!(
                        "Older entries exist than the {READ_LIMIT} read here; open the file for the rest."
                    ))
            });
            let body = div()
                .flex()
                .flex_col()
                .gap(t.space.s2)
                .px(t.space.s4)
                .py(t.space.s3)
                .child(list)
                .children(note);
            block = block.line("log entries errors warnings panic stack trace", body);
        }
        block
    }

    fn file_block(&self, cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let snapshot = match &self.reads.log {
            Some(Ok(s)) => Some(s.clone()),
            _ => None,
        };
        let path = snapshot.as_ref().map(|s| s.path.clone()).unwrap_or_default();
        let size = bytes(snapshot.as_ref().map_or(0, |s| s.bytes));
        let show = self.reveal("diag-show-log", path.clone(), !path.is_empty(), cx);
        let clear = self.clear_button(
            "diag-clear-log",
            (
                "log",
                "Clear the log?",
                "Every recorded failure is deleted. This cannot be undone.",
                "Clear the log",
            ),
            snapshot.is_some(),
            cx,
        );
        Block::new("Log file")
            .row(
                setting("Location")
                    .words("path folder open reveal explorer aurora.log")
                    .hint(if path.is_empty() { "Resolving…".to_string() } else { ui::path_words(&path) })
                    .control(show),
                cx,
            )
            .row(
                setting("Size")
                    .words("rotation size bytes aurora.log.1 backup")
                    .hint("A new file starts at 5 MB. One old one is kept.")
                    .control(div().text_color(t.color.text_muted).child(size)),
                cx,
            )
            .row(
                setting("Clear the log")
                    .words("delete empty reset wipe logs")
                    .hint("The old file is deleted too.")
                    .control(clear)
                    .problem(self.clear_error.clone()),
                cx,
            )
    }

    fn issues_block(&self, cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let report = match &self.reads.issues {
            Some(Ok(r)) => Some(r.clone()),
            _ => None,
        };
        // The file is append-only, so the newest entry is the last one.
        let mut entries = report
            .as_ref()
            .map(|r| parse_issues(&r.content))
            .unwrap_or_default();
        entries.reverse();
        let exists = report.as_ref().is_some_and(|r| r.exists);
        let path = report.as_ref().map(|r| r.path.clone()).unwrap_or_default();

        let badge = report.as_ref().map(|_| match entries.len() {
            0 => ui::badge("None", ui::Tone::Success, cx).into_any_element(),
            n => {
                let words = format!("{n} {}", if n == 1 { "report" } else { "reports" });
                ui::badge(words, ui::Tone::Warning, cx).into_any_element()
            }
        });
        let mut head = setting("Reports")
            .words("agent report aurora issue bug feedback tool wrong")
            .control(div().flex().children(badge));
        head = match &self.reads.issues {
            None => head.hint("Reading…"),
            Some(Err(error)) => head.problem(Some(format!("Could not read the reported issues: {error}"))),
            Some(Ok(_)) if entries.is_empty() => head.hint("Nothing reported."),
            Some(Ok(_)) => head,
        };
        let mut block = Block::new("Reported by the agent")
            .description("Faults in Aurora that the agent ran into.")
            .row(head, cx);

        if !entries.is_empty() {
            let rows: Vec<Div> = entries
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    let (when, thread) = split_heading(&entry.heading);
                    let lead = vec![div()
                        .flex_none()
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_subtle)
                        .child(when.clone())
                        .into_any_element()];
                    let meta = if thread.is_empty() {
                        when
                    } else {
                        format!("{when} · conversation {thread}")
                    };
                    // Shown as written.
                    let mut detail = vec![meta];
                    detail.extend(entry.body.lines().map(str::to_string));
                    self.entry_row(
                        format!("issue-{index}"),
                        lead,
                        entry.summary.clone(),
                        detail,
                        cx,
                    )
                })
                .collect();
            let body = div()
                .px(t.space.s4)
                .py(t.space.s3)
                .child(Self::list(rows, "diag-issues", cx));
            block = block.line("agent reports", body);
        }

        let show = self.reveal("diag-show-issues", path.clone(), exists, cx);
        let clear = self.clear_button(
            "diag-clear-issues",
            (
                "reports",
                "Clear the agent's reports?",
                "Every report is deleted. This cannot be undone.",
                "Clear reports",
            ),
            exists,
            cx,
        );
        block
            .row(
                setting("Reports file")
                    .words("path folder reveal aurora-issues.md reports location")
                    .hint(if path.is_empty() {
                        "Made with the first report.".to_string()
                    } else {
                        ui::path_words(&path)
                    })
                    .control(show),
                cx,
            )
            .row(
                setting("Clear reports")
                    .words("delete reset wipe agent reports issues")
                    .control(clear),
                cx,
            )
    }
}

#[cfg(test)]
mod tests {
    // By name: `super::*` would bring GPUI's own `test` macro.
    use super::{bytes, for_the_agent, parse_issues, split_heading, LogEntry, SEND_LIMIT};

    #[test]
    fn splits_the_report_file_into_entries() {
        let issues = parse_issues(
            "# Title\n## 2026-08-13 07:41:02Z · thread `abc`\n\nThe tool said yes.\nIt did nothing.\n## later\n",
        );
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].summary, "The tool said yes.");
        assert_eq!(issues[1].summary, "(empty report)");
        assert_eq!(
            split_heading(&issues[0].heading),
            ("2026-08-13 07:41:02Z".to_string(), "abc".to_string())
        );
    }

    #[test]
    fn what_is_sent_is_capped_and_says_so() {
        let entry = |n| LogEntry {
            at: "t".into(),
            level: "ERROR".into(),
            component: "api".into(),
            message: format!("m{n}"),
        };
        let many: Vec<_> = (0..SEND_LIMIT + 2).map(entry).collect();
        let text = for_the_agent(&many);
        assert!(text.contains("[t] [ERROR] [api] m0"));
        assert!(text.contains("… 2 older entries not shown"));
        assert!(!text.contains(&format!("m{}", SEND_LIMIT)));
        assert_eq!(bytes(2048), "2 KB");
    }
}

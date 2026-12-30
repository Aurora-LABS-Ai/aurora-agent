//! What is said between replies: a sub-agent's report (`AgentReportCard.tsx`),
//! a notice from Aurora itself (`NoticeCard.tsx`) and the marker where the
//! context was summarised (`CompactionCard.tsx`).

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::{icon, Name};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// A report as the person reads it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Report {
    /// What the agent wrote, summary first. Markdown.
    pub body: String,
    /// "1m 31s · 12 tool calls · 8421 tokens", when the report carried it.
    pub meta: Option<String>,
    /// "finished", "failed", "stopped", "message" or "question"; `None` for a
    /// saved chat, which keeps the words and not how it went.
    pub word: Option<&'static str>,
}

fn attribute<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let rest = head.split_once(&format!(" {name}=\""))?.1;
    Some(rest.split_once('"')?.0)
}

/// The model reads the whole envelope; the person reads what the agent wrote
/// (`report-body.ts`).
pub(crate) fn report(detail: &str) -> Report {
    let text = detail.trim();
    let enveloped = text.starts_with("<subagent_report") || text.starts_with("<subagent_message");
    let (head, mut rest) = match text.split_once('>') {
        Some((head, rest)) if enveloped => (head, rest.trim()),
        _ => ("", text),
    };
    for end in ["</subagent_report>", "</subagent_message>"] {
        rest = rest.strip_suffix(end).unwrap_or(rest).trim_end();
    }
    let outcome = attribute(head, "outcome");
    let word = match attribute(head, "status") {
        _ if attribute(head, "waiting") == Some("true") => Some("question"),
        Some("completed") => Some("finished"),
        Some("failed") => Some("failed"),
        Some("killed") => Some("stopped"),
        _ if head.starts_with("<subagent_message") => Some("message"),
        _ => None,
    };
    let mut lines = rest.lines().peekable();
    let mut meta = None;
    if enveloped {
        if let Some(first) = lines.next_if(|line| line.starts_with("Sub-agent ")) {
            meta = first
                .split_once(" after ")
                .map(|(_, rest)| rest.trim_end_matches('.').to_string());
        }
    }
    let (mut summary, mut changed, mut body) = (None, None, Vec::new());
    // Past the label everything is the agent's own, kept as written.
    let mut own = !enveloped;
    for line in lines {
        if enveloped
            && [
                "Transcript:",
                "To continue this agent",
                "It cannot ask the user. Answer it with send_message",
                "This is a conversation reply, not a new work report.",
            ]
            .iter()
            .any(|machinery| line.starts_with(machinery))
        {
            continue;
        }
        if !own {
            if matches!(line.trim(), "Report:" | "Last message:") {
                own = true;
                continue;
            }
            if line.starts_with("Outcome:") {
                continue;
            }
            if let Some(said) = line.strip_prefix("Summary:").filter(|_| summary.is_none()) {
                summary = Some(said.trim().to_string());
                continue;
            }
            if let Some(said) = line.strip_prefix("Changed files:").filter(|_| changed.is_none()) {
                changed = Some(said.trim().to_string());
                continue;
            }
        }
        body.push(line);
    }
    let lead = match outcome {
        Some("partial") => "Partial. ",
        Some("blocked") => "Blocked. ",
        _ => "",
    };
    let body = body.join("\n");
    let body = [
        summary.map(|s| format!("{lead}{s}")),
        changed.map(|files| format!("Changed files: {files}")),
        Some(body.trim().to_string()).filter(|b| !b.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n\n");
    Report { body, meta, word }
}

/// Whether a report is longer than its closed card shows.
pub(crate) fn folds(body: &str) -> bool {
    body.lines().filter(|line| !line.trim().is_empty()).count() > 3 || body.chars().count() > 260
}

/// The report's soft-filled card: who and how on one row, the words under it.
/// The row opens and closes it when the words do not fit.
pub(crate) fn report_card(
    id: &str,
    name: &str,
    report: &Report,
    words: AnyElement,
    open: bool,
    width: Pixels,
    toggle: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let (color, space) = (t.color, t.space);
    let reply_size = t.roles.get(Role::Reply).size;
    let foldable = folds(&report.body);
    let dot = match report.word {
        Some("failed") => color.removed,
        Some("finished") => color.added_quiet,
        _ => color.text_subtle,
    };
    let head = div()
        .id(SharedString::from(format!("report-head:{id}")))
        .flex()
        .items_center()
        .gap(space.s2)
        .text_role(Role::Quiet, cx)
        .text_color(color.text_subtle)
        .child(div().size(space.s1h).flex_none().rounded(t.radius.pill).bg(dot))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_role(Role::Name, cx)
                .font_weight(t.roles.get(Role::Section).weight)
                .text_color(color.text)
                .child(name.to_string()),
        )
        .children(report.word.map(|word| {
            div()
                .flex_none()
                .when(word == "failed", |this| this.text_color(color.removed))
                .child(word)
        }))
        .child(div().flex_1())
        .children(report.meta.clone().map(|meta| div().min_w_0().truncate().child(meta)))
        .when(foldable, |head| {
            head.cursor_pointer()
                .child(
                    aurora_ui::chevron(SharedString::from(format!("arrow:{id}")), open),
                )
                .on_click(move |_, window, cx| toggle(window, cx))
        });
    // Three lines closed; open, the height every opened step stops at.
    let height = if open && foldable {
        theme::BLOCK_MAX_HEIGHT
    } else {
        reply_size * 4.8
    };
    div()
        .debug_selector({
            let id = id.to_string();
            move || format!("report-{id}")
        })
        .w(width)
        .flex()
        .flex_col()
        .gap(space.s1h)
        .px(space.s3)
        .py(space.s2)
        .rounded(t.radius.md)
        .bg(color.card)
        .child(head)
        .child(
            div()
                .relative()
                .child(
                    div()
                        .id(SharedString::from(format!("report-text:{id}")))
                        .max_h(height)
                        .map(|this| {
                            if open && foldable {
                                this.overflow_y_scroll()
                            } else {
                                this.overflow_hidden()
                            }
                        })
                        .child(words),
                )
                // Closed, the words fade out rather than being cut through.
                .when(foldable && !open, |this| {
                    this.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .w_full()
                            .h(reply_size * 1.8)
                            .bg(linear_gradient(
                                180.0,
                                linear_color_stop(color.card.opacity(0.0), 0.0),
                                linear_color_stop(color.card, 1.0),
                            )),
                    )
                }),
        )
        .into_any_element()
}

/// Aurora's own voice about the run: a warning mark and the words, in full.
pub(crate) fn notice(id: &str, text: &str, width: Pixels, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    div()
        .debug_selector({
            let id = id.to_string();
            move || format!("notice-{id}")
        })
        .w(width)
        .flex()
        .items_start()
        .gap(t.space.s2)
        .px(t.space.s3)
        .py(t.space.s2)
        .rounded(t.radius.md)
        .bg(t.color.warning_wash)
        .border(theme::stroke::HAIRLINE)
        .border_color(t.color.warning_line)
        .text_role(Role::Help, cx)
        .child(
            icon(Name::Alert)
                .size(theme::icon::MD)
                .flex_none()
                .text_color(t.color.warning),
        )
        .child(div().flex_1().min_w_0().child(text.trim().to_string()))
        .into_any_element()
}

/// "Context compacted · 198k → 64k", between two hairlines.
pub(crate) fn compaction_words(sizes: &str) -> String {
    let sizes = sizes.trim().trim_end_matches(" tokens");
    // A chat whose sizes were not kept says only that it happened.
    if sizes.is_empty() || sizes.starts_with("0k") || sizes.ends_with(" 0k") {
        "Context compacted".into()
    } else {
        format!("Context compacted \u{00b7} {sizes}")
    }
}

pub(crate) fn compaction(id: &str, sizes: &str, width: Pixels, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    let rule = || div().flex_1().h(theme::stroke::HAIRLINE).bg(t.color.border);
    div()
        .debug_selector({
            let id = id.to_string();
            move || format!("compaction-{id}")
        })
        .w(width)
        .flex()
        .items_center()
        .gap(t.space.s2)
        .py(t.space.s1)
        .text_role(Role::Quiet, cx)
        .text_color(t.color.text_subtle)
        .child(rule())
        .child(compaction_words(sizes))
        .child(rule())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{compaction_words, folds, report};

    #[test]
    fn a_report_reads_as_what_the_agent_wrote() {
        let envelope = "<subagent_report agent=\"scout (agent_1)\" type=\"explore\" status=\"completed\" outcome=\"partial\">\nSub-agent \"Find the login flow\" completed after 1m 31s \u{00b7} 12 tool calls \u{00b7} 8421 tokens.\nOutcome: partial\nSummary: Login is in src/auth.ts:42.\nChanged files: src/auth.ts\n\nReport:\n## Found\nSummary: a heading of its own\n\nTranscript: C:/x/conversation.jsonl\nTo continue this agent with more work, call send_message.\n</subagent_report>";
        let read = report(envelope);
        assert_eq!(read.word, Some("finished"));
        assert_eq!(read.meta.as_deref(), Some("1m 31s \u{00b7} 12 tool calls \u{00b7} 8421 tokens"));
        assert_eq!(
            read.body,
            "Partial. Login is in src/auth.ts:42.\n\nChanged files: src/auth.ts\n\n## Found\nSummary: a heading of its own"
        );
        // A saved chat keeps only the words.
        let saved = report("Login is in src/auth.ts.");
        assert_eq!((saved.body.as_str(), saved.word), ("Login is in src/auth.ts.", None));
        assert!(!folds(&saved.body));
        assert!(folds(&read.body));
    }

    #[test]
    fn a_compaction_says_the_sizes_when_it_has_them() {
        assert_eq!(compaction_words("198k \u{2192} 64k tokens"), "Context compacted \u{00b7} 198k \u{2192} 64k");
        assert_eq!(compaction_words("0k \u{2192} 0k tokens"), "Context compacted");
    }
}

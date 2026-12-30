//! Under a reply: when it started, how long it took, Copy and Retry, and what
//! it did (`MessageBubble.tsx`, `.agw-msg-foot`).

use aurora_chat_model::Item;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::Name;
use chrono::{Datelike as _, Local, TimeZone as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::TranscriptView;
use crate::copy::copy_button;
use crate::work_log::card::CardState;
use crate::work_log::entries::Entry;
use crate::work_log::header::worked;
use crate::work_log::model::Row;
use crate::work_log::summary::{summarize, token_count, Summary};

/// "2:14 PM" today, with the date from another day, and the year from another
/// year (`formatReplyTime`).
fn reply_time(at_ms: i64) -> Option<String> {
    let at = Local.timestamp_millis_opt(at_ms).single()?;
    let now = Local::now();
    let time = at.format("%-I:%M %p");
    Some(if at.date_naive() == now.date_naive() {
        time.to_string()
    } else if at.year() == now.year() {
        format!("{}, {time}", at.format("%b %-d"))
    } else {
        format!("{}, {time}", at.format("%b %-d, %Y"))
    })
}

/// The reply that ends at one entry: what Copy takes, and its turn.
struct Reply {
    text: Option<String>,
    /// The entry of the message that opened the turn.
    opener: Option<usize>,
}

impl TranscriptView {
    fn reply_ending_at(&self, at: usize) -> Option<Reply> {
        let ends_turn = self
            .entries
            .get(at + 1)
            .is_none_or(|next| matches!(next, Entry::User { .. }));
        if !ends_turn || (self.chat.running && at + 1 == self.entries.len()) {
            return None;
        }
        if matches!(self.entries.get(at), Some(Entry::User { .. })) {
            return None;
        }
        let opener = self.entries[..=at]
            .iter()
            .rposition(|entry| matches!(entry, Entry::User { .. }));
        let mut parts: Vec<&str> = Vec::new();
        for entry in &self.entries[opener.map_or(0, |at| at + 1)..=at] {
            let rows: &[Row] = match entry {
                Entry::Row(row) => std::slice::from_ref(row),
                Entry::Section { rows, .. } => rows,
                _ => continue,
            };
            parts.extend(rows.iter().filter_map(|row| match row {
                Row::Content { text, .. } => Some(text.as_str()),
                _ => None,
            }));
        }
        Some(Reply {
            text: (!parts.is_empty()).then(|| parts.join("\n\n")),
            opener,
        })
    }

    /// Kept per turn: an edit's lines are too much to count every frame.
    fn summary_of(&mut self, opener: usize, at: usize) -> Option<&Summary> {
        let Some(Entry::User { id, .. }) = self.entries.get(opener) else {
            return None;
        };
        let id = id.clone();
        if !self.summaries.contains_key(&id) {
            let mut tokens = 0;
            let mut estimated = false;
            let mut inside = false;
            for item in &self.chat.items {
                match item {
                    Item::User { id: other, started_at, ended_at, .. } => {
                        if *other == id {
                            inside = true;
                        } else if inside && started_at.is_some() && ended_at.is_some() {
                            break;
                        }
                    }
                    Item::Request { output_tokens, estimated: guess, .. } if inside => {
                        tokens += u64::from(*output_tokens);
                        estimated |= *guess;
                    }
                    _ => {}
                }
            }
            let mut rows: Vec<&Row> = Vec::new();
            for entry in &self.entries[opener + 1..=at] {
                match entry {
                    Entry::Row(row) => rows.push(row),
                    Entry::Section { rows: inside, .. } => rows.extend(inside),
                    Entry::Card { work, .. } => rows.extend(work),
                    _ => {}
                }
            }
            let summary = summarize(rows, tokens, estimated);
            self.summaries.insert(id.clone(), summary);
        }
        self.summaries.get(&id)?.as_ref()
    }

    pub(super) fn footer(
        &mut self,
        at: usize,
        resting: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let reply = self.reply_ending_at(at)?;
        let key = self.entries.get(at)?.key();
        let times = reply.opener.and_then(|opener| match &self.entries[opener] {
            Entry::User { started_ms, ended_ms, .. } => Some((*started_ms, *ended_ms)),
            _ => None,
        });
        let (started, ended) = times.unwrap_or((None, None));
        let took = started
            .zip(ended)
            .map(|(from, to)| to - from)
            .filter(|ms| *ms > 0)
            .map(worked);
        let summary = match reply.opener.filter(|_| self.options.turn_summary) {
            Some(opener) => self.summary_of(opener, at).map(|summary| summary_line(summary, cx)),
            None => None,
        }
        .flatten();
        let again = self.retry_of(at).filter(|_| {
            // A failed reply's own box carries its Retry.
            !matches!(self.entries[at], Entry::Error { .. })
        });
        if reply.text.is_none() && took.is_none() && summary.is_none() {
            return None;
        }
        let time = started
            .filter(|_| self.options.timestamps)
            .and_then(reply_time);
        let again = again.map(|event| {
            let size = theme::get(cx).control.sm;
            let button = aurora_ui::icon_button(
                SharedString::from(format!("retry:{key}")),
                Name::Retry,
                "Retry",
                size,
                cx,
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())));
            let key = key.clone();
            div()
                .debug_selector(move || format!("retry-{key}"))
                .child(button)
        });
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let fact = |name: &str, words: String| {
            let id = format!("{name}-{key}");
            div()
                .debug_selector(move || id.clone())
                .flex_none()
                .whitespace_nowrap()
                .text_role(Role::Quiet, cx)
                .text_color(color.text_subtle)
                .child(words)
        };
        let actions = div()
            .flex()
            .items_center()
            .gap(space.s2)
            .opacity(resting)
            .hover(|this| this.opacity(1.))
            .children(time.map(|time| fact("reply-time", time)))
            .children(took.map(|took| fact("reply-worked", format!("Worked {took}"))))
            .child(
                div()
                    .flex()
                    .children(reply.text.map(|text| {
                        copy_button(
                            SharedString::from(format!("copy-reply:{key}")),
                            text.into(),
                            window,
                            cx,
                        )
                    }))
                    .children(again),
            );
        let t = theme::get(cx);
        let space = t.space;
        let foot = div()
            .mt(space.s1)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(space.s4)
            .gap_y(space.s1)
            .child(actions)
            .children(summary);
        // While the turn's card closes, the footer opens with it, from the
        // room that stood under the line: all at once it pushed the page up
        // before the card had given any back.
        let closing = self.entries[..at]
            .iter()
            .rev()
            .find_map(|entry| match entry {
                Entry::Card { key, .. } => Some(self.cards.get(key).and_then(CardState::closing)),
                Entry::User { .. } => Some(None),
                _ => None,
            })
            .flatten();
        Some(match closing {
            Some(along) => {
                let full = space.s1 + theme::get(cx).control.sm.height;
                div()
                    .h(space.s3 + (full - space.s3) * along)
                    .overflow_hidden()
                    .opacity(along)
                    .child(foot)
                    .into_any_element()
            }
            None => foot.into_any_element(),
        })
    }
}

/// "3 files changed +148 −11 · 3 commands · 1,503 tokens generated". Parts that
/// are nothing are left out.
fn summary_line(summary: &Summary, cx: &App) -> Option<AnyElement> {
    let t = theme::get(cx);
    let color = t.color;
    let plural = |n: usize, one: &str, many: &str| {
        format!("{n} {}", if n == 1 { one } else { many })
    };
    let mut parts: Vec<Div> = Vec::new();
    if summary.files > 0 {
        let words = plural(summary.files, "file changed", "files changed");
        parts.push(
            div()
                .flex()
                .gap(t.space.s1)
                .child(words)
                .when(summary.added > 0, |this| {
                    this.child(div().text_color(color.added).child(format!("+{}", summary.added)))
                })
                .when(summary.removed > 0, |this| {
                    this.child(
                        div()
                            .text_color(color.removed)
                            .child(format!("\u{2212}{}", summary.removed)),
                    )
                }),
        );
    }
    if summary.commands > 0 {
        parts.push(div().child(plural(summary.commands, "command", "commands")));
    }
    if summary.output_tokens > 0 {
        let about = if summary.estimated { "~" } else { "" };
        let count = token_count(summary.output_tokens);
        parts.push(div().child(format!("{about}{count} tokens generated")));
    }
    if parts.is_empty() {
        return None;
    }
    let mut line = div()
        .debug_selector(|| "turn-summary".into())
        .flex()
        .flex_wrap()
        .justify_end()
        .ml_auto()
        .gap(t.space.s2)
        .text_role(Role::Quiet, cx)
        .text_color(color.text_subtle);
    for (number, part) in parts.into_iter().enumerate() {
        if number > 0 {
            line = line.child(div().text_color(color.border_strong).child("\u{00b7}"));
        }
        line = line.child(part);
    }
    Some(line.into_any_element())
}

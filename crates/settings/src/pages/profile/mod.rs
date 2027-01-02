//! Profile: what this computer has used, from the engine's usage ledger, as a
//! board of figures, charts and lists, and "Copy as image" (`share.rs`).

mod board;
mod chart;
pub(crate) mod data;
mod ledger;
mod rhythm;
mod rows;
mod share;
mod tiles;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use chrono::Local;
use gpui_kit::*;

use self::data::{count, percent, tokens, Metric, Range, UsageStats};
use crate::commands;
use crate::store::Store;

fn name(stats: &UsageStats) -> String {
    if stats.user_name.is_empty() {
        "You".to_string()
    } else {
        stats.user_name.clone()
    }
}

/// The four figures of the copied picture, as `(label, value)`.
fn headline(stats: &UsageStats) -> [(&'static str, String); 4] {
    let billed = stats.lifetime_input_tokens + stats.lifetime_output_tokens;
    [
        ("Billed tokens", tokens(billed)),
        ("Cache reads", tokens(stats.lifetime_cache_read_tokens)),
        ("Requests", count(stats.total_requests)),
        (
            "Cost at list prices",
            if stats.cost.priced_requests > 0 {
                data::usd(stats.cost.usd)
            } else {
                "—".into()
            },
        ),
    ]
}

pub(crate) struct Profile {
    store: Entity<Store>,
    stats: Option<UsageStats>,
    error: Option<String>,
    reading: bool,
    /// Usage changed while a read was running.
    again: bool,
    /// "Copy as image": being drawn, and how the last one went.
    copying: bool,
    copied: Option<Result<(), String>>,
    pub(crate) range: Range,
    metric: Metric,
    /// The chart slot the arrow keys have reached.
    at: Option<usize>,
    chart: FocusHandle,
    list: &'static str,
    all: bool,
    /// The column sorted by and whether smallest comes first; `None` is the
    /// list's own order.
    pub(crate) sort: Option<(usize, bool)>,
    /// The row that is open, by id.
    pub(crate) open: Option<String>,
    filter: Entity<ui::InputState>,
}

impl Profile {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Filter"));
        cx.subscribe(&filter, |_, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let events = store.read(cx).host.events(commands::USAGE_UPDATED);
        cx.spawn(async move |this, cx| {
            while events.recv().await.is_ok() {
                // Only once it has been looked at.
                let applied = this.update(cx, |this: &mut Self, cx| {
                    if this.stats.is_some() {
                        this.reload(cx);
                    }
                });
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            store,
            stats: None,
            error: None,
            reading: false,
            again: false,
            copying: false,
            copied: None,
            range: Range::Days,
            metric: Metric::Tokens,
            at: None,
            chart: cx.focus_handle(),
            list: "models",
            all: false,
            sort: None,
            open: None,
            filter,
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            self.again = true;
            return;
        }
        self.reading = true;
        let host = self.store.read(cx).host.clone();
        cx.spawn(async move |this, cx| {
            let read = commands::usage_stats(&*host).await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.reading = false;
                // A failed refresh keeps what is on screen.
                match read {
                    Ok(stats) => {
                        this.stats = Some(stats);
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e),
                }
                if std::mem::take(&mut this.again) {
                    this.reload(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether there is usage to show.
    #[cfg(test)]
    pub(crate) fn read(&self) -> bool {
        self.stats.is_some()
    }

    /// What is said when usage could not be read: in place of the board the
    /// first time, above the last read after that.
    pub(crate) fn problem(&self) -> Option<String> {
        let why = self.error.as_ref()?;
        Some(if self.stats.is_some() {
            format!("Couldn't refresh usage stats: {why}. Showing the last read.")
        } else {
            format!("Usage stats are unavailable right now: {why}")
        })
    }

    /// The whole page.
    pub fn view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.stats.is_none() && self.error.is_none() {
            self.reload(cx);
        }
        let t = theme::get(cx).clone();
        let Some(stats) = self.stats.clone() else {
            return match self.problem() {
                Some(why) => {
                    let retry = ui::button("profile-retry", "Try again", ui::ButtonKind::Secondary, cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.error = None;
                            this.reload(cx);
                            cx.notify();
                        }));
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(t.space.s2)
                        .child(ui::inline_error(why, cx))
                        .child(retry)
                        .into_any_element()
                }
                None => board::nothing("Reading your usage…", cx).into_any_element(),
            };
        };

        let today = Local::now().date_naive();
        let figures = tiles::tiles(&stats, today);
        let figures = board::line(cx).children(
            figures
                .iter()
                .enumerate()
                .map(|(at, tile)| tiles::tile(at, tile, cx)),
        );
        let wide = theme::PANEL_MIN_WIDTH * 1.5;
        let narrow = theme::PANEL_MIN_WIDTH;
        let activity = board::place(self.activity_panel(&stats, cx), 2.0, wide);
        let models = board::place(self.top_models_panel(&stats, cx), 1.0, narrow);
        let rhythm = board::place(rhythm::rhythm_panel(&stats, cx), 1.0, narrow);
        let tools = board::place(self.top_tools_panel(&stats, cx), 1.0, narrow);
        let mix = board::place(self.mix_panel(&stats, cx), 1.0, narrow);
        let not_copied = match &self.copied {
            Some(Err(why)) => Some(ui::inline_error(format!("Not copied: {why}"), cx)),
            _ => None,
        };

        div()
            .flex()
            .flex_col()
            .gap(t.space.s3)
            .child(self.head(&stats, cx))
            .children(self.problem().map(|why| ui::inline_error(why, cx)))
            .children(not_copied)
            .child(figures)
            .child(board::line(cx).child(activity).child(models))
            .child(board::line(cx).child(rhythm).child(tools).child(mix))
            .child(self.ledger_panel(&stats, cx))
            .into_any_element()
    }

    /// Whose usage this is and since when, and the picture to share.
    fn head(&self, stats: &UsageStats, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx).clone();
        let who = name(stats);
        let initial: String = who
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default();
        let plural = |n: u64, one: &'static str, many: &'static str| if n == 1 { one } else { many };
        let mut since = String::new();
        if let Some(first) = stats.days.first().and_then(|d| data::day_of(&d.date)) {
            since = format!("Since {} · ", first.format("%b %-d, %Y"));
        }
        let active = stats.days.len() as u64;
        since.push_str(&format!(
            "{} active {} · {} {}",
            count(active),
            plural(active, "day", "days"),
            count(stats.total_threads),
            plural(stats.total_threads, "chat", "chats")
        ));

        let page = cx.entity();
        let copy = ui::button("copy-image", "Copy as image", ui::ButtonKind::Secondary, cx)
            .icon(ui::menu::icon(ui::Name::Copy))
            .disabled(self.copying)
            .loading(self.copying)
            .on_click(move |_, _, cx| page.update(cx, |this, cx| this.copy_image(cx)));
        let copied = matches!(self.copied, Some(Ok(()))).then(|| {
            div()
                .text_role(Role::Quiet, cx)
                .text_color(t.color.text_subtle)
                .child("Copied.")
        });

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(t.space.s3)
            .child(
                // A long name is cut short before the button goes under it.
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .min_w(theme::MENU_WIDTH)
                    .gap(t.space.s3)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(t.control.xl.height)
                            .rounded(t.radius.pill)
                            .bg(t.color.accent_soft)
                            .text_role(Role::Group, cx)
                            .text_color(t.color.text)
                            .child(initial),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_role(Role::Section, cx)
                                    .text_color(t.color.text)
                                    .child(who),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_role(Role::Quiet, cx)
                                    .text_color(t.color.text_subtle)
                                    .child(since),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s2)
                    .children(copied)
                    .child(copy),
            )
    }

    /// Draw the card off the window's thread and put it on the clipboard.
    fn copy_image(&mut self, cx: &mut Context<Self>) {
        let Some(stats) = &self.stats else {
            return;
        };
        if self.copying {
            return;
        }
        self.copying = true;
        self.copied = None;
        let today = Local::now().date_naive();
        let card = share::Card {
            name: name(stats),
            date: today.format("%b %-d, %Y").to_string(),
            facts: headline(stats)
                .into_iter()
                .map(|(label, value)| (value, label.to_lowercase()))
                .collect(),
            bars: data::bars(&stats.days, Range::Days, today),
        };
        let color = theme::get(cx).color;
        let colours = share::Colours {
            ground: color.conversation,
            text: color.text,
            quiet: color.text_subtle,
            accent: color.accent,
            line: color.border,
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let drawn = cx
                .background_executor()
                .spawn(async move { share::png(&share::svg(&card, colours)) })
                .await;
            // Fails only once the page is gone.
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.copying = false;
                this.copied = Some(drawn.map(|png| {
                    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                        ImageFormat::Png,
                        png,
                    )));
                }));
                cx.notify();
            });
        })
        .detach();
    }

    /// What the billed tokens are made of, and how much of them has a model
    /// to its name.
    fn mix_panel(&self, stats: &UsageStats, cx: &App) -> Div {
        let t = theme::get(cx);
        let (input, output) = (stats.lifetime_input_tokens, stats.lifetime_output_tokens);
        let billed = input + output;
        if billed == 0 {
            return board::panel(
                "Where it comes from",
                "",
                None,
                board::nothing("Nothing billed yet.", cx),
                cx,
            );
        }
        // One colour in two strengths; the names beside them say which is which.
        let (full, light) = (
            t.color.accent,
            t.color.accent.opacity(theme::opacity::FAINT),
        );
        let part = |title: &'static str, parts: [(&'static str, u64); 2]| {
            let whole = parts[0].1 + parts[1].1;
            let figure = |n: u64| format!("{} · {}%", tokens(n), percent(n, whole));
            div()
                .flex()
                .flex_col()
                .gap(t.space.s2)
                .child(
                    div()
                        .text_role(Role::Quiet, cx)
                        .text_color(t.color.text_subtle)
                        .child(title),
                )
                .child(board::split(&[(parts[0].1, full), (parts[1].1, light)], cx))
                .child(board::key(full, parts[0].0, figure(parts[0].1), cx))
                .child(board::key(light, parts[1].0, figure(parts[1].1), cx))
        };

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.space.s4)
            .child(part("In and out", [("Input", input), ("Output", output)]));
        if stats.unattributed.requests > 0 {
            let unnamed = stats.unattributed.tokens.min(billed);
            body = body.child(part(
                "Which model answered",
                [
                    ("Recorded, in the lists", billed - unnamed),
                    ("Before Aurora saved it", unnamed),
                ],
            ));
        }
        let providers = self.provider_names(cx);
        let (gone, requests) =
            rows::provider_rows(&stats.requests_by_provider, &providers, str::to_string).1;
        if gone > 0 {
            body = body.child(
                div()
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_subtle)
                    .child(format!(
                        "{gone} removed {} · {} requests",
                        if gone == 1 { "provider" } else { "providers" },
                        count(requests)
                    )),
            );
        }
        board::panel(
            format!("Where {} comes from", tokens(billed)),
            "Billed tokens",
            None,
            body,
            cx,
        )
    }
}

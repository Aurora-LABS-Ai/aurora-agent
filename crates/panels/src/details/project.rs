//! One project's numbers: totals, models, requests by provider, the longest
//! turns, tools and conversations.
use aurora_theme::{Role, TextRole};
use super::{failed, format, heading, note, page};
use crate::OpenChat;
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Conversation {
    thread_id: String,
    title: String,
    updated_at: String,
    turns: u64,
    active_ms: f64,
    model: Option<String>,
    archived: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LongTurn {
    thread_id: String,
    thread_title: String,
    prompt: String,
    duration_ms: f64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TopModel {
    name: String,
    threads: u64,
    tokens: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TopTool {
    name: String,
    count: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ModelRequests {
    model: String,
    requests: u64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ProviderRequests {
    provider_id: String,
    requests: u64,
    threads: u64,
    models: Vec<ModelRequests>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Stats {
    total_conversations: u64,
    archived_conversations: u64,
    total_turns: u64,
    total_active_ms: f64,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    conversations: Vec<Conversation>,
    top_models: Vec<TopModel>,
    top_tools: Vec<TopTool>,
    total_requests: u64,
    requests_by_provider: Vec<ProviderRequests>,
    longest_turns: Vec<LongTurn>,
}

/// Only the two fields this page shows; a provider's keys are never read.
#[derive(Deserialize)]
struct Provider {
    id: String,
    name: String,
}

pub struct Project {
    host: Arc<dyn Host>,
    root: String,
    stats: Option<Stats>,
    names: HashMap<String, String>,
    error: Option<String>,
    open: HashSet<String>,
    open_chat: Option<Rc<OpenChat>>,
    scroll: ScrollHandle,
    read: Option<Task<()>>,
}

impl Project {
    pub(crate) fn new(
        host: Arc<dyn Host>,
        root: String,
        open_chat: Option<Rc<OpenChat>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            host,
            root,
            stats: None,
            names: HashMap::new(),
            error: None,
            open: HashSet::new(),
            open_chat,
            scroll: ScrollHandle::new(),
            read: None,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (host, root) = (self.host.clone(), self.root.clone());
        self.error = None;
        cx.notify();
        self.read = Some(cx.spawn(async move |this, cx| {
            let answer = host
                .call("project_stats_get", json!({ "workspaceRoot": root }))
                .await
                .and_then(|v| serde_json::from_value::<Stats>(v).map_err(|e| e.to_string()));
            // Without the list, a provider shows by its id; the page still stands.
            let providers = host
                .call("get_all_providers", json!({}))
                .await
                .and_then(|v| serde_json::from_value::<Vec<Provider>>(v).map_err(|e| e.to_string()))
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.names = providers.into_iter().map(|p| (p.id, p.name)).collect();
                match answer {
                    Ok(stats) => this.stats = Some(stats),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        }));
    }

    fn provider(&self, id: &str) -> String {
        match self.names.get(id).filter(|n| !n.trim().is_empty()) {
            Some(name) => name.clone(),
            None if id.is_empty() => "Before provider was recorded".into(),
            None => format!(
                "Removed provider ({}…)",
                id.chars().take(8).collect::<String>()
            ),
        }
    }

    /// A name, a bar as long as its share of the leader, and the figure.
    fn usage(name: String, value: String, share: f32, cx: &App) -> Div {
        let t = theme::get(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.s2)
            .text_role(Role::Quiet, cx)
            .child(
                div()
                    .text_role(Role::Name, cx)
                    .w(theme::DOCK_TAB_MAX_WIDTH / 2.)
                    .flex_none()
                    .truncate()
                    .child(name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(t.space.s1h)
                    .rounded(t.radius.pill)
                    .bg(t.color.field)
                    .child(
                        div()
                            .h_full()
                            .w(relative(share.clamp(0.02, 1.)))
                            .rounded(t.radius.pill)
                            .bg(t.color.field_on),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(t.color.text_muted)
                    .child(value),
            )
    }

    /// A row that opens its conversation, when the window can.
    fn link(
        &self,
        id: (&'static str, usize),
        chat: &str,
        main: String,
        sub: String,
        figure: String,
        cx: &App,
    ) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.s2)
            .px(t.space.s2)
            .py(t.space.s1)
            .rounded(t.radius.md)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().line_clamp(2).child(main))
                    .child(
                        div()
                            .truncate()
                            .text_role(Role::Quiet, cx)
                            .text_color(c.text_muted)
                            .child(sub),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_muted)
                    .child(figure),
            );
        let Some(open) = self.open_chat.clone() else {
            return row.into_any_element();
        };
        let (chat, root) = (chat.to_owned(), self.root.clone());
        let selector = format!("{}-{}", id.0, id.1);
        row.id(id)
            .debug_selector(move || selector)
            .cursor_pointer()
            .hover(|d| d.bg(c.hover))
            .active(|d| d.bg(c.press))
            .tab_index(0)
            .focus_visible(|d| d.bg(c.hover))
            .on_click(move |_, window, cx| open(&chat, &root, window, cx))
            .into_any_element()
    }

    fn body(&self, stats: &Stats, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = theme::get(cx);
        let c = t.color;
        let now = format::now();
        let name = self
            .root
            .rsplit(['/', '\\'])
            .find(|s| !s.is_empty())
            .unwrap_or(&self.root)
            .to_owned();
        let mut out: Vec<AnyElement> = vec![div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .text_role(Role::Group, cx)
                                        .child(name),
            )
            .child(
                div()
                    .truncate()
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_muted)
                    .child(self.root.clone()),
            )
            .into_any_element()];
        let stat = |value: String, label: String| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(theme::DOCK_TAB_MAX_WIDTH / 2.)
                .p(t.space.s2)
                .rounded(t.radius.md)
                .bg(c.field)
                .child(div().text_role(Role::Strong, cx).child(value))
                .child(
                    div()
                        .text_role(Role::Quiet, cx)
                        .text_color(c.text_muted)
                        .child(label),
                )
        };
        let mut conversations = if stats.total_conversations == 1 {
            "conversation".to_owned()
        } else {
            "conversations".to_owned()
        };
        if stats.archived_conversations > 0 {
            conversations.push_str(&format!(" · {} archived", stats.archived_conversations));
        }
        let tokens = format!(
            "{} in · {} out · {} cached",
            format::count(stats.input_tokens),
            format::count(stats.output_tokens),
            format::count(stats.cache_read_tokens)
        );
        out.push(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .gap(t.space.s2)
                .child(stat(
                    format::worked(stats.total_active_ms),
                    "time worked".into(),
                ))
                .child(stat(stats.total_conversations.to_string(), conversations))
                .child(stat(stats.total_turns.to_string(), "turns".into()))
                .child(stat(format::count(stats.total_requests), "requests".into()))
                .child(
                    div()
                        .id("tokens")
                        .flex()
                        .flex_1()
                        .tooltip(ui::tooltip(tokens))
                        .child(stat(
                            format::tokens(stats.input_tokens + stats.output_tokens),
                            "tokens".into(),
                        )),
                )
                .into_any_element(),
        );

        if !stats.top_models.is_empty() {
            out.push(heading("Most used models", "", cx).into_any_element());
            let most = stats
                .top_models
                .iter()
                .map(|m| m.tokens)
                .max()
                .unwrap_or(1)
                .max(1) as f32;
            out.extend(stats.top_models.iter().enumerate().map(|(i, m)| {
                let short = m
                    .name
                    .split_once(':')
                    .map_or(m.name.as_str(), |(_, n)| n)
                    .to_owned();
                let detail = format!(
                    "{}\n{} · {} tokens",
                    m.name,
                    format::plural(m.threads, "chat"),
                    format::count(m.tokens)
                );
                div()
                    .id(("top-model", i))
                    .flex_none()
                    .tooltip(ui::tooltip(detail))
                    .child(Self::usage(
                        short,
                        format::tokens(m.tokens),
                        m.tokens as f32 / most,
                        cx,
                    ))
                    .into_any_element()
            }));
        }

        if !stats.requests_by_provider.is_empty() {
            out.push(
                heading(
                    "Requests by provider",
                    format::count(stats.total_requests),
                    cx,
                )
                .into_any_element(),
            );
            for (i, p) in stats.requests_by_provider.iter().enumerate() {
                let opened = self.open.contains(&p.provider_id);
                let id = p.provider_id.clone();
                out.push(
                    div()
                        .id(("provider", i))
                        .debug_selector(move || format!("provider-{i}"))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(t.space.s1h)
                        .px(t.space.s1)
                        .py(t.space.s1)
                        .rounded(t.radius.md)
                        .cursor_pointer()
                        .hover(|d| d.bg(c.hover))
                        .active(|d| d.bg(c.press))
                        .tab_index(0)
                        .focus_visible(|d| d.bg(c.hover))
                        .text_role(Role::Quiet, cx)
                        .child(
                            ui::chevron(
                                SharedString::from(format!("arrow-{}", p.provider_id)),
                                opened,
                            )
                            .size(theme::icon::SM),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(self.provider(&p.provider_id)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(c.text_muted)
                                .child(format::plural(p.threads, "chat")),
                        )
                        .child(div().flex_none().child(format::count(p.requests)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.open.remove(&id) {
                                this.open.insert(id.clone());
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                if opened {
                    out.extend(p.models.iter().map(|m| {
                        let model = if m.model.is_empty() {
                            "unrecorded model".to_owned()
                        } else {
                            m.model.clone()
                        };
                        Self::usage(
                            model,
                            format::count(m.requests),
                            m.requests as f32 / p.requests.max(1) as f32,
                            cx,
                        )
                        .pl(t.space.s5)
                        .into_any_element()
                    }));
                }
            }
        }

        if !stats.longest_turns.is_empty() {
            out.push(heading("Longest turns", "", cx).into_any_element());
            out.extend(stats.longest_turns.iter().enumerate().map(|(i, turn)| {
                let main = if turn.prompt.is_empty() {
                    turn.thread_title.clone()
                } else {
                    turn.prompt.clone()
                };
                self.link(
                    ("long-turn", i),
                    &turn.thread_id,
                    main,
                    format!("in {}", turn.thread_title),
                    format::worked(turn.duration_ms),
                    cx,
                )
            }));
        }

        if !stats.top_tools.is_empty() {
            out.push(heading("Tools used", "", cx).into_any_element());
            let most = stats
                .top_tools
                .iter()
                .map(|x| x.count)
                .max()
                .unwrap_or(1)
                .max(1) as f32;
            out.extend(stats.top_tools.iter().map(|x| {
                Self::usage(
                    x.name.clone(),
                    x.count.to_string(),
                    x.count as f32 / most,
                    cx,
                )
                .into_any_element()
            }));
        }

        out.push(
            heading("Conversations", stats.conversations.len().to_string(), cx).into_any_element(),
        );
        out.extend(stats.conversations.iter().enumerate().map(|(i, chat)| {
            let mut sub = format!(
                "{} · {}",
                format::day(&chat.updated_at, now),
                format::plural(chat.turns, "turn")
            );
            if let Some(model) = &chat.model {
                sub.push_str(&format!(
                    " · {}",
                    model.split_once(':').map_or(model.as_str(), |(_, n)| n)
                ));
            }
            if chat.archived {
                sub.push_str(" · archived");
            }
            self.link(
                ("chat", i),
                &chat.thread_id,
                chat.title.clone(),
                sub,
                format::worked(chat.active_ms),
                cx,
            )
        }));
        out
    }
}

impl Render for Project {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let (Some(error), None) = (&self.error, &self.stats) {
            let weak = cx.weak_entity();
            let words = format!("Couldn’t read this project: {error}");
            return failed(
                words,
                move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| this.load(cx));
                },
                cx,
            )
            .into_any_element();
        }
        let Some(stats) = &self.stats else {
            return note("Loading project details…", cx).into_any_element();
        };
        if stats.total_conversations == 0 {
            let name = self
                .root
                .rsplit(['/', '\\'])
                .find(|s| !s.is_empty())
                .unwrap_or(&self.root);
            let hint = format!(
                "Start a chat in {name} and its history, timings, and model usage collect here."
            );
            return div()
                .size_full()
                .p(theme::get(cx).space.s4)
                .child(ui::empty_state("No conversations here yet", hint, None, cx))
                .into_any_element();
        }
        let body = self.body(stats, cx);
        let list = page("project", &self.scroll, cx).children(body);
        crate::fit("project-bar", list, &self.scroll)
            .size_full()
            .into_any_element()
    }
}

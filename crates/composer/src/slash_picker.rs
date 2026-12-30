//! The `/` list's state, and what its pills attach to the message. Also the
//! keys and clicks of whichever list is open, `@` or `/`.

use std::sync::Arc;

use aurora_host::Host;
use aurora_ui as ui;
use gpui_kit::component::input::InlineToken;
use gpui_kit::{Context, ScrollHandle, Task, Window};
use serde_json::{json, Value};

use crate::slash::{self, Command, Kind};
use crate::{menu, Composer};

/// What the pills of a sent message attach. The window passes these on to the
/// engine link with the words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attached {
    /// Picture files as they were pasted or dropped.
    pub pictures: Vec<Vec<u8>>,
    pub skill_keys: Vec<String>,
    pub rule_files: Vec<String>,
    /// `{kind, title}`, saved with the message.
    pub chips: Vec<Value>,
    /// `{mcpServers, imageRequested}`; `None` with neither.
    pub context: Option<Value>,
}

impl Attached {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Default)]
pub struct SlashPicker {
    host: Option<Arc<dyn Host>>,
    /// Skills and rules, and the servers, as last read.
    catalog: Value,
    pub(crate) servers: Value,
    /// Byte offset of the `/` and what follows it, while the list is open.
    at: Option<(usize, String)>,
    /// Escape closed this one; it stays closed until the text changes.
    dismissed: Option<(usize, String)>,
    pub groups: Vec<(&'static str, Vec<Command>)>,
    pub selected: usize,
    pub scroll: ScrollHandle,
    pub error: Option<String>,
    load: Option<Task<()>>,
    /// The window's hand for the action rows; without it they are not shown.
    ask: Option<Ran>,
}

type Ran = std::rc::Rc<dyn Fn(slash::Ask, &mut Window, &mut gpui_kit::App)>;

impl SlashPicker {
    pub fn enabled(&self) -> bool {
        self.host.is_some()
    }

    pub fn query(&self) -> Option<&str> {
        self.at.as_ref().map(|(_, query)| query.as_str())
    }

    pub fn open(&self) -> bool {
        self.at.as_ref().is_some_and(|(_, query)| !self.groups.is_empty() || !query.is_empty())
    }

    fn rows(&self) -> impl Iterator<Item = &Command> {
        self.groups.iter().flat_map(|(_, rows)| rows)
    }

    pub fn sections(&self) -> Vec<menu::Section> {
        let query = self.query().unwrap_or_default().trim().to_lowercase();
        self.groups
            .iter()
            .map(|(label, rows)| menu::Section {
                label,
                rows: rows
                    .iter()
                    .map(|command| menu::Item {
                        icon: icon(command.kind),
                        path: None,
                        name: command.title.clone(),
                        matches: matched(&command.title, &query),
                        source: Some(command.source),
                        detail: command.subtitle.clone(),
                        code: false,
                    })
                    .collect(),
            })
            .collect()
    }
}

pub(crate) fn icon(kind: Kind) -> ui::Name {
    match kind {
        Kind::Skill => ui::Name::Book,
        Kind::Rule => ui::Name::Shield,
        Kind::Mcp => ui::Name::Plug,
        Kind::Image => ui::Name::Image,
        Kind::Action => ui::Name::Bolt,
    }
}

/// The places of `query` in `title`, as character numbers.
fn matched(title: &str, query: &str) -> Vec<usize> {
    let title = title.to_lowercase();
    match title.find(query).filter(|_| !query.is_empty()) {
        Some(byte) => {
            let start = title[..byte].chars().count();
            (start..start + query.chars().count()).collect()
        }
        None => Vec::new(),
    }
}

impl Composer {
    /// Turn `/` on. The window must then send [`Composer::attached`] with each
    /// message, or what the pills name is not used.
    pub fn set_commands(&mut self, host: Arc<dyn Host>, cx: &mut Context<Self>) {
        self.slash.host = Some(host);
        cx.notify();
    }

    /// The window runs `/compact` and `/suggest`: show their rows.
    pub fn on_ask(
        &mut self,
        run: impl Fn(slash::Ask, &mut Window, &mut gpui_kit::App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.slash.ask = Some(std::rc::Rc::new(run));
        cx.notify();
    }

    /// Why a list could not be read or a pick could not be added, as shown
    /// under the box.
    pub fn problem(&self) -> Option<String> {
        self.tray.warning().or_else(|| self.queue.error.clone()).or_else(|| self.picker.error.clone()).or_else(|| self.slash.error.clone())
    }

    /// What the pills of the message last sent attach.
    pub fn attached(&self) -> Attached {
        self.attached.clone()
    }

    fn chat_surface(&self, cx: &Context<Self>) -> (bool, bool) {
        let pictures = self.model.as_ref().is_some_and(|m| m.read(cx).can_make_pictures());
        (self.chat_surface, pictures)
    }

    /// Follow the caret: open, narrow or close the list.
    pub(crate) fn refresh_slash(&mut self, cx: &mut Context<Self>) {
        if !self.slash.enabled() {
            return;
        }
        let found = {
            let state = self.input.read(cx);
            let text = state.value();
            slash::trigger(&text, state.cursor())
                .filter(|_| state.selected_range().is_empty())
                .filter(|(at, _)| !state.tokens().iter().any(|t| t.range().contains(at)))
                .map(|(at, query)| (at, query.to_string()))
        };
        if found == self.slash.at || (found.is_some() && found == self.slash.dismissed) {
            return;
        }
        let opening = self.slash.at.is_none() && found.is_some();
        self.slash.at = found;
        self.slash.dismissed = None;
        if opening {
            // The old list serves while a fresh one is read.
            self.load_commands(cx);
        }
        self.filter_commands(cx);
    }

    /// Skills and rules change on disk and servers come and go, so both are
    /// read again each time the list opens.
    fn load_commands(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.slash.host.clone() else { return };
        let root = self.picker.root().map(str::to_string);
        self.slash.load = Some(cx.spawn(async move |this, cx| {
            let catalog = host.call("native_prompt_catalog", json!({ "root": root })).await;
            let servers = host.call("mcp_get_servers", json!({})).await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.slash.error = None;
                match catalog {
                    Ok(catalog) => this.slash.catalog = catalog,
                    Err(error) => {
                        this.slash.error = Some(format!("Skills and rules could not be read: {error}"));
                    }
                }
                match servers {
                    Ok(servers) => this.slash.servers = servers,
                    Err(error) => {
                        this.slash.error = Some(format!("MCP servers could not be read: {error}"));
                    }
                }
                this.filter_commands(cx);
            });
        }));
    }

    fn filter_commands(&mut self, cx: &mut Context<Self>) {
        let (chat, pictures) = self.chat_surface(cx);
        self.slash.groups = match self.slash.query() {
            Some(query) => {
                let mut commands = slash::from_catalog(&self.slash.catalog);
                commands.extend(slash::from_servers(&self.slash.servers));
                if self.slash.ask.is_some() {
                    commands.extend(slash::actions());
                }
                slash::groups(&slash::available(commands, chat, pictures), query)
            }
            None => Vec::new(),
        };
        self.slash.selected = 0;
        self.slash.scroll.scroll_to_item(0);
        cx.notify();
    }

    /// Put the command in place of the typed `/query`, as a pill.
    fn pick_command(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, query)) = self.slash.at.clone() else { return };
        let Some(command) = self.slash.rows().nth(row).cloned() else { return };
        if let Some(ask) = slash::ask_of(&command) {
            // An action leaves nothing behind: the typed `/query` goes.
            let range = at..at + 1 + query.len();
            self.input.update(cx, |input, cx| {
                // Only the `/query`: the other pills in the box stay.
                input.set_selected_range(range, cx);
                input.replace("", window, cx);
            });
            self.slash.at = None;
            self.slash.groups.clear();
            if let Some(run) = self.slash.ask.clone() {
                run(ask, window, cx);
            }
            cx.notify();
            return;
        }
        let token = InlineToken::new(slash::token_id(&command), format!("/{}", command.title))
            .with_label(command.title.clone());
        let range = at..at + 1 + query.len();
        let outcome = self.input.update(cx, |input, cx| {
            input.replace_range_with_token(range, token, window, cx)?;
            input.insert(" ", window, cx);
            Ok::<_, gpui_kit::component::input::InlineTokenError>(())
        });
        if let Err(error) = outcome {
            self.slash.error = Some(format!("That cannot be added: {error:?}"));
        }
        self.slash.at = None;
        self.slash.groups.clear();
        cx.notify();
    }

    /// What the `/` pills in the box stand for, each once.
    pub(crate) fn collect_attached(&self, cx: &Context<Self>) -> Attached {
        let mut attached = Attached::default();
        let mut servers = Vec::new();
        let mut image = false;
        let mut seen = Vec::new();
        let state = self.input.read(cx);
        let text = state.value();
        for token in state.tokens() {
            // The sent message draws its terminal chip from this.
            if let Some(id) = token.token().id().strip_prefix("term:") {
                let title = token.token().label();
                attached.chips.push(json!({ "kind": "terminal", "title": title, "value": id }));
                continue;
            }
            let Some((kind, id)) = slash::parse_token_id(token.token().id()) else { continue };
            if seen.contains(&(kind, id.to_string())) {
                continue;
            }
            seen.push((kind, id.to_string()));
            let title = text.get(token.range()).unwrap_or_default().trim_start_matches('/');
            let kind_name = match kind {
                // Never a pill.
                Kind::Action => continue,
                Kind::Skill => {
                    attached.skill_keys.push(id.to_string());
                    "skill"
                }
                Kind::Rule => {
                    attached.rule_files.push(id.to_string());
                    "rule"
                }
                Kind::Mcp => {
                    servers.push(slash::server_chip(&self.slash.servers, id, title));
                    "mcp"
                }
                Kind::Image => {
                    image = true;
                    "image"
                }
            };
            attached.chips.push(json!({ "kind": kind_name, "title": title }));
        }
        let elements = self.picked_elements(cx);
        if image || !servers.is_empty() || !elements.is_empty() {
            let mut context = json!({ "mcpServers": servers, "imageRequested": image });
            if !elements.is_empty() {
                context["pickedElements"] = elements.into();
            }
            attached.context = Some(context);
        }
        attached
    }

    pub(crate) fn list_open(&self) -> bool {
        self.picker.open() || self.slash.open()
    }

    pub(crate) fn highlight(&mut self, row: usize, cx: &mut Context<Self>) {
        let selected =
            if self.slash.open() { &mut self.slash.selected } else { &mut self.picker.selected };
        if *selected != row {
            *selected = row;
            cx.notify();
        }
    }

    pub(crate) fn row_count(&self) -> usize {
        if self.slash.open() {
            self.slash.rows().count()
        } else {
            self.picker.rows()
        }
    }

    pub(crate) fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.row_count();
        let slash = self.slash.open();
        let now = if slash { self.slash.selected } else { self.picker.selected };
        let next = if down { (now + 1).min(count.saturating_sub(1)) } else { now.saturating_sub(1) };
        self.highlight(next, cx);
        if slash {
            let sizes = self.slash.groups.iter().map(|(_, rows)| rows.len());
            self.slash.scroll.scroll_to_item(menu::child_of(sizes, next));
        } else {
            let child = menu::child_of(self.picker.sizes(), next);
            self.picker.scroll.scroll_to_item(child);
        }
    }

    pub(crate) fn pick_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.slash.open() {
            self.pick_command(row, window, cx);
        } else {
            self.pick(row, window, cx);
        }
    }

    pub(crate) fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.slash.open() {
            self.slash.dismissed = self.slash.at.take();
            self.slash.groups.clear();
        } else {
            self.picker.close();
        }
        cx.notify();
    }
}

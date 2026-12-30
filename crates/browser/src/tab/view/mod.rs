//! The tab: its state and the toolbar.
mod body;
mod handoff;
mod inspect;
mod tablet;
#[cfg(test)]
mod tests;
mod toolbar;
mod tools;

use super::address::{normalize, History};
use super::devices::Device;
use super::driving::{at_thing, label, shape, Driving};
use super::web::{HandAct, Web, WebEvent};
use crate::surface::hand::Shape;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A local server that is answering, for the start page.
#[derive(Clone, Debug)]
pub struct Server {
    pub name: String,
    pub url: String,
}

/// What the window has to act on.
#[derive(Clone, Debug)]
pub enum TabEvent {
    /// A PNG for the message being written.
    Screenshot(Vec<u8>),
    NewWindow(String),
    /// The tab's name changed.
    Title(String),
    /// Recent addresses changed; save them.
    History(Vec<String>),
    /// An element was picked for the message: today's `PickedElement`.
    Picked(serde_json::Value),
    /// The person chose an address: a size the agent gave this page is over.
    /// The agent's own navigation never says this.
    Typed,
    /// Stop the agent that is working on this page.
    Stop,
}

pub struct BrowserTab {
    web: Rc<dyn Web>,
    address: Entity<ui::InputState>,
    find: Entity<ui::InputState>,
    pub history: History,
    pub servers: Vec<Server>,
    /// Where the device pictures are (`assets/devices`).
    skins: PathBuf,
    url: String,
    loading: bool,
    can_back: bool,
    can_forward: bool,
    failed: Option<(String, String)>,
    device: Option<&'static Device>,
    zoom: f64,
    tools_open: bool,
    find_open: bool,
    suggest_open: bool,
    suggest_at: Option<usize>,
    notice: Option<(String, ui::Tone)>,
    driving: Driving,
    /// The agent's pointer is on the page, and what it does between its tools.
    hand: bool,
    doing: String,
    /// The person is picking elements on the page.
    inspecting: bool,
    /// The size the agent gave the page, named in the toolbar.
    sized: Option<(i32, i32)>,
    /// What the agent asked the person to do on the page.
    handoff: Option<String>,
    /// The page's colour for a device's status bar, and the tablet as drawn.
    status_color: [u8; 3],
    pictures: Option<tablet::Pictures>,
    _clock: Task<()>,
    area: Bounds<Pixels>,
    _watch: Vec<Subscription>,
    _cue: Task<()>,
}

impl EventEmitter<TabEvent> for BrowserTab {}

const ZOOMS: [f64; 11] = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

impl BrowserTab {
    pub fn new(web: Rc<dyn Web>, skins: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search or enter address"));
        let find = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Find in page"));
        let entity = cx.weak_entity();
        let handle = window.window_handle();
        let web_events = web.watch(
            Box::new(move |event, cx| {
                let (entity, event) = (entity.clone(), event.clone());
                cx.defer(move |cx| {
                    let _ = cx.update_window(handle, |_, window, cx| {
                        let _ = entity.update(cx, |tab, cx| tab.happened(event, window, cx));
                    });
                });
            }),
            cx,
        );
        let typed = cx.subscribe_in(&address, window, |tab, _, event: &ui::InputEvent, window, cx| {
            match event {
                ui::InputEvent::Change => {
                    tab.suggest_open = tab.address.focus_handle(cx).is_focused(window);
                    tab.suggest_at = None;
                }
                ui::InputEvent::Focus => tab.suggest_open = true,
                ui::InputEvent::Blur => tab.suggest_open = false,
                ui::InputEvent::PressEnter { .. } => tab.enter(window, cx),
            }
            cx.notify();
        });
        let searched = cx.subscribe_in(&find, window, |tab, find, event: &ui::InputEvent, _, cx| {
            let words = find.read(cx).value().to_string();
            match event {
                ui::InputEvent::Change if words.is_empty() => tab.web.stop_find(),
                ui::InputEvent::Change => tab.web.find(&words, true, false),
                ui::InputEvent::PressEnter { shift, .. } => tab.web.find(&words, !*shift, true),
                _ => {}
            }
        });
        Self {
            web,
            address,
            find,
            history: History::default(),
            servers: Vec::new(),
            skins,
            url: String::new(),
            loading: false,
            can_back: false,
            can_forward: false,
            failed: None,
            device: None,
            zoom: 1.0,
            tools_open: false,
            find_open: false,
            suggest_open: false,
            suggest_at: None,
            notice: None,
            driving: Driving::default(),
            hand: false,
            doing: String::new(),
            inspecting: false,
            sized: None,
            handoff: None,
            status_color: crate::tab::tablet::UNREAD,
            pictures: None,
            _clock: Task::ready(()),
            area: Bounds::default(),
            _watch: vec![web_events, typed, searched],
            _cue: Task::ready(()),
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn device(&self) -> Option<&'static Device> {
        self.device
    }

    /// Nothing has been opened: the start page shows.
    pub fn at_start(&self) -> bool {
        self.url.is_empty() || self.url == "about:blank"
    }

    fn happened(&mut self, event: WebEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            WebEvent::Address(url) => {
                self.url = url.clone();
                // Chromium loads its own error page at the failed address, so only
                // another address clears the failure.
                if self.failed.as_ref().is_some_and(|(failed, _)| *failed != url) {
                    self.failed = None;
                }
                if !self.address.focus_handle(cx).is_focused(window) {
                    let shown = if url == "about:blank" { String::new() } else { url.clone() };
                    self.address.update(cx, |input, cx| input.set_value(shown, window, cx));
                }
            }
            WebEvent::Title(title) => cx.emit(TabEvent::Title(title)),
            WebEvent::Picked(element) => cx.emit(TabEvent::Picked(element)),
            // Escape on the page: the script is told to take its outline away.
            WebEvent::InspectEnded => self.stop_inspecting(cx),
            WebEvent::Loading { loading, back, forward } => {
                // A new document has no inspector in it.
                if loading {
                    self.stop_inspecting(cx);
                }
                if !loading && self.failed.is_none() && !self.at_start() {
                    self.history.push(&self.url);
                    cx.emit(TabEvent::History(self.history.0.clone()));
                }
                (self.loading, self.can_back, self.can_forward) = (loading, back, forward);
                if !loading {
                    self.read_status_color(cx);
                }
            }
            WebEvent::Failed { url, reason } => self.failed = Some((url, reason)),
            WebEvent::NewWindow(url) => cx.emit(TabEvent::NewWindow(url)),
        }
        cx.notify();
    }

    /// Load what was typed or chosen.
    pub fn open(&mut self, input: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = normalize(input);
        self.url = url.clone();
        self.failed = None;
        self.suggest_open = false;
        self.address.update(cx, |input, cx| input.set_value(url.clone(), window, cx));
        self.web.navigate(&url);
        // The page takes the keyboard, so the bar follows its redirects.
        self.web.focus(window, cx);
        cx.notify();
    }

    fn suggestions(&self, cx: &App) -> Vec<String> {
        if !self.suggest_open {
            return Vec::new();
        }
        self.history.matching(&self.address.read(cx).value())
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.suggest_at.and_then(|at| self.suggestions(cx).get(at).cloned());
        let typed = picked.unwrap_or_else(|| self.address.read(cx).value().to_string());
        self.choose(&typed, window, cx);
    }

    fn address_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.suggestions(cx).len();
        match event.keystroke.key.as_str() {
            "down" if count > 0 => self.suggest_at = Some(self.suggest_at.map_or(0, |at| (at + 1) % count)),
            "up" if count > 0 => self.suggest_at = Some(self.suggest_at.map_or(count - 1, |at| (at + count - 1) % count)),
            "escape" => self.suggest_open = false,
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub fn show_as(&mut self, device: Option<&'static Device>, cx: &mut Context<Self>) {
        self.device = device;
        if device.is_some() {
            self.zoom = 1.0;
            self.web.zoom(1.0);
        } else {
            self.web.show_as(None, px(0.), cx); // theme-exempt: no device, no corner
        }
        self.keep_status(cx);
        cx.notify();
    }

    /// The person chose an address: typed it, or picked it from a list.
    pub fn choose(&mut self, input: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open(input, window, cx);
        cx.emit(TabEvent::Typed);
    }

    /// The agent sized the page, or gave the size back.
    pub fn set_sized(&mut self, size: Option<(i32, i32)>, cx: &mut Context<Self>) {
        self.sized = size;
        cx.notify();
    }

    pub fn zoom_step(&mut self, up: bool, cx: &mut Context<Self>) {
        let next = if up {
            ZOOMS.iter().copied().find(|z| *z > self.zoom + 0.001)
        } else {
            ZOOMS.iter().copied().rev().find(|z| *z < self.zoom - 0.001)
        };
        self.set_zoom(next.unwrap_or(self.zoom), cx);
    }

    fn set_zoom(&mut self, factor: f64, cx: &mut Context<Self>) {
        self.zoom = factor;
        self.web.zoom(factor);
        cx.notify();
    }

    fn set_find(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = open;
        if open {
            self.tools_open = true;
            self.find.focus_handle(cx).focus(window, cx);
        } else {
            self.web.stop_find();
        }
        cx.notify();
    }

    pub fn take_screenshot(&mut self, cx: &mut Context<Self>) {
        let shot = self.web.screenshot(cx);
        cx.spawn(async move |tab, cx| {
            let shot = shot.await;
            let _ = tab.update(cx, |tab, cx| {
                tab.notice = Some(match shot {
                    Ok(png) => {
                        cx.emit(TabEvent::Screenshot(png));
                        ("Screenshot added to your message".into(), ui::Tone::Success)
                    }
                    Err(error) => (format!("Screenshot failed: {error}"), ui::Tone::Danger),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// The agent started (`active`) or finished a browser tool.
    pub fn agent(&mut self, tool: &str, active: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        if active {
            // Driving again: the person's step is over.
            if tool != "browser_handoff" {
                self.handoff = None;
            }
            self.driving.begin(tool, now);
            if tool == "browser_handoff" {
                // The page is the person's now.
                self.agent_left(cx);
            } else {
                self.hand = true;
                self.web.hand(HandAct::Say { words: label(tool).into(), shape: shape(tool) }, cx);
            }
        } else {
            self.driving.end(tool, now);
        }
        self.cue(cx);
    }

    /// The agent's pointer goes to a place on the page.
    pub fn agent_goes(&mut self, to: (f32, f32), press: bool, what: Option<&str>, takes: Duration, cx: &mut Context<Self>) {
        let words = at_thing(self.driving.tool().unwrap_or("browser_click"), what);
        let zoom = self.zoom as f32;
        self.hand = true;
        self.web.hand(HandAct::Go { to: (to.0 * zoom, to.1 * zoom), press, takes, words }, cx);
        cx.notify();
    }

    /// What the agent does between its browser tools, while its pointer waits on
    /// the page.
    pub fn agent_does(&mut self, words: &str, cx: &mut Context<Self>) {
        if self.hand && self.doing != words {
            self.doing = words.into();
            if self.driving.at(Instant::now()).is_none() {
                self.rest(cx);
            }
        }
    }

    /// No tool is at work in the page: the pointer says what is.
    fn rest(&mut self, cx: &mut Context<Self>) {
        let words = if self.doing.is_empty() { "Thinking".into() } else { self.doing.clone() };
        self.web.hand(HandAct::Say { words, shape: Shape::Dots }, cx);
    }

    /// Its turn is over.
    pub fn agent_left(&mut self, cx: &mut Context<Self>) {
        self.doing.clear();
        if std::mem::take(&mut self.hand) {
            self.web.hand(HandAct::Leave, cx);
            cx.notify();
        }
    }

    /// Redraw, and come back when the sign is due to go.
    fn cue(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some((_, left)) = self.driving.at(Instant::now()) else {
            if self.hand {
                self.rest(cx);
            }
            return;
        };
        self._cue = cx.spawn(async move |tab, cx| {
            cx.background_executor().timer(left).await;
            let _ = tab.update(cx, |tab, cx| tab.cue(cx));
        });
    }

    pub fn driving_label(&mut self) -> Option<&'static str> {
        self.driving.at(Instant::now()).map(|(label, _)| label)
    }

}

impl Render for BrowserTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = self.toolbar(cx);
        let tools = self.tools_open.then(|| self.tools_row(cx));
        let handoff = self.handoff_banner(cx);
        let body = self.body(cx);
        let t = theme::get(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.color.rail)
            .text_color(t.color.text)
            .text_size(t.roles.get(theme::Role::Name).size)
            .font_family(t.ui_font.clone())
            .on_key_down(cx.listener(|tab, event: &KeyDownEvent, window, cx| {
                let k = &event.keystroke;
                if k.modifiers.control && k.key == "f" {
                    tab.set_find(true, window, cx);
                    cx.stop_propagation();
                } else if tab.find_open && k.key == "escape" {
                    tab.set_find(false, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(toolbar)
            .children(tools)
            .children(handoff)
            .child(body)
    }
}

/// What the toolbar's buttons and shortcuts do, for the window to call too.
impl BrowserTab {
    pub fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.address.focus_handle(cx).focus(window, cx);
        self.address.update(cx, |input, cx| input.set_value("", window, cx));
        self.suggest_open = true;
        cx.notify();
    }

    pub fn go_back(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.web.back();
    }

    pub fn go_forward(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.web.forward();
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_find(true, window, cx);
    }
}

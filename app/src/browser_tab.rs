//! The Browser tabs: Chromium's start and end around the window, one page for
//! each chat, which the person and that chat's agent share, and any number of
//! pages the person opens (`user-1`, … the tab's key).
//!
//! The pages belong to `NativeBrowser` and carry on while nobody looks at them.
//! What draws one is made the first time its chat has the tab in front.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use aurora_browser::agent::{Ask, NativeBrowser};
use aurora_browser::engine::{self, Started};
use aurora_browser::surface::Surface;
use aurora_browser::tab::window::{self as window_tabs, Handoffs};
use aurora_browser::tab::{address::History, cef::Chromium, devices::Device, BrowserTab, TabEvent};
use aurora_browser::HINSTANCE;
use aurora_host::Host;
use aurora_panels::{Kind, Tab};
use aurora_ui as ui;
use gpui_kit::{
    div, AnyView, App, AppContext as _, Context, Entity, Global, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window,
};

use crate::{app_log, look, options::Options, pages::Page, shell::Shell};

/// Chromium lets go of its pages on a thread of its own.
const CLOSING: Duration = Duration::from_millis(1000); // theme-exempt: CEF shutdown timeout, not motion
const HISTORY: &str = "browser-history.json";

struct Running {
    native: Arc<NativeBrowser>,
    asks: async_channel::Receiver<(String, Ask)>,
}

/// Set once, before the window is made; empty in a program without Chromium.
static BROWSER: OnceLock<Result<Running, &'static str>> = OnceLock::new();

fn running() -> Option<&'static Running> {
    BROWSER.get().and_then(|started| started.as_ref().ok())
}

/// The whole program as CEF's bootstrap calls it, once in every process.
/// Nothing of Aurora's runs in Chromium's own processes.
pub fn program(instance: HINSTANCE, sandbox: *mut u8, window: fn()) -> i32 {
    if !std::env::args().any(|arg| arg.starts_with("--type=")) {
        name_folders();
        // Before Chromium: an open window takes this start (`single_start.rs`).
        if !crate::single_start::claim() {
            return 0;
        }
    }
    match engine::start(instance, sandbox) {
        Started::Child(code) => return code,
        Started::Refused { why, .. } => {
            let _ = BROWSER.set(Err(why));
            window();
        }
        Started::Up => {
            let (native, asks) = NativeBrowser::new();
            native.set_skins(skins());
            let _ = BROWSER.set(Ok(Running { native: native.clone(), asks }));
            window();
            let designs = crate::canvas_page::close_all();
            if native.close_all() || designs {
                std::thread::sleep(CLOSING);
            }
            engine::stop();
        }
    }
    0
}

/// Chromium's profile and logs lie in a folder of their own.
fn name_folders() {
    Options::from_args(std::env::args().skip(1)).use_data_folder();
    if let Some(folder) = aurora_host::places::browser_folder() {
        std::env::set_var("AURORA_BROWSER_PROFILE", folder.join("profile"));
        std::env::set_var("AURORA_BROWSER_DATA", folder);
    }
}

pub fn offered() -> bool {
    running().is_some()
}

/// For the engine: what the agent's `browser_*` tools drive.
pub fn for_engine() -> Option<Arc<NativeBrowser>> {
    running().map(|browser| browser.native.clone())
}

/// What draws one chat's page.
struct Made {
    tab: Entity<BrowserTab>,
    surface: Entity<Surface>,
    _events: Subscription,
}

#[derive(Default)]
struct Browsers {
    shown: String,
    made: HashMap<String, Made>,
    /// How the agent sized a page before anyone looked at it.
    sizes: HashMap<String, Sized>,
    /// What the agent asked of the person before the page was looked at.
    handoffs: Handoffs,
    /// Chats whose agent used the browser before its tab was drawn, and the tool.
    driven: HashMap<String, String>,
}

#[derive(Clone, Copy)]
enum Sized {
    Plain(i32, i32),
    Device(&'static str),
}

impl Global for Browsers {}

/// A tab's body: the person's page `key`, or with no key the page of the chat
/// that is open.
struct Pane {
    key: String,
    _watch: Subscription,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = cx
            .try_global::<Browsers>()
            .and_then(|all| {
                let page = if self.key.is_empty() { &all.shown } else { &self.key };
                all.made.get(page)
            })
            .map(|made| made.tab.clone());
        div().size_full().children(tab)
    }
}

/// The side panel's factory for the tab.
pub fn page(tab: &Tab, _: Arc<dyn Host>, _: &mut Window, cx: &mut App) -> AnyView {
    if cx.try_global::<Browsers>().is_none() {
        cx.set_global(Browsers::default());
    }
    let key = tab.key.clone();
    cx.new(|cx| Pane {
        key,
        _watch: cx.observe_global::<Browsers>(|_, cx| cx.notify()),
    })
    .into()
}

/// The chat was deleted, and its page goes with it.
pub fn forget(chat: &str, cx: &mut App) {
    let Some(browser) = running() else {
        return;
    };
    if cx.try_global::<Browsers>().is_some() {
        cx.global_mut::<Browsers>().made.remove(chat);
        cx.global_mut::<Browsers>().sizes.remove(chat);
        cx.global_mut::<Browsers>().handoffs.forget(chat);
    }
    browser.native.close(chat);
}

/// The device pictures: beside the program, else where they are in the source.
fn skins() -> PathBuf {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join("devices")))
        .filter(|folder| folder.is_dir());
    beside.unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets/devices")
    })
}

fn downloads() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join("Downloads"))
        .unwrap_or_else(std::env::temp_dir)
}

fn saved_history() -> Vec<String> {
    let Some(file) = look::folder().map(|folder| folder.join(HISTORY)) else {
        return Vec::new();
    };
    let Ok(words) = std::fs::read_to_string(&file) else {
        // Nothing was opened yet.
        return Vec::new();
    };
    serde_json::from_str(&words).unwrap_or_else(|error| {
        app_log::warn(&format!("the browser's recent addresses were not read: {error}"));
        Vec::new()
    })
}

fn save_history(addresses: Vec<String>, cx: &App) {
    let Some(folder) = look::folder() else {
        return;
    };
    cx.background_executor()
        .spawn(async move {
            let written = std::fs::create_dir_all(&folder).and_then(|()| {
                let words = serde_json::to_string(&addresses)?;
                std::fs::write(folder.join(HISTORY), words)
            });
            if let Err(error) = written {
                app_log::warn(&format!("the browser's recent addresses were not saved: {error}"));
            }
        })
        .detach();
}

/// The tab with a chat's page, once it has been drawn.
fn tab_of(chat: &str, cx: &App) -> Option<Entity<BrowserTab>> {
    cx.try_global::<Browsers>()?.made.get(chat).map(|made| made.tab.clone())
}

/// What a chat's agent is doing between its browser tools, for its pointer.
pub fn agent_does(chat: &str, words: &str, cx: &mut App) {
    if let Some(tab) = tab_of(chat, cx) {
        tab.update(cx, |tab, cx| tab.agent_does(words, cx));
    }
}

/// A chat's turn is over: its pointer leaves the page.
pub fn agent_left(chat: &str, cx: &mut App) {
    if cx.try_global::<Browsers>().is_some_and(|all| all.driven.contains_key(chat)) {
        cx.global_mut::<Browsers>().driven.remove(chat);
    }
    if let Some(tab) = tab_of(chat, cx) {
        tab.update(cx, |tab, cx| tab.agent_left(cx));
    }
}

/// Every tab made so far, by the page it draws.
fn tabs(cx: &App) -> Vec<(String, Entity<BrowserTab>)> {
    cx.try_global::<Browsers>()
        .map(|all| all.made.iter().map(|(page, made)| (page.clone(), made.tab.clone())).collect())
        .unwrap_or_default()
}

fn size_page(made: &Made, size: Option<Sized>, cx: &mut App) {
    let device = match size {
        Some(Sized::Device(id)) => Device::by_id(id),
        _ => None,
    };
    made.tab.update(cx, |tab, cx| {
        tab.show_as(device, cx);
        let plain = match size {
            Some(Sized::Plain(width, height)) => Some((width, height)),
            _ => None,
        };
        tab.set_sized(plain, cx);
    });
    if device.is_none() {
        made.surface.update(cx, |surface, cx| {
            surface.device = match size {
                Some(Sized::Plain(width, height)) => Some((width, height)),
                _ => None,
            };
            surface.corner = None;
            cx.notify();
        });
    }
}

impl Shell {
    /// Do what the agents' browser tools ask of the window, from now on.
    pub fn listen_to_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Err(why)) = BROWSER.get() {
            self.fail(format!("The Browser tab is off: {why}."), cx);
        }
        let Some(browser) = running() else {
            return;
        };
        let asks = browser.asks.clone();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok((chat, ask)) = asks.recv().await {
                let done = this.update_in(cx, |shell, window, cx| {
                    shell.browser_asked(&chat, ask, window, cx)
                });
                if done.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn browser_asked(&mut self, chat: &str, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.selected.as_deref() == Some(chat);
        match ask {
            // Another chat's page stays where it is: the person is not pulled
            // away from what they are reading.
            Ask::Open if open => self.show_browser_tab(window, cx),
            Ask::Open => {}
            Ask::Frame(size) => {
                let size = size.map(|(width, height)| Sized::Plain(width as i32, height as i32));
                self.size_browser(chat, size, cx);
            }
            Ask::Device(id) => self.size_browser(chat, Some(Sized::Device(id)), cx),
            Ask::Driving { tool, active } => {
                match tab_of(chat, cx) {
                    Some(tab) => tab.update(cx, |tab, cx| tab.agent(&tool, active, cx)),
                    // The first call opens the page, and is over before the tab
                    // has been drawn: its pointer waits for it.
                    None => {
                        if cx.try_global::<Browsers>().is_none() {
                            cx.set_global(Browsers::default());
                        }
                        cx.global_mut::<Browsers>().driven.insert(chat.to_string(), tool);
                    }
                }
            }
            Ask::Hand { to, press, what, takes } => {
                if let Some(tab) = tab_of(chat, cx) {
                    tab.update(cx, |tab, cx| tab.agent_goes(to, press, what.as_deref(), takes, cx));
                }
            }
            Ask::Handoff(words) => {
                if open {
                    self.show_browser_tab(window, cx);
                } else {
                    // Another chat's page: said here, and banded on its tab.
                    ui::toast(window, cx, ui::Tone::Warning, words.clone());
                }
                if cx.try_global::<Browsers>().is_none() {
                    cx.set_global(Browsers::default());
                }
                let tab = cx.global::<Browsers>().made.get(chat).map(|made| made.tab.clone());
                let mut handoffs = std::mem::take(&mut cx.global_mut::<Browsers>().handoffs);
                handoffs.hand(chat, words, tab.as_ref(), cx);
                cx.global_mut::<Browsers>().handoffs = handoffs;
            }
        }
    }

    /// Open the tab without leaving the page the person is on.
    fn show_browser_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.make_panel(window, cx);
        if let Some(dock) = self.dock.clone() {
            dock.update(cx, |dock, cx| {
                dock.open(Tab::panel(Kind::Browser), window, cx);
            });
            cx.notify();
        }
    }

    fn size_browser(&mut self, chat: &str, size: Option<Sized>, cx: &mut Context<Self>) {
        if cx.try_global::<Browsers>().is_none() {
            cx.set_global(Browsers::default());
        }
        let all = cx.global_mut::<Browsers>();
        match size {
            Some(size) => all.sizes.insert(chat.to_string(), size),
            None => all.sizes.remove(chat),
        };
        let Some(made) = all.made.remove(chat) else {
            return;
        };
        size_page(&made, size, cx);
        cx.global_mut::<Browsers>().made.insert(chat.to_string(), made);
    }

    /// Called while drawing, with the chat that is open. Changes nothing when
    /// nothing changed.
    pub fn follow_browser(&mut self, chat: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = running() else {
            return;
        };
        // The browser tab on screen, if one is: its key and saved address.
        let front = self
            .dock
            .as_ref()
            .filter(|_| self.page == Page::Home)
            .and_then(|dock| {
                let dock = dock.read(cx);
                let active = dock.active().filter(|_| dock.is_open())?;
                dock.tabs()
                    .find(|(id, tab)| *id == active && tab.kind == Kind::Browser)
                    .map(|(_, tab)| (tab.key.clone(), tab.url.clone()))
            });
        let own = front.as_ref().is_some_and(|(key, _)| key.is_empty());
        let seen = front.as_ref().map(|(key, _)| if key.is_empty() { chat } else { key });
        browser.native.show(chat);
        // The agent's page is in front only when its own tab is.
        browser.native.tab_in_front(own);
        let made_tabs = tabs(cx);
        window_tabs::stop_unseen(seen, made_tabs.iter().map(|(page, tab)| (page, tab)), cx);
        let Some(page) = seen.map(str::to_string) else {
            return;
        };
        let (shown, made) = match cx.try_global::<Browsers>() {
            Some(all) => (all.shown == chat, all.made.contains_key(&page)),
            None => (false, false),
        };
        if made && (shown || !own) {
            return;
        }
        if cx.try_global::<Browsers>().is_none() {
            cx.set_global(Browsers::default());
        }
        if !made {
            let key = front.as_ref().map_or("", |(key, _)| key.as_str());
            let Some(new) = self.make_browser(browser, &page, key, window, cx) else {
                return;
            };
            let size = cx.global::<Browsers>().sizes.get(&page).copied();
            if size.is_some() {
                size_page(&new, size, cx);
            }
            let mut handoffs = std::mem::take(&mut cx.global_mut::<Browsers>().handoffs);
            handoffs.deliver(&page, &new.tab, cx);
            cx.global_mut::<Browsers>().handoffs = handoffs;
            if let Some(tool) = cx.global_mut::<Browsers>().driven.remove(&page) {
                new.tab.update(cx, |tab, cx| {
                    tab.agent(&tool, true, cx);
                    tab.agent(&tool, false, cx);
                });
            }
            cx.global_mut::<Browsers>().made.insert(page.clone(), new);
            // A tab of the person's kept from the last run opens where it was.
            if let Some(url) = front.and_then(|(_, url)| url).filter(|_| !own) {
                let blank = matches!(browser.native.page_of(&page).url().as_str(), "" | "about:blank");
                if blank {
                    self.load_address(&page, &url, cx);
                }
            }
        }
        cx.global_mut::<Browsers>().shown = chat.to_string();
    }

    fn make_browser(
        &mut self,
        browser: &Running,
        id: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Made> {
        let page = browser.native.page_of(id);
        let feeds = browser.native.take_feeds(id)?;
        let (named, at) = (key.to_string(), page.clone());
        let owner = id.to_string();
        let surface = cx.new(|cx| {
            Surface::new(page.clone(), feeds.painted, feeds.events, downloads(), window, cx)
        });
        let web = Rc::new(Chromium {
            page,
            surface: surface.clone(),
        });
        let tab = cx.new(|cx| {
            let mut tab = BrowserTab::new(web, skins(), window, cx);
            tab.history = History(saved_history());
            tab
        });
        let events = cx.subscribe_in(&tab, window, move |shell, tab, event: &TabEvent, window, cx| {
            match event {
                TabEvent::Screenshot(png) => {
                    let png = png.clone();
                    shell
                        .composer
                        .update(cx, |composer, cx| composer.stage_picture(png, cx));
                }
                // One page for each chat: what a page opens takes its place,
                // and Back returns.
                TabEvent::NewWindow(url) => tab.update(cx, |tab, cx| tab.open(url, window, cx)),
                TabEvent::History(addresses) => {
                    let all = tabs(cx);
                    window_tabs::share_history(addresses, tab, all.iter().map(|(_, tab)| tab), cx);
                    save_history(addresses.clone(), cx);
                }
                // A size the agent gave this page is over.
                TabEvent::Stop => {
                    // The button is on the page of the chat that is open.
                    if shell.selected.as_deref() == Some(owner.as_str()) {
                        shell.stop(cx);
                    }
                }
                TabEvent::Typed => {
                    if let Some(browser) = running() {
                        browser.native.person_typed(&owner);
                    }
                }
                // The dock tab takes the page's name, and keeps where it is.
                TabEvent::Title(title) => {
                    if let Some(dock) = &shell.dock {
                        let url = at.url();
                        dock.update(cx, |dock, cx| {
                            if title != "about:blank" {
                                dock.retitle(Kind::Browser, &named, title, cx);
                                dock.set_url(&named, &url, cx);
                            }
                        });
                    }
                }
                TabEvent::Picked(element) => {
                    let element = element.clone();
                    shell
                        .composer
                        .update(cx, |composer, cx| composer.add_element(element, window, cx));
                }
            }
        });
        Some(Made {
            tab,
            surface,
            _events: events,
        })
    }
}

//! The side panel (`aurora-panels`) as this window hosts it: made the first
//! time it is opened, kept on the open chat's project, and its width and tabs
//! remembered in the native look folder.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use aurora_composer::OpenTerminal;
use aurora_editor::{PanelEditor, WithDisk};
use aurora_host::{FakeHost, Host};
use aurora_panels::{Browsing, Dock, Kind, Registry, Snapshot, Surface, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::{AppContext as _, Context, Window};

use crate::{
    app_log, browser_tab,
    desktop::Desktop,
    documents,
    guarded_host::Guarded,
    look,
    pages::Page,
    phone,
    session::{project_at, Engine},
    shell::Shell,
};

const FILE: &str = "side-panel.json";
/// Where the Browser tab keeps its recent addresses (`browser_tab.rs`).
const HISTORY: &str = "browser-history.json";
const PAGE_WAIT: Duration = Duration::from_millis(100); // theme-exempt: waiting for the page, not motion
const PAGE_LOOKS: u32 = 100;

#[cfg(test)]
mod add_tests;

/// Addresses opened before, newest first; none is said when none were saved.
fn recent_addresses() -> Vec<String> {
    let Some(words) = look::folder().and_then(|f| std::fs::read_to_string(f.join(HISTORY)).ok())
    else {
        return Vec::new();
    };
    serde_json::from_str(&words).unwrap_or_else(|error| {
        app_log::warn(&format!("the browser's recent addresses were not read: {error}"));
        Vec::new()
    })
}

impl Shell {
    /// Whether the panel can be offered: it needs the engine (or a sample
    /// run) and an open chat.
    pub fn panel_possible(&self) -> bool {
        self.panel_host().is_some() && self.open_chat_at().is_some()
    }

    fn panel_host(&self) -> Option<Arc<dyn Host>> {
        match &self.engine {
            Engine::Sample => Some(
                self.panel_sample
                    .clone()
                    .unwrap_or_else(|| Arc::new(FakeHost::new())),
            ),
            engine => engine
                .link()
                .map(|link| Guarded::open(link, self.options.log_commands)),
        }
    }

    pub fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("open or close the side panel");
        self.make_panel(window, cx);
        let Some(dock) = self.dock.clone() else {
            return;
        };
        dock.update(cx, |dock, cx| dock.toggle(window, cx));
        // One right panel at a time.
        if dock.read(cx).is_open() && self.web_shown {
            self.web_shown = false;
            self.show_web_page(false, cx);
        }
        cx.notify();
    }

    /// Made as soon as there is a chat to hang it on, so that a terminal the
    /// agent opens can show itself. It starts closed.
    pub fn make_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock.is_some() {
            return;
        }
        let Some(engine) = self.panel_host() else {
            return;
        };
        let Some((chat, root)) = self.open_chat_at() else {
            return;
        };
        // The editor reads and writes files itself; the rest goes to the engine.
        let host: Arc<dyn Host> = Arc::new(WithDisk(Arc::new(Desktop(engine))));
        let editor = PanelEditor::new(host.clone());
        editor.set_root(Some(root.clone()));
        let shell = cx.weak_entity();
        let (addresses, pages) = (shell.clone(), shell.clone());
        let box_of = shell.clone();
        let mut registry = Registry::default()
            .with_terminal(Some(root.clone()))
            // Selected terminal lines become a pill in the open chat's box.
            .with_add_to_message(move |title, text, window, cx| {
                let added = box_of.update(cx, |shell, cx| {
                    shell
                        .composer
                        .update(cx, |composer, cx| composer.add_terminal_text(title, text, window, cx));
                });
                if let Err(error) = added {
                    app_log::warn(&format!("those terminal lines were not added: {error}"));
                }
            })
            .with_files(root)
            .with_agents(chat)
            .with_chat_body({
                let (chats, shell) = (self.side_chats.clone(), cx.weak_entity());
                // The panel asks while the window itself is being updated: the
                // chat is made when this is drawn.
                move |tab, _, cx| cx.new(|_| chats.beside(tab.key.clone(), shell.clone())).into()
            })
            .with_editor(editor.clone())
            .with_phone(phone::hooks(&shell))
            .with(Kind::Memory, aurora_panels::memory::page)
            .with(Kind::Canvas, |_, host, window, cx| aurora_canvas::page(host, window, cx))
            .with(Kind::Artifact, |tab, host, window, cx| {
                let chat = tab.parent.clone().unwrap_or_default();
                aurora_canvas::document_page(host, chat, tab.key.clone(), window, cx)
            })
            // A conversation listed in Project details.
            .with_open_chat(move |chat, _, _, cx| {
                if let Err(error) = shell.update(cx, |shell, cx| shell.open_chat(chat, cx)) {
                    app_log::warn(&format!("that conversation was not opened: {error}"));
                }
            });
        if browser_tab::offered() {
            registry = registry
                .with(Kind::Browser, browser_tab::page)
                .with_browsing(Browsing {
                    open: Box::new(move |key, url, _, cx| {
                        let opened = addresses.update(cx, |shell, cx| {
                            // With no key, the page of the chat that is open.
                            let page = match (key, shell.open_chat_at()) {
                                ("", Some((chat, _))) => chat,
                                ("", None) => return shell.fail("There is no browser page without a chat.".into(), cx),
                                _ => key.to_string(),
                            };
                            shell.load_address(&page, url, cx);
                        });
                        if let Err(error) = opened {
                            app_log::warn(&format!("that address was not opened: {error}"));
                        }
                    }),
                    closed: Box::new(move |key, cx| {
                        let (pages, key) = (pages.clone(), key.to_string());
                        // After the panel's own update: the page's views go too.
                        cx.defer(move |cx| {
                            let closed = pages.update(cx, |shell, cx| {
                                if let Some(page) = Some(key).filter(|k| !k.is_empty()).or_else(|| shell.selected.clone()) {
                                    browser_tab::forget(&page, cx);
                                }
                            });
                            if let Err(error) = closed {
                                app_log::warn(&format!("a browser page was not closed: {error}"));
                            }
                        });
                    }),
                    recent: Box::new(recent_addresses),
                });
        }
        let dock = cx.new(|cx| Dock::new(host, registry, Surface::Build, cx));
        if let Some(saved) = look::folder().and_then(|folder| saved(&folder)) {
            dock.update(cx, |dock, cx| dock.restore(saved, cx));
        }
        editor.attach(&dock, window, cx);
        documents::open_in_tabs(&dock, cx);
        // The message box's `@` lists the running terminal tabs.
        let shells = dock.downgrade();
        self.composer.update(cx, |composer, _| {
            composer.set_terminals(move |cx| {
                shells.upgrade().map_or_else(Vec::new, |dock| {
                    dock.read(cx)
                        .terminals(cx)
                        .into_iter()
                        .map(|shell| OpenTerminal {
                            id: shell.id,
                            title: shell.title,
                            shell: shell.shell,
                        })
                        .collect()
                })
            })
        });
        self.editor = Some(editor);
        dock.update(cx, |dock, cx| dock.watch(window, cx));
        self.panel_watch = Some(cx.observe(&dock, |shell, dock, cx| {
            let layout = dock.read(cx).save(cx);
            shell.save_panel(&layout, cx);
            let (open, _) = {
                let dock = dock.read(cx);
                crate::open_files::files(dock.tabs(), dock.active())
            };
            shell
                .composer
                .update(cx, |composer, _| composer.set_open_files(open));
            cx.notify();
        }));
        self.dock = Some(dock);
        // Open when the window last closed: open again, as it was.
        if std::mem::take(&mut self.reopen_panel) {
            if let Some(dock) = self.dock.clone() {
                dock.update(cx, |dock, cx| {
                    if !dock.is_open() {
                        dock.toggle(window, cx);
                    }
                });
            }
        }
    }

    /// Send the browser page `id` (a chat's, or the person's `user-N`) to an
    /// address.
    pub(crate) fn load_address(&mut self, id: &str, url: &str, cx: &mut Context<Self>) {
        let Some(browser) = browser_tab::for_engine() else {
            self.fail("The browser is not available.".into(), cx);
            return;
        };
        let page = browser.page_of(id);
        if page.ready() {
            page.navigate(url);
            return;
        }
        // A new page is made a moment after it is asked for, and drops what it
        // is told before that.
        let url = url.to_string();
        cx.spawn(async move |shell, cx| {
            for _ in 0..PAGE_LOOKS {
                cx.background_executor().timer(PAGE_WAIT).await;
                if page.ready() {
                    page.navigate(&url);
                    return;
                }
            }
            let _ = shell.update(cx, |shell, cx| {
                shell.fail(format!("The browser page did not start, so {url} was not opened."), cx)
            });
        })
        .detach();
    }

    /// A chat row's "Open in side panel": that chat beside the open one.
    pub fn open_in_side_panel(&mut self, chat: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((project, found)) = self.rail.find(chat) else {
            return;
        };
        let mut tab = Tab::panel(Kind::Chat);
        tab.key = chat.to_string();
        tab.title = found.title.clone();
        tab.surface = Some(if project.root.is_empty() {
            Surface::Chat
        } else {
            Surface::Build
        });
        if self.open_chat_at().is_none() {
            self.fail("Open a chat first: the panel hangs on one.".into(), cx);
            return;
        }
        self.open_tab_in_panel(tab, window, cx);
    }

    /// A project's "Open in integrated terminal".
    pub fn open_project_terminal(&mut self, root: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.make_panel(window, cx);
        if let Some(dock) = self.dock.clone() {
            self.show_page(Page::Home, cx);
            dock.update(cx, |dock, cx| dock.terminal_at(root.to_string(), None, window, cx));
            cx.notify();
        } else {
            self.fail("Open a chat first: the panel hangs on one.".into(), cx);
        }
    }

    pub fn show_chat_details(&mut self, chat: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self.rail.find(chat).map(|(_, chat)| chat.title.clone()) else {
            return;
        };
        let mut tab = Tab::panel(Kind::Session);
        tab.key = chat.to_string();
        tab.title = title.into();
        self.open_tab_in_panel(tab, window, cx);
    }

    pub fn show_project_details(&mut self, root: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut tab = Tab::panel(Kind::Project);
        tab.key = root.to_string();
        tab.title = project_at(root).name.into();
        self.open_tab_in_panel(tab, window, cx);
    }

    /// A file link from a reply (`ui::open_link` has already checked that it
    /// lies in the project): an editor tab, never Windows.
    pub fn open_linked_file(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.make_panel(window, cx);
        if let Some(dock) = self.dock.clone() {
            self.show_page(Page::Home, cx);
            let file = path.to_string_lossy().into_owned();
            if !dock.update(cx, |dock, cx| dock.open_file(&file, 1, 1, window, cx)) {
                self.fail(format!("That file could not be opened: {file}"), cx);
            }
        }
    }

    pub fn open_tab_in_panel(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.make_panel(window, cx);
        if let Some(dock) = self.dock.clone() {
            self.show_page(Page::Home, cx);
            dock.update(cx, |dock, cx| {
                dock.open(tab, window, cx);
            });
            cx.notify();
        }
    }

    fn open_chat_at(&self) -> Option<(String, String)> {
        let chat = self.selected.clone()?;
        let mut root = self.rail.find(&chat)?.0.root.clone();
        // An Aurora Chat has no project; the panel's project tabs, hidden on
        // that side, keep the first one.
        if root.is_empty() {
            root = self.rail.groups.first()?.project.root.clone();
        }
        Some((chat, root))
    }

    /// Keep the panel on the open chat. Called while drawing, which is where
    /// the window is at hand; both calls do nothing when nothing changed.
    pub fn follow_chat_in_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(dock), Some((chat, root))) = (self.dock.clone(), self.open_chat_at()) else {
            return;
        };
        if let Some(editor) = &self.editor {
            editor.set_root(Some(root.clone()));
        }
        let side = if self.chat_surface() {
            Surface::Chat
        } else {
            Surface::Build
        };
        dock.update(cx, |dock, cx| {
            dock.set_surface(side, window, cx);
            dock.set_project(root, window, cx);
            dock.set_parent(chat.clone(), window, cx);
        });
        // Only on a switch: a tab the person picks afterwards is theirs.
        if self.panel_chat.as_ref() != Some(&chat) {
            self.panel_chat = Some(chat.clone());
            self.keep_documents_with_chat(&chat, window, cx);
        }
        self.follow_browser(&chat, window, cx);
    }

    /// Whether the window may close now. With unsaved files it asks first and
    /// closes on the answer.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let unsaved = self
            .dock
            .as_ref()
            .is_some_and(|dock| dock.read(cx).has_unsaved_files());
        if !unsaved || self.close_confirmed {
            return true;
        }
        let shell = cx.entity();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: "Close without saving?".into(),
                message: "Some open files have changes that are not saved. They will be lost.".into(),
                action: "Close without saving".into(),
                destructive: true,
            },
            move |window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.close_confirmed = true;
                    shell.remember_now(window, cx);
                });
                window.remove_window();
            },
        );
        false
    }

    /// Written once a drag or a run of changes has settled.
    fn save_panel(&mut self, snapshot: &Snapshot, cx: &mut Context<Self>) {
        let words = match serde_json::to_string(snapshot) {
            Ok(words) => words,
            Err(error) => {
                app_log::warn(&format!("the side panel's width was not saved: {error}"));
                return;
            }
        };
        if words == self.panel_saved {
            return;
        }
        self.panel_saved = words.clone();
        let wait = cx.background_executor().timer(theme::motion::SLOW);
        // Replacing the task drops the write that had not happened yet.
        self.panel_write = Some(cx.background_executor().spawn(async move {
            wait.await;
            let Some(folder) = look::folder() else {
                return;
            };
            let written = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(folder.join(FILE), words));
            if let Err(error) = written {
                app_log::warn(&format!("the side panel's width was not saved: {error}"));
            }
        }));
    }
}

/// `None` when there is nothing saved or it cannot be read.
fn saved(folder: &Path) -> Option<Snapshot> {
    let words = std::fs::read_to_string(folder.join(FILE)).ok()?;
    match serde_json::from_str(&words) {
        Ok(snapshot) => Some(snapshot),
        Err(error) => {
            app_log::warn(&format!("the saved side panel was not read: {error}"));
            None
        }
    }
}

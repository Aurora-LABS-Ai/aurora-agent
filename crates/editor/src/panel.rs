//! The side panel's file tabs: `aurora_panels` owns the tab and asks this for
//! what goes in it. The view is built when a tab is shown and dropped when it
//! is hidden; the text, cursor, scroll and undo history stay in [`Editors`]
//! until the tab is closed.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_host::Host;
use aurora_panels::{CloseTab, Dock, FileEditor};
use aurora_ui as ui;
use gpui_kit::*;

use crate::document::{Place, Problem};
use crate::pane::Pane;
use crate::paths;
use crate::store::{editors, request_close, Editors, EditorsEvent};

pub struct PanelEditor {
    host: Arc<dyn Host>,
    root: RefCell<Option<String>>,
    events: RefCell<Option<Subscription>>,
}

impl PanelEditor {
    /// `host` is the one wrapped in [`crate::WithDisk`].
    pub fn new(host: Arc<dyn Host>) -> Rc<Self> {
        Rc::new(Self {
            host,
            root: RefCell::new(None),
            events: RefCell::new(None),
        })
    }

    /// The project's folder, for the path above the text.
    pub fn set_root(&self, root: Option<String>) {
        *self.root.borrow_mut() = root;
    }

    /// Once the dock exists: keep its tab titles and unsaved dots right.
    pub fn attach(&self, dock: &Entity<Dock>, window: &mut Window, cx: &mut App) {
        let store = self.store(window, cx);
        let dock = dock.downgrade();
        let events = window.subscribe(&store, cx, move |store, event, window, cx| {
            let path = match event {
                EditorsEvent::Status { path } => path,
                EditorsEvent::Link { from, href } => {
                    match paths::linked_file(from, href) {
                        // A share is another machine: opening it signs in there.
                        Some(file) if !file.replace('\\', "/").starts_with("//") => {
                            let _ = dock.update(cx, |dock, cx| {
                                dock.open_file(&file, 1, 1, window, cx)
                            });
                        }
                        // Web and mail addresses open; the rest is refused and said.
                        _ => ui::open_link(href, window, cx),
                    }
                    return;
                }
            };
            let Some(document) = store.read(cx).find(path) else {
                return;
            };
            let document = document.read(cx);
            let (dirty, name) = (document.dirty(), paths::file_name(path));
            let title = if matches!(document.problem, Some(Problem::Deleted)) {
                format!("{name} (deleted)")
            } else {
                name.to_string()
            };
            let _ = dock.update(cx, |dock, cx| {
                dock.file_changed(path, title, icon(path), dirty, cx)
            });
        });
        *self.events.borrow_mut() = Some(events);
    }

    fn store(&self, window: &mut Window, cx: &mut App) -> Entity<Editors> {
        let store = editors(&self.host, window, cx);
        store.update(cx, |store, _| store.root = self.root.borrow().clone());
        store
    }
}

fn icon(path: &str) -> ui::Name {
    if paths::picture(path).is_some() {
        ui::Name::Image
    } else if paths::language(path).1 == "Plain text" {
        ui::Name::FileRead
    } else {
        ui::Name::CodeIndex
    }
}

impl FileEditor for PanelEditor {
    fn open(
        &self,
        path: &str,
        line: usize,
        column: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        let store = self.store(window, cx);
        // A newly read file takes the keyboard once its text is there. The
        // panel's (1, 1) for a file already open moves nothing.
        if (line, column) != (1, 1) || store.read(cx).find(path).is_none() {
            self.reveal(path, line, column, window, cx);
        }
        self.view(path, window, cx)
    }

    fn view(&self, path: &str, window: &mut Window, cx: &mut App) -> AnyView {
        let store = self.store(window, cx);
        cx.new(|cx| {
            let mut pane = Pane::new(store, path, window, cx);
            // A tab just chosen is for typing in.
            pane.wants_focus = true;
            pane
        })
        .into()
    }

    fn reveal(&self, path: &str, line: usize, column: usize, window: &mut Window, cx: &mut App) {
        let place = Place {
            column: Some(column),
            ..Place::line(line)
        };
        self.store(window, cx)
            .update(cx, |store, cx| store.open_at(path, place, window, cx));
    }

    fn closed(&self, path: &str, cx: &mut App) {
        if let Some(store) = Editors::shared(cx) {
            store.update(cx, |store, cx| store.close(path, cx));
        }
    }

    /// The editor's own question: Save and close, Close without saving, Cancel.
    fn request_close(
        &self,
        path: &str,
        _: bool,
        window: &mut Window,
        cx: &mut App,
        then: CloseTab,
    ) {
        let store = self.store(window, cx);
        request_close(&store, path, window, cx, move |window, cx| then(window, cx));
    }
}

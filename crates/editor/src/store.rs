//! Every open file, one per path, whatever view shows it. The panel's tabs come
//! and go; the documents here live until their tab is closed.

use aurora_theme::{Role, TextRole};
use std::sync::Arc;

use aurora_host::{Host, Value};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::WindowExt as _;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

mod agent;
mod autosave;

pub use autosave::AutoSave;

use crate::document::{Document, DocumentEvent, Place, Problem};
use crate::paths;

pub enum EditorsEvent {
    /// A file's tab mark changed: ask `is_dirty` again.
    Status { path: SharedString },
    /// A link was clicked in a rendered page: the panel opens it.
    Link { from: SharedString, href: SharedString },
}

struct Open {
    key: String,
    document: Entity<Document>,
    _events: Subscription,
}

pub struct Editors {
    pub(crate) host: Arc<dyn Host>,
    open: Vec<Open>,
    /// The project's folder, for the path shown above the text.
    pub root: Option<String>,
    /// New files open with word wrap.
    pub wrap: bool,
    _watch: Task<()>,
    _agent: Vec<Task<()>>,
    pub auto_save: AutoSave,
    _settings: Task<()>,
    _activation: Subscription,
}

impl EventEmitter<EditorsEvent> for Editors {}

struct Shared(Entity<Editors>);
impl Global for Shared {}

/// The one store of this app, made on first use.
pub fn editors(host: &Arc<dyn Host>, window: &mut Window, cx: &mut App) -> Entity<Editors> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let host = host.clone();
    let store = cx.new(|cx| Editors::new(host, window, cx));
    cx.set_global(Shared(store.clone()));
    store
}

impl Editors {
    /// The app's store, if a file was ever opened.
    pub fn shared(cx: &App) -> Option<Entity<Editors>> {
        cx.try_global::<Shared>().map(|shared| shared.0.clone())
    }

    pub fn new(host: Arc<dyn Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let changes = host.events("fs-changed");
        let watch = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = changes.recv().await {
                if this
                    .update_in(cx, |this, window, cx| this.disk_changed(&event, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut store = Self {
            host,
            open: Vec::new(),
            root: None,
            wrap: false,
            _watch: watch,
            _agent: Vec::new(),
            auto_save: AutoSave::Off,
            _settings: Task::ready(()),
            _activation: cx.observe_window_activation(window, Self::window_left),
        };
        store._agent = store.listen(window, cx);
        store.read_auto_save(cx);
        store
    }

    fn disk_changed(&mut self, event: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(changed) = event.get("paths").and_then(Value::as_array) else {
            return;
        };
        let changed: Vec<String> = changed
            .iter()
            .filter_map(Value::as_str)
            .map(paths::key)
            .collect();
        for open in &self.open {
            if changed.contains(&open.key) {
                open.document
                    .update(cx, |document, cx| document.check_disk(window, cx));
            }
        }
    }

    pub fn find(&self, path: &str) -> Option<Entity<Document>> {
        let key = paths::key(path);
        self.open
            .iter()
            .find(|o| o.key == key)
            .map(|o| o.document.clone())
    }

    /// The document for `path`; a second request gives the same one.
    pub fn open(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<Document> {
        if let Some(found) = self.find(path) {
            return found;
        }
        let shared: SharedString = path.to_string().into();
        let document = cx.new(|cx| {
            Document::new(self.host.clone(), shared.clone(), self.wrap, window, cx)
        });
        let root = self.root.clone();
        let auto_save = self.auto_save;
        document.update(cx, |document, _| {
            document.git.root = root;
            document.auto_save = auto_save;
        });
        self.read_auto_save(cx);
        let events = cx.subscribe(&document, |_, document, event, cx| {
            let DocumentEvent::Status = event;
            let path = document.read(cx).path.clone();
            cx.emit(EditorsEvent::Status { path });
        });
        self.open.push(Open {
            key: paths::key(path),
            document: document.clone(),
            _events: events,
        });
        document
    }

    /// Open the file and go to a line, column or range in it.
    pub fn open_at(&mut self, path: &str, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.open(path, window, cx).update(cx, |document, cx| {
            document.pending = Some(place);
            cx.notify();
        });
    }

    pub fn is_dirty(&self, path: &str, cx: &App) -> bool {
        self.find(path).is_some_and(|d| d.read(cx).dirty())
    }

    /// For the question before the window closes.
    pub fn dirty_paths(&self, cx: &App) -> Vec<SharedString> {
        self.open
            .iter()
            .map(|o| o.document.read(cx))
            .filter(|d| d.dirty())
            .map(|d| d.path.clone())
            .collect()
    }

    /// Save every changed file. A file that could not be saved and is not
    /// `shown` (whose tab says why itself) is named in a notice.
    pub fn save_all(&mut self, shown: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        for open in &self.open {
            let document = open.document.clone();
            if !document.read(cx).dirty() {
                continue;
            }
            let saved = document.update(cx, |document, cx| document.save(window, cx));
            cx.spawn_in(window, async move |_, cx| {
                if saved.await || document.entity_id() == shown {
                    return;
                }
                let _ = cx.update(|window, cx| {
                    let file = document.read(cx);
                    let why = match &file.problem {
                        Some(Problem::SaveFailed(error)) => error.clone(),
                        _ => "Open its tab to see why.".into(),
                    };
                    let words = format!("Could not save {}. {why}", paths::file_name(&file.path));
                    ui::toast(window, cx, ui::Tone::Danger, words);
                });
            })
            .detach();
        }
    }

    /// Drop everything held for the file. Unsaved text is lost: ask with
    /// [`request_close`] first.
    pub fn close(&mut self, path: &str, cx: &mut Context<Self>) {
        let key = paths::key(path);
        self.open.retain(|o| o.key != key);
        cx.notify();
    }
}

/// Close a file's tab. With unsaved changes it asks first; `then` removes the
/// tab and runs only when the file may go.
pub fn request_close(
    store: &Entity<Editors>,
    path: &str,
    window: &mut Window,
    cx: &mut App,
    then: impl Fn(&mut Window, &mut App) + 'static,
) {
    let path: SharedString = path.to_string().into();
    let store = store.clone();
    let done = std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
        then(window, cx);
    });
    let Some(document) = store.read(cx).find(&path).filter(|d| d.read(cx).dirty()) else {
        store.update(cx, |store, cx| store.close(&path, cx));
        done(window, cx);
        return;
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        let t = theme::get(cx);
        let (close_store, close_path, close_done) = (store.clone(), path.clone(), done.clone());
        let (save_store, save_path, save_done) = (store.clone(), path.clone(), done.clone());
        let save_document = document.clone();
        dialog
            .title("Save your changes?")
            .close_button(false)
            .centered()
            .child(
                div()
                    .text_role(Role::Name, cx)
                    .line_height(relative(theme::LINE_BODY))
                    .text_color(t.color.text_muted)
                    .child(format!(
                        "{} has changes that are not saved.",
                        paths::file_name(&path)
                    )),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        ui::button("close-cancel", "Cancel", ui::ButtonKind::Secondary, cx)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ui::button("close-discard", "Close without saving", ui::ButtonKind::Danger, cx)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                close_store.update(cx, |store, cx| store.close(&close_path, cx));
                                close_done(window, cx);
                            }),
                    )
                    .child(
                        ui::button("close-save", "Save and close", ui::ButtonKind::Primary, cx)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let saved = save_document
                                    .update(cx, |document, cx| document.save(window, cx));
                                let (store, path, done) =
                                    (save_store.clone(), save_path.clone(), save_done.clone());
                                // A failed save keeps the tab; its banner says why.
                                window
                                    .spawn(cx, async move |cx| {
                                        if saved.await {
                                            let _ = cx.update(|window, cx| {
                                                store.update(cx, |store, cx| store.close(&path, cx));
                                                done(window, cx);
                                            });
                                        }
                                    })
                                    .detach();
                            }),
                    ),
            )
    });
}

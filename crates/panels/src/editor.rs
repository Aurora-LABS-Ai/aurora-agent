//! File tabs. The editor package owns the document and its view; the dock keeps
//! only the path, the title and the unsaved mark, and never reads a file.
//!
//! One file has one tab, however its path is spelled. The view is built when the
//! tab is shown and dropped when it is hidden; the editor keeps the text, the
//! cursor and the undo history until the tab is closed.
use super::*;
use std::rc::Rc;

/// Removes the tab. The editor calls it once the file may go.
pub type CloseTab = Rc<dyn Fn(&mut Window, &mut App)>;

/// What a file tab holds. Lines and columns count from 1; `(1, 1)` from the
/// dock means "no particular place".
pub trait FileEditor {
    /// The tab is being shown for the first time, at this place.
    fn open(
        &self,
        path: &str,
        line: usize,
        column: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView;

    /// The tab is shown again. Keep the cursor and scroll where they were.
    fn view(&self, path: &str, window: &mut Window, cx: &mut App) -> AnyView {
        self.open(path, 1, 1, window, cx)
    }

    /// The file is already open and somebody asked for a place in it.
    fn reveal(&self, path: &str, line: usize, column: usize, window: &mut Window, cx: &mut App) {
        drop(self.open(path, line, column, window, cx));
    }

    /// The tab is gone: release the file. Unsaved text is already dealt with.
    fn closed(&self, path: &str, cx: &mut App);

    /// Somebody asked to close the tab. Ask about unsaved changes, then call
    /// `then` if the tab may go; call nothing to keep it. An editor with its own
    /// question (Save / Close without saving / Cancel) overrides this.
    fn request_close(
        &self,
        path: &str,
        dirty: bool,
        window: &mut Window,
        cx: &mut App,
        then: CloseTab,
    ) {
        if !dirty {
            then(window, cx);
            return;
        }
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let title = format!("Discard changes to {name}?");
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: title.into(),
                message: "Close without saving? Your changes will be lost.".into(),
                action: "Discard changes".into(),
                destructive: true,
            },
            move |window, cx| then(window, cx),
        );
    }
}

pub(super) struct Document {
    pub icon: ui::Name,
    pub dirty: bool,
    /// The place asked for before the view was first built.
    pub pending: Option<(usize, usize)>,
}

/// Two spellings of one path are one file.
fn same_file(a: &str, b: &str) -> bool {
    let plain = |p: &str| {
        let p = p.replace('\\', "/");
        if cfg!(windows) {
            p.to_lowercase()
        } else {
            p
        }
    };
    plain(a) == plain(b)
}

impl Registry {
    pub fn with_editor(mut self, editor: Rc<dyn FileEditor>) -> Self {
        self.editor = Some(editor);
        self
    }
}

impl Dock {
    fn file_tab(&self, path: &str) -> Option<(Id, String)> {
        self.layout
            .entries
            .iter()
            .find(|(_, t)| t.kind == Kind::File && same_file(&t.key, path))
            .map(|(id, t)| (*id, t.key.clone()))
    }

    /// Show `path` in a file tab, opening one only when it has none.
    pub fn open_file(
        &mut self,
        path: &str,
        line: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.registry.editor.clone() else {
            return false;
        };
        if path.is_empty() || self.layout.surface != Surface::Build {
            return false;
        }
        let place = (line.max(1), column.max(1));
        if let Some((id, key)) = self.file_tab(path) {
            self.select(id, window, cx);
            if place != (1, 1) {
                editor.reveal(&key, place.0, place.1, window, cx);
            }
            return true;
        }
        let mut tab = Tab::panel(Kind::File);
        tab.key = path.into();
        tab.title = path.rsplit(['/', '\\']).next().unwrap_or(path).into();
        if !self.layout.insert(tab, None) {
            return false;
        }
        let id = self.active().expect("inserted file");
        self.documents.insert(
            id,
            Document {
                icon: ui::Name::FileRead,
                dirty: false,
                pending: Some(place),
            },
        );
        self.sync(window, cx);
        true
    }

    /// Call from the editor's observer after an edit, a save or a rename.
    pub fn file_changed(
        &mut self,
        path: &str,
        title: String,
        icon: ui::Name,
        dirty: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((id, _)) = self.file_tab(path) else {
            return;
        };
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        doc.icon = icon;
        doc.dirty = dirty;
        if let Some((_, tab)) = self.layout.entries.iter_mut().find(|(i, _)| *i == id) {
            tab.title = title;
        }
        cx.notify();
    }

    /// For the question before the whole window closes.
    pub fn has_unsaved_files(&self) -> bool {
        self.documents.values().any(|d| d.dirty)
    }

    pub(super) fn close_file(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editor), Some(doc)) = (self.registry.editor.clone(), self.documents.get(&id))
        else {
            return;
        };
        let Some((_, tab)) = self.layout.entries.iter().find(|(i, _)| *i == id) else {
            return;
        };
        let (path, dirty) = (tab.key.clone(), doc.dirty);
        let dock = cx.weak_entity();
        let (owner, file) = (editor.clone(), path.clone());
        let then: CloseTab = Rc::new(move |window, cx| {
            // Deferred: the editor may call this while the dock is being updated.
            let (dock, owner, file) = (dock.clone(), owner.clone(), file.clone());
            window.defer(cx, move |window, cx| {
                let _ = dock.update(cx, |dock, cx| {
                    if dock.documents.remove(&id).is_some() {
                        owner.closed(&file, cx);
                        dock.close_now(id, window, cx);
                    }
                });
            });
        });
        editor.request_close(&path, dirty, window, cx, then);
    }
}

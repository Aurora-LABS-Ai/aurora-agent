//! One open file: its text or picture, what it looked like on disk, and every
//! way it is read and written. Views are thrown away when a tab is hidden; this
//! stays until the tab is closed.

use std::sync::Arc;

use aurora_host::Host;
use gpui_kit::component::input::{EditorState, FoldRange, InputEvent, Rope, TabSize};
use gpui_kit::*;

use crate::disk;
use crate::files::{self, Read, WriteError};
use crate::folds;
use crate::format::{self, Format, Indent};
use crate::paths;
use crate::store::AutoSave;

mod agent;
mod autosave;
mod brackets;

pub use agent::Agent;
mod git;
pub use git::Git;

/// A clean file larger than this gives its text back when its tab is hidden.
const DROP_WHEN_HIDDEN: usize = 1024 * 1024;

pub enum Content {
    Loading,
    /// The engine's own words.
    Failed(String),
    Text(Box<Text>),
    Picture {
        image: Arc<Image>,
        size: Option<(u32, u32)>,
        bytes: u64,
    },
    Binary {
        bytes: u64,
    },
    TooLarge {
        bytes: u64,
    },
    /// The text was given back while hidden; it is read again when shown.
    Unloaded {
        selection: std::ops::Range<usize>,
        scroll: Point<Pixels>,
    },
}

pub struct Text {
    pub editor: Entity<EditorState>,
    pub format: Format,
    pub indent: Indent,
    /// The text as it is on disk. Cheap to hold: a rope shares its pieces.
    saved: Rope,
    stamp: String,
    pub readonly: bool,
    /// Never changed since it was read, so nothing is lost by reading again.
    touched: bool,
    _changes: Subscription,
    /// For languages folded by indentation: the fold places last handed to
    /// the editor, and the watch that puts them back after the highlighter's.
    folds: Vec<FoldRange>,
    _refold: Option<Subscription>,
}

/// What needs the person's attention, shown above the text.
#[derive(Debug)]
pub enum Problem {
    SaveFailed(String),
    /// Changed on disk while it has unsaved changes here.
    Conflict {
        theirs: String,
        format: Format,
        stamp: String,
    },
    /// Gone from disk. The text is kept here and counts as unsaved.
    Deleted,
    /// Changed on disk into something that cannot be read as text.
    Unreadable(String),
}

/// Where to go once the text is on screen. Lines and columns count from 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub line: usize,
    pub column: Option<usize>,
    pub end_line: Option<usize>,
    pub end_column: Option<usize>,
}

impl Place {
    pub fn line(line: usize) -> Self {
        Self {
            line,
            ..Default::default()
        }
    }

    /// `12`, `12:4` or `12,4`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().split([':', ',']).map(str::trim);
        let line = parts.next()?.parse().ok().filter(|&l| l > 0)?;
        let column = match parts.next() {
            None | Some("") => None,
            Some(c) => Some(c.parse().ok().filter(|&c| c > 0)?),
        };
        parts
            .next()
            .is_none()
            .then_some(Self {
                column,
                ..Self::line(line)
            })
    }

    /// The selection this asks for: a caret, or the range to its end.
    pub fn range(&self, text: &Rope) -> std::ops::Range<usize> {
        use gpui_kit::component::input::{Position, RopeExt as _};
        let last = text.lines_len().saturating_sub(1);
        let at = |line: usize, column: Option<usize>, end: bool| {
            let row = line.saturating_sub(1).min(last);
            let column = column.map_or(if end { usize::MAX } else { 0 }, |c| c - 1);
            text.position_to_offset(&Position::new(row as u32, column.min(u32::MAX as usize) as u32))
        };
        let start = at(self.line, self.column, false);
        let end = match (self.end_line, self.end_column) {
            (None, None) => start,
            (line, column) => at(line.unwrap_or(self.line), column, true).max(start),
        };
        start..end
    }
}

pub enum DocumentEvent {
    /// The tab's title or dirty mark changed.
    Status,
}

pub struct Document {
    host: Arc<dyn Host>,
    pub path: SharedString,
    pub content: Content,
    pub problem: Option<Problem>,
    pub pending: Option<Place>,
    pub wrap: bool,
    /// Markdown drawn as a page instead of its text.
    pub rendered: bool,
    dirty: bool,
    pub saving: bool,
    pub agent: Agent,
    pub git: Git,
    brackets: brackets::Brackets,
    pub auto_save: AutoSave,
    auto_timer: Option<Task<()>>,
    /// Numbers reads, so a slow old answer never lands over a newer one.
    read_serial: u64,
}

impl EventEmitter<DocumentEvent> for Document {}

impl Document {
    pub fn new(
        host: Arc<dyn Host>,
        path: SharedString,
        wrap: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut document = Self {
            host,
            path,
            content: Content::Loading,
            problem: None,
            pending: None,
            wrap,
            rendered: false,
            dirty: false,
            saving: false,
            read_serial: 0,
            agent: Agent::default(),
            git: Git::default(),
            brackets: Default::default(),
            auto_save: AutoSave::default(),
            auto_timer: None,
        };
        document.rendered = paths::is_markdown(&document.path);
        document.load(window, cx);
        document
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }

    pub fn text(&self) -> Option<&Text> {
        match &self.content {
            Content::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn editor(&self) -> Option<Entity<EditorState>> {
        self.text().map(|t| t.editor.clone())
    }

    /// Read the file and hand the answer to `then` on the window's thread.
    fn read(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<Loaded, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.read_serial += 1;
        let serial = self.read_serial;
        let host = self.host.clone();
        let path = self.path.to_string();
        let work = cx.background_spawn(async move { load(&host, &path).await });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.read_serial == serial {
                    then(this, loaded, window, cx);
                }
            });
        })
        .detach();
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read(window, cx, |this, loaded, window, cx| {
            let restore = match &this.content {
                Content::Unloaded { selection, scroll } => Some((selection.clone(), *scroll)),
                _ => None,
            };
            this.content = match loaded {
                Ok(Loaded::Text {
                    text,
                    format,
                    readonly,
                    stamp,
                    indent,
                }) => {
                    let editor = this.new_editor(text, indent, window, cx);
                    if let Some((selection, scroll)) = restore {
                        editor.update(cx, |state, cx| {
                            state.set_selected_range(selection, cx);
                            state.set_scroll_offset(scroll, cx);
                        });
                    }
                    let saved = editor.read(cx).text().clone();
                    let changes = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
                        if matches!(event, InputEvent::Change) {
                            this.changed(cx);
                            this.auto_save_later(window, cx);
                        }
                    });
                    let refold = folds::by_indent(&paths::language(&this.path).0).then(|| {
                        cx.observe(&editor, |this, _, cx| this.refold(false, cx))
                    });
                    Content::Text(Box::new(Text {
                        editor,
                        format,
                        indent,
                        saved,
                        stamp,
                        readonly,
                        touched: false,
                        _changes: changes,
                        folds: Vec::new(),
                        _refold: refold,
                    }))
                }
                Ok(Loaded::Picture { image, size, bytes }) => Content::Picture { image, size, bytes },
                Ok(Loaded::Binary(bytes)) => Content::Binary { bytes },
                Ok(Loaded::TooLarge(bytes)) => Content::TooLarge { bytes },
                Ok(Loaded::Missing) => Content::Failed("The file does not exist.".into()),
                Err(error) => Content::Failed(error),
            };
            this.refold(true, cx);
            this.git_read(cx);
            this.color_brackets(false, cx);
            cx.emit(DocumentEvent::Status);
            cx.notify();
        });
    }

    /// Fold places by indentation. `changed`: work them out even if the editor
    /// still holds the ones given last.
    fn refold(&mut self, changed: bool, cx: &mut Context<Self>) {
        let Content::Text(text) = &mut self.content else {
            return;
        };
        if text._refold.is_none() {
            return;
        }
        let state = text.editor.read(cx);
        if !changed && state.fold_candidates() == text.folds.as_slice() {
            return;
        }
        let wanted = folds::indent_folds(&state.text().to_string(), text.indent.width);
        text.editor.update(cx, |state, cx| {
            state.apply_highlighter_fold_candidates(wanted, cx)
        });
        text.folds = text.editor.read(cx).fold_candidates().to_vec();
    }

    fn new_editor(
        &self,
        text: String,
        indent: Indent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        let (language, _) = paths::language(&self.path);
        let wrap = self.wrap;
        cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .folding(true)
                .indent_guides(true)
                .tab_size(TabSize {
                    tab_size: indent.width,
                    hard_tabs: indent.tabs,
                })
                .soft_wrap(wrap)
                // The menu is `pane::menu`.
                .context_menu(false)
                .default_value(text)
        })
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let Content::Text(text) = &mut self.content else {
            return;
        };
        text.touched = true;
        self.refold(true, cx);
        self.git_changed(cx);
        self.color_brackets(true, cx);
        self.mark(cx);
        cx.notify();
    }

    /// Unsaved: the text differs from the disk's, or the disk has none.
    fn mark(&mut self, cx: &mut Context<Self>) {
        let Content::Text(text) = &self.content else {
            return;
        };
        let now = text.editor.read(cx).text();
        let dirty = matches!(self.problem, Some(Problem::Deleted))
            || now.len() != text.saved.len()
            || *now != text.saved;
        if dirty != self.dirty {
            self.dirty = dirty;
            cx.emit(DocumentEvent::Status);
        }
    }

    pub fn set_wrap(&mut self, wrap: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.wrap = wrap;
        if let Some(editor) = self.editor() {
            editor.update(cx, |state, cx| state.set_soft_wrap(wrap, window, cx));
        }
        cx.notify();
    }

    /// The tab is on screen again.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.content {
            Content::Unloaded { .. } => self.load(window, cx),
            Content::Failed(_) => {
                self.content = Content::Loading;
                self.load(window, cx);
            }
            _ => self.check_disk(window, cx),
        }
    }

    /// The tab is off screen: a large file that was never changed gives its
    /// text back and keeps only where the reader was.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        let Content::Text(text) = &self.content else {
            return;
        };
        let state = text.editor.read(cx);
        if self.dirty
            || self.saving
            || self.problem.is_some()
            || text.touched
            || state.text().len() < DROP_WHEN_HIDDEN
        {
            return;
        }
        self.content = Content::Unloaded {
            selection: state.selected_range(),
            scroll: state.scroll_offset(),
        };
    }

    /// Look whether the file changed under us, and take the change in when
    /// nothing of ours would be lost.
    pub fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look(false, window, cx);
    }

    /// `after_save`: a save was refused because the file changed, so whatever
    /// is found, the person is told why nothing was written.
    fn look(&mut self, after_save: bool, window: &mut Window, cx: &mut Context<Self>) {
        match &self.content {
            Content::Text(_) if !self.saving => {}
            Content::Picture { .. } | Content::Binary { .. } | Content::TooLarge { .. } => {
                return self.load(window, cx)
            }
            _ => return,
        }
        self.read(window, cx, move |this, loaded, window, cx| {
            let Content::Text(text) = &mut this.content else {
                return;
            };
            if this.saving {
                return;
            }
            match loaded {
                Ok(Loaded::Text {
                    text: theirs,
                    format,
                    readonly,
                    stamp,
                    ..
                }) => {
                    text.readonly = readonly;
                    if stamp == text.stamp {
                        if !matches!(this.problem, Some(Problem::SaveFailed(_))) {
                            this.problem = None;
                        }
                        this.mark(cx);
                    } else if this.dirty {
                        this.problem = Some(Problem::Conflict {
                            theirs,
                            format,
                            stamp,
                        });
                    } else {
                        this.problem = None;
                        this.take(theirs, format, stamp, window, cx);
                        this.git_read(cx);
                    }
                }
                Ok(Loaded::Missing) => {
                    this.problem = Some(Problem::Deleted);
                    this.mark(cx);
                }
                // No longer text. A clean tab shows what is there now; unsaved
                // text stays, and saving over the new file has to be chosen.
                Ok(other) => {
                    if this.dirty {
                        let why = match other {
                            Loaded::TooLarge(_) => "it is now too large to read",
                            _ => "it is no longer a text file",
                        };
                        this.problem = Some(Problem::Unreadable(why.into()));
                    } else {
                        this.problem = None;
                        this.dirty = false;
                        this.content = Content::Loading;
                        this.load(window, cx);
                    }
                }
                // Unreadable for a moment (being written): the next change tries
                // again. After a refused save the person is told.
                Err(error) => {
                    if !after_save {
                        return;
                    }
                    this.problem = Some(Problem::SaveFailed(error.clone()));
                }
            }
            this.mark_agent(cx);
            cx.emit(DocumentEvent::Status);
            cx.notify();
        });
    }

    /// Put the disk's text in place of ours, keeping the cursor, the view and
    /// the undo history.
    fn take(
        &mut self,
        theirs: String,
        format: Format,
        stamp: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Content::Text(text) = &mut self.content else {
            return;
        };
        text.format = format;
        text.stamp = stamp;
        let editor = text.editor.clone();
        editor.update(cx, |state, cx| crate::apply::replace_text(state, &theirs, window, cx));
        text.saved = editor.read(cx).text().clone();
        self.dirty = false;
    }

    /// "Use the file on disk" on a conflict.
    pub fn take_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Problem::Conflict { .. }) = self.problem else {
            return;
        };
        let Some(Problem::Conflict {
            theirs,
            format,
            stamp,
        }) = self.problem.take()
        else {
            return;
        };
        self.take(theirs, format, stamp, window, cx);
        cx.emit(DocumentEvent::Status);
        cx.notify();
    }

    /// "Keep my changes": the next save writes over the file.
    pub fn keep_mine(&mut self, cx: &mut Context<Self>) {
        let Content::Text(text) = &mut self.content else {
            return;
        };
        match &self.problem {
            Some(Problem::Conflict { theirs, stamp, .. }) => {
                text.stamp = stamp.clone();
                // What is on disk now is theirs: dirty is measured against it.
                text.saved = Rope::from(theirs.as_str());
            }
            // No stamp: the next save writes whatever is there now.
            Some(Problem::Unreadable(_)) => text.stamp.clear(),
            _ => return,
        }
        self.problem = None;
        self.mark(cx);
        cx.notify();
    }

    /// Write the file. The task gives `true` when what was on screen is now on
    /// disk. A failure keeps every character and says why.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let Content::Text(text) = &self.content else {
            return Task::ready(false);
        };
        // These two wait for an answer to the question above the text.
        let waiting = matches!(
            self.problem,
            Some(Problem::Conflict { .. } | Problem::Unreadable(_))
        );
        if self.saving || text.readonly || waiting {
            return Task::ready(false);
        }
        if !self.dirty {
            return Task::ready(true);
        }
        let rope = text.editor.read(cx).text().clone();
        let format = text.format;
        let expect = match self.problem {
            // Only where there is still nothing.
            Some(Problem::Deleted) => Some(disk::ABSENT.to_string()),
            _ => Some(text.stamp.clone()).filter(|stamp| !stamp.is_empty()),
        };
        let host = self.host.clone();
        let path = self.path.to_string();
        self.saving = true;
        cx.notify();
        let written = {
            let rope = rope.clone();
            cx.background_spawn(async move {
                let bytes = format::encode(&rope.to_string(), format).map_err(WriteError::Failed)?;
                files::write(&host, &path, &bytes, expect.as_deref()).await
            })
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = written.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                let saved = match result {
                    Ok(stamp) => {
                        this.problem = None;
                        if let Content::Text(text) = &mut this.content {
                            text.stamp = stamp;
                            text.saved = rope;
                        }
                        // Typed while it was being written: still unsaved.
                        this.changed(cx);
                        this.git_read(cx);
                        !this.dirty
                    }
                    Err(WriteError::Changed) => {
                        // Reading now finds the other version and asks.
                        this.look(true, window, cx);
                        false
                    }
                    Err(WriteError::Failed(error)) => {
                        this.problem = Some(Problem::SaveFailed(error.clone()));
                        false
                    }
                };
                cx.emit(DocumentEvent::Status);
                cx.notify();
                saved
            })
            .unwrap_or(false)
        })
    }
}

enum Loaded {
    Text {
        text: String,
        format: Format,
        readonly: bool,
        stamp: String,
        indent: Indent,
    },
    Picture {
        image: Arc<Image>,
        size: Option<(u32, u32)>,
        bytes: u64,
    },
    Binary(u64),
    TooLarge(u64),
    Missing,
}

/// Everything slow about opening a file, for a background thread.
async fn load(host: &Arc<dyn Host>, path: &str) -> Result<Loaded, String> {
    Ok(match files::read(host, path).await? {
        Read::Missing => Loaded::Missing,
        Read::TooLarge(bytes) => Loaded::TooLarge(bytes),
        Read::File {
            bytes,
            readonly,
            stamp,
        } => {
            let length = bytes.len() as u64;
            if let Some(kind) = paths::picture(path) {
                let size = image::ImageReader::new(std::io::Cursor::new(&bytes))
                    .with_guessed_format()
                    .ok()
                    .and_then(|reader| reader.into_dimensions().ok());
                Loaded::Picture {
                    image: Arc::new(Image::from_bytes(kind, bytes)),
                    size,
                    bytes: length,
                }
            } else if let Some(decoded) = format::decode(&bytes) {
                Loaded::Text {
                    indent: format::detect_indent(&decoded.text),
                    text: decoded.text,
                    format: decoded.format,
                    readonly,
                    stamp,
                }
            } else {
                Loaded::Binary(length)
            }
        }
    })
}

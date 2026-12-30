mod add;
mod controls;
mod grid;
mod input;
pub mod screen;
mod sessions;
pub mod transport;

use std::sync::Arc;
// A continuous producer must yield to a waiting input or paint pass.
pub use add::AddText;
use gpui_kit::*;
use parking_lot::FairMutex as Mutex;
use screen::{Cell, Screen};
use transport::{Profile, Pty};

/// One running terminal tab, for offering it elsewhere (the message box's `@`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenShell {
    /// The engine's session number as text; what `@terminal:<id>` carries.
    pub id: String,
    pub title: String,
    pub shell: String,
    /// Where it was started, when that is known.
    pub folder: Option<String>,
}

#[derive(Clone)]
struct Spec {
    profile: String,
    title: String,
    cwd: Option<String>,
    agent: bool,
}

enum Request {
    Write(String),
    Resize(Cell),
}
struct Stream {
    grid: Arc<Mutex<Screen>>,
    input: async_channel::Sender<Request>,
    _tasks: Vec<Task<()>>,
}
struct Shell {
    key: usize,
    spec: Spec,
    id: Option<u32>,
    stream: Option<Stream>,
    /// Unsigned as the engine sends it: Windows ends a stopped program with
    /// codes such as 3221225786, which do not fit a signed number.
    exit: Option<u32>,
    /// What was started, named when it exits before printing anything.
    exe: String,
    error: Option<String>,
    printed: bool,
    checking: bool,
    before_open: String,
}
impl Shell {
    fn send(&mut self, request: Request) {
        if self.exit.is_some() {
            return;
        }
        if let Some(s) = &self.stream {
            if let Err(e) = s.input.try_send(request) {
                self.error = Some(format!("Could not send terminal input: {e}"));
            }
        } else if let Request::Write(text) = request {
            if self.before_open.len().saturating_add(text.len()) <= 64 * 1024 {
                self.before_open.push_str(&text);
            } else {
                self.error = Some(
                    "The shell is still starting. Wait for the prompt before pasting more text."
                        .into(),
                );
            }
        }
    }
}

pub struct Terminal {
    pty: Pty,
    shells: Vec<Shell>,
    active: usize,
    next: usize,
    profiles: Vec<Profile>,
    profile_error: Option<String>,
    loading: bool,
    cwd: Option<String>,
    focus: FocusHandle,
    subscriptions: Vec<Task<()>>,
    bounds: Bounds<Pixels>,
    cell: Size<Pixels>,
    dims: Cell,
    drag: Option<Cell>,
    zoom: i16,
    strip: ScrollHandle,
    visible: bool,
    /// Where "Add to message" goes; none offers nothing.
    add: Option<std::rc::Rc<AddText>>,
    chat_side: bool,
}
impl Terminal {
    pub fn new(
        host: Arc<dyn aurora_host::Host>,
        cwd: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::empty(host, cwd, cx);
        this.resume(cx);
        this
    }
    pub(crate) fn empty(
        host: Arc<dyn aurora_host::Host>,
        cwd: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            pty: Pty(host),
            shells: vec![],
            active: 0,
            next: 0,
            profiles: vec![],
            profile_error: None,
            loading: false,
            cwd,
            focus: cx.focus_handle(),
            subscriptions: vec![],
            bounds: Bounds::default(),
            cell: Size::default(),
            dims: (24, 80),
            drag: None,
            zoom: 0,
            strip: ScrollHandle::new(),
            visible: false,
            add: None,
            chat_side: false,
        }
    }
    pub(crate) fn start_at(
        &mut self,
        cwd: String,
        title: &str,
        command: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.add(
            Spec {
                profile: "pwsh".into(),
                title: title.into(),
                cwd: Some(cwd),
                agent: false,
            },
            None,
            cx,
        );
        if let Some(cmd) = command {
            self.shells[self.active].send(Request::Write(format!("{cmd}\r")));
        }
    }
    fn current(&self) -> Option<&Shell> {
        self.shells.get(self.active)
    }
    fn current_mut(&mut self) -> Option<&mut Shell> {
        self.shells.get_mut(self.active)
    }
    fn find(&mut self, key: usize) -> Option<&mut Shell> {
        self.shells.iter_mut().find(|s| s.key == key)
    }
    fn grid(&self) -> Option<Arc<Mutex<Screen>>> {
        Some(self.current()?.stream.as_ref()?.grid.clone())
    }
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }
    pub fn count(&self) -> usize {
        self.shells.len()
    }
    /// What the footer says once the shown shell has ended.
    pub fn exit_note(&self) -> Option<String> {
        let s = self.current()?;
        let code = s.exit?;
        Some(if !s.printed && code != 0 {
            format!("{} exited immediately (code {code}). {}\nThe shell could not start. Check Settings → Tools → Shells.",s.spec.title,s.exe)
        } else {
            format!("[process exited: {code}]")
        })
    }
    /// Why the shown shell is not working, when it is not.
    pub fn error(&self) -> Option<&str> {
        self.current()?.error.as_deref()
    }
    pub fn select_shell(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.activate(idx, cx);
    }
    pub(crate) fn has_live(&self) -> bool {
        self.shells.iter().any(|s| s.exit.is_none())
    }
    pub(crate) fn live_ids(&self) -> Vec<u32> {
        self.shells
            .iter()
            .filter(|s| s.exit.is_none())
            .filter_map(|s| s.id)
            .collect()
    }
    /// The running shells, in tab order.
    pub fn open_shells(&self) -> Vec<OpenShell> {
        self.shells
            .iter()
            .filter(|s| s.exit.is_none())
            .filter_map(|s| {
                Some(OpenShell {
                    id: s.id?.to_string(),
                    title: s.spec.title.clone(),
                    shell: s.spec.profile.clone(),
                    folder: s.spec.cwd.clone().or_else(|| self.cwd.clone()),
                })
            })
            .collect()
    }
    /// The last `lines` lines that shell has printed, wrapped rows joined.
    pub fn last_lines(&self, id: &str, lines: usize) -> Option<String> {
        let shell = self
            .shells
            .iter()
            .find(|s| s.id.is_some_and(|n| n.to_string() == id))?;
        Some(shell.stream.as_ref()?.grid.lock().last_lines(lines))
    }
    pub fn dimensions(&self) -> Cell {
        self.dims
    }
    /// Text size, in steps from the theme's code size. The dock saves it.
    pub(crate) fn zoom(&self) -> i16 {
        self.zoom
    }
    pub(crate) fn set_zoom(&mut self, zoom: i16) {
        self.zoom = zoom;
    }
    pub fn active_id(&self) -> Option<u32> {
        self.current()?.id
    }
    pub fn with_screen<T>(&self, f: impl FnOnce(&Screen) -> T) -> Option<T> {
        let grid = self.grid()?;
        let s = grid.lock();
        Some(f(&s))
    }
}

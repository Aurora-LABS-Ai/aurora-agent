//! The terminal app's state and what each key, click and paste does to it.
//!
//! Two rules hold everywhere (card 01 of
//! `Documents/aurora-terminal-interactive-designs.html`):
//!
//! - **Whoever is on top owns the input.** An open window (a list, a reader)
//!   takes every key and every click; nothing reaches the screen behind it.
//!   With no window, the command list takes the keys that move and run it,
//!   and the message box takes the rest.
//! - **Everything that does something is a [`Target`].** The pointer lights
//!   it, ↑ ↓ walk the same ones, and a click or Enter runs it through
//!   [`App::click`]. Options are commands typed with `/`.

use std::time::{Duration, Instant};

use super::chat::ChatLayout;
use super::checklist::Checklist;
use super::commands::{self, Command};
use super::composer::Composer;
use super::data::{self, HomeData, Mode, ModelLine};
use super::engine::{Link, Starting};
use super::home::{Extras, Layout};
#[cfg(test)]
use super::models::ModelChoice;
use super::models::ModelMenu;
use super::picker::{Picker, PickerLayout};
use super::reader::{Reader, ReaderLayout};
use super::selection::Selection;
use super::switches::Switches;
use super::target::Target;
use super::theme::Themes;
use super::transcript::{Turn, TurnState};

mod background;
mod input;
mod sending;
#[cfg(test)]
mod tests;
mod windows;

/// The start screen until the first message, then the chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Chat,
}

/// How long a line in the footer stays before what was there comes back.
const NOTICE_FOR: Duration = Duration::from_secs(6);
/// Ctrl+C while Aurora works asks once; a second press this soon quits.
const QUIT_WITHIN: Duration = Duration::from_secs(4);
/// Typed keys arriving this many at once are a paste, not typing: nobody
/// presses three keys inside one frame.
const PASTE_KEYS: usize = 3;
/// After a paste, an Enter this soon is still the paste's own line break (a
/// long paste arrives in pieces, and a piece can be the break alone).
const PASTE_TAIL: Duration = Duration::from_millis(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Composer,
    Starters,
}

/// What is open over the screen. It owns the keyboard and the mouse.
pub enum Window {
    /// The one list every choice opens in.
    List(Picker),
    /// Something long to read: a whole step (`step` names it while it may
    /// still be growing), or the help page.
    Reader { reader: Reader, step: Option<(usize, usize)> },
}

/// Where the open window was drawn this frame.
pub enum WindowLayout {
    List(PickerLayout),
    Reader(ReaderLayout),
}

/// The screen's placed parts this frame, for the keys and the mouse.
pub enum Placed<'a> {
    Home(&'a Layout, &'a Extras),
    Chat(&'a ChatLayout),
}

pub struct App {
    pub themes: Themes,
    pub switches: Switches,
    pub data: HomeData,
    pub mode: Mode,
    pub composer: Composer,
    /// The lit starter row, from the mouse or the keyboard.
    pub highlight: Option<usize>,
    pub focus: Focus,
    pub should_quit: bool,
    /// A message the user sent, for [`App::deliver`] to hand to the engine:
    /// the box as it was when Enter was pressed, words and pictures. The box
    /// itself is empty from that moment, so what is typed next is the next
    /// message and can neither change this one nor be wiped with it.
    pub outbox: Option<Composer>,
    /// Text being selected by a drag, or selected and already copied.
    pub selection: Option<Selection>,
    pub screen: Screen,
    pub turns: Vec<Turn>,
    /// Lines the reader scrolled up from the newest; 0 follows the turn.
    pub scroll: usize,
    /// What is open over the screen, when anything is.
    pub window: Option<Window>,
    /// The agent's checklist for this chat, in the corner.
    pub checklist: Checklist,
    /// The lit target, from the mouse or from ↑ ↓: one highlight for both.
    hover: Option<Target>,
    /// The lit row of the command list.
    command_sel: usize,
    /// Esc put the command list away; typing brings it back.
    command_hidden: bool,
    /// How many lines the chat had last frame, to hold a scrolled-up reader
    /// in place while more arrive.
    last_total: usize,
    /// The row the reader just opened or closed, until the next frame has
    /// kept it on screen.
    toggled: Option<Target>,
    /// Columns the message box wraps at, from the frame on screen.
    text_cols: usize,
    /// This chat, from its first message or from the chat list.
    thread_id: Option<String>,
    /// Its name: the saved one, or made from its first message.
    title: Option<String>,
    /// The model the next message runs on, as the box shows it.
    model: Result<ModelLine, String>,
    /// A model picked here (`/model`), sent with the next message so the
    /// chat moves to it. `None`: the chat's own model, or Settings' for a
    /// new one.
    picked_model: Option<String>,
    /// The model list, read when its window opens.
    menu: ModelMenu,
    /// Words handed to the running turn that it has not read yet.
    waiting: Option<String>,
    /// When quitting was asked for with a turn running: the next ask quits.
    quit_asked: Option<Instant>,
    /// How many lines the reader scrolled up inside the running card's own
    /// area; 0 follows its newest step.
    card_scroll: usize,
    /// The turn Stop was asked for, until it has ended.
    stopping: Option<String>,
    /// Background commands that ended, waiting to be told to their chat
    /// ([`background`]), by chat.
    reports: std::collections::HashMap<String, Vec<background::Report>>,
    /// Endings handed to a running turn, by the text the model would read,
    /// with the agent's `shell_notify` choice: for the ones a turn ends
    /// without reading.
    handed: std::collections::HashMap<String, Option<bool>>,
    /// When the last turn of the chat on screen ended, as this screen saw it.
    turn_ended: Option<Instant>,
    /// When keys last arrived as a paste.
    pasted_at: Option<Instant>,
    /// This app's own engine, once it is up.
    link: Option<Link>,
    /// The engine coming up (at launch, or again for a message after a start
    /// that failed).
    starting: Option<Starting>,
    notice: Option<(String, Instant)>,
    started: Instant,
    /// Read a model's line, and the model list, from Aurora's database
    /// ([`data::model_line`], [`ModelMenu::load`]). Fields so the tests
    /// never open the real one.
    model_lookup: fn(Option<&str>) -> Result<ModelLine, String>,
    menu_loader: fn() -> Result<ModelMenu, String>,
    /// Put text on the clipboard ([`super::clipboard::write_text`]). A field
    /// so the tests never touch the real one.
    copy: fn(&str) -> Result<(), String>,
}

impl App {
    pub fn new(data: HomeData, themes: Themes, switches: Switches) -> Self {
        let mut app = Self {
            mode: data.mode,
            model: data.model.clone(),
            themes,
            switches,
            data,
            composer: Composer::default(),
            highlight: None,
            focus: Focus::Composer,
            should_quit: false,
            outbox: None,
            selection: None,
            screen: Screen::Home,
            turns: Vec::new(),
            scroll: 0,
            window: None,
            checklist: Checklist::default(),
            hover: None,
            command_sel: 0,
            command_hidden: false,
            last_total: 0,
            toggled: None,
            text_cols: 70,
            thread_id: None,
            title: None,
            picked_model: None,
            menu: ModelMenu::default(),
            waiting: None,
            quit_asked: None,
            card_scroll: 0,
            stopping: None,
            reports: std::collections::HashMap::new(),
            handed: std::collections::HashMap::new(),
            turn_ended: None,
            pasted_at: None,
            link: None,
            starting: None,
            notice: None,
            started: Instant::now(),
            model_lookup: data::model_line,
            menu_loader: ModelMenu::load,
            copy: super::clipboard::write_text,
        };
        if let Some(problem) = app.themes.problem.clone() {
            app.say(problem);
        }
        app
    }

    /// Show `text` in the footer for a few seconds.
    pub fn say(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now()));
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice
            .as_ref()
            .filter(|(_, at)| at.elapsed() < NOTICE_FOR)
            .map(|(text, _)| text.as_str())
    }

    /// Time into the wordmark light's cycle, or `None` with motion off.
    pub fn light_ms(&self) -> Option<u64> {
        // Start a little before the first pass, so it plays soon after opening.
        self.switches.motion.then(|| self.started.elapsed().as_millis() as u64 + 7_500)
    }

    /// The spinner's clock: `ms` while motion is on, else it stands still.
    pub fn spin_ms(&self, ms: u128) -> Option<u128> {
        self.switches.motion.then_some(ms)
    }

    /// The turn running now, if any.
    pub fn running(&self) -> Option<&Turn> {
        self.turns.last().filter(|t| t.state == TurnState::Running)
    }

    /// Whether the engine is still coming up.
    pub fn engine_starting(&self) -> bool {
        self.starting.is_some()
    }

    /// The model's name and thinking setting for the box, or what to say in
    /// their place when there is no model.
    pub fn model_line(&self) -> Result<(&str, Option<&str>), &str> {
        match &self.model {
            Ok(line) => Ok((line.name.as_str(), line.effort.as_deref())),
            Err(problem) => Err(problem.as_str()),
        }
    }

    /// How many tokens the chat's model reads at once, when Aurora knows.
    pub fn context_window(&self) -> Option<u32> {
        self.model.as_ref().ok().and_then(|line| line.context_window)
    }

    /// How full the chat is: the newest reading any turn has.
    pub fn context_tokens(&self) -> Option<u32> {
        self.turns.iter().rev().find_map(|turn| turn.context_tokens)
    }

    /// Words waiting for the running turn to read.
    pub fn waiting(&self) -> Option<&str> {
        self.waiting.as_deref()
    }

    /// The chat's name for the top line, when it says something the screen
    /// does not already: a new chat is named after its first message, which
    /// stands right under that line, so there the name is left out.
    pub fn title(&self) -> Option<&str> {
        let title = self.title.as_deref()?;
        let first = self.turns.first().map(|turn| turn.user.trim().to_lowercase()).unwrap_or_default();
        let same = !first.is_empty() && first.starts_with(&title.trim_end_matches('…').trim().to_lowercase());
        (!same).then_some(title)
    }

    /// The lit target.
    pub fn hover(&self) -> Option<Target> {
        self.hover
    }

    /// The key that acts on the box, for its bottom corner.
    pub fn send_hint(&self) -> (&'static str, &'static str) {
        if self.running().is_some() {
            ("Esc", "  stop")
        } else {
            ("Enter", "  send")
        }
    }

    /// The commands the box's text is the start of, while their list shows:
    /// `/` and the start of a name, no window open, not put away with Esc.
    pub fn command_list(&self) -> Option<Vec<(Command, &'static str, &'static str)>> {
        if self.command_hidden || self.window.is_some() {
            return None;
        }
        commands::matching(&self.composer.text())
    }

    /// The lit row of the command list.
    pub fn command_lit(&self) -> usize {
        self.command_sel
    }

    /// How far the reader scrolled up inside the running card's area.
    pub fn card_scroll(&self) -> usize {
        self.card_scroll
    }

    /// Called by the chat's layout with how far the running card can be
    /// scrolled this frame: the scroll never passes its first step.
    pub fn settle_card_scroll(&mut self, max: usize) {
        self.card_scroll = self.card_scroll.min(max);
    }

    /// Called by the chat's layout with this frame's line count: keeps a
    /// scrolled-up reader on the same lines while the turn adds more (and
    /// when they open or close a row), and never lets the scroll pass the
    /// top. Returns the row just opened or closed, for the layout to keep in
    /// view.
    pub fn settle_scroll(&mut self, total: usize, max_scroll: usize) -> Option<Target> {
        let toggled = self.toggled.take();
        if self.scroll > 0 && (total > self.last_total || toggled.is_some()) {
            let moved = total as isize - self.last_total as isize;
            self.scroll = self.scroll.saturating_add_signed(moved);
        }
        self.last_total = total;
        self.scroll = self.scroll.min(max_scroll);
        toggled
    }

    /// Start this app's engine, off the screen's thread. Called once at
    /// launch, so it is up (with its MCP servers starting) before the first
    /// message is typed.
    pub fn start_engine(&mut self) {
        if self.link.is_none() && self.starting.is_none() {
            self.starting = Some(Starting::begin());
        }
    }

    /// The box's wrap width this frame, so ↑ ↓ Home End and a click move
    /// through the rows as they are drawn.
    pub fn set_text_cols(&mut self, cols: usize) {
        self.text_cols = cols.max(1);
    }
}

#[cfg(test)]
impl App {
    /// An app for tests: a made-up project, model list and starter rows, and
    /// never Aurora's real database or the user's own `terminal.yaml`.
    pub(super) fn for_tests() -> Self {
        let data = HomeData {
            path: "E:\\VOID-EDITOR\\Aurora-Agent-IDE".into(),
            model: Ok(ModelLine {
                selection: "verda:flash".into(),
                name: "DeepSeek V4.1 Flash".into(),
                effort: Some("High".into()),
                context_window: Some(262_000),
            }),
            mode: Mode::Agent,
            starters: (0..4)
                .map(|i| super::data::Starter { kind: "fix".into(), title: format!("Row {i}"), prompt: format!("Do {i}") })
                .collect(),
        };
        let mut app = App::new(data, Themes::load_for_tests(), Switches::for_tests());
        app.copy = |_| Ok(());
        app.model_lookup = |pin| {
            Ok(ModelLine {
                selection: pin.unwrap_or("settings:model").to_string(),
                name: format!("Model {}", pin.unwrap_or("from Settings")),
                effort: None,
                context_window: Some(100_000),
            })
        };
        app.menu_loader = || {
            let choice = |selection: &str, name: &str, provider: &str| ModelChoice { selection: selection.into(), name: name.into(), provider: provider.into(), context: "262K".into() };
            let (flash, kimi, sol) = (choice("verda:flash", "DeepSeek V4.1 Flash", "Verda"), choice("verda:kimi", "Kimi K3.1 Pro", "Verda"), choice("codex:sol", "GPT-6.1 Sol", "Codex"));
            Ok(ModelMenu {
                providers: vec![
                    super::models::ProviderGroup { id: "codex".into(), name: "Codex".into(), models: vec![sol.clone()] },
                    super::models::ProviderGroup { id: "verda".into(), name: "Verda".into(), models: vec![flash.clone(), kimi] },
                ],
                most_used: vec![flash, sol],
            })
        };
        app
    }

    /// Words shown as waiting for the running turn.
    pub(super) fn set_waiting_for_tests(&mut self, text: &str) {
        self.waiting = Some(text.to_string());
    }

    pub(super) fn set_chat_for_tests(&mut self, thread_id: &str, title: &str) {
        self.thread_id = Some(thread_id.to_string());
        self.title = Some(title.to_string());
    }
}

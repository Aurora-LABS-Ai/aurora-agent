//! The transcript: a virtualised list that stays at the end while a reply is
//! written and stays put once the reader has scrolled, a work card for each
//! turn's work.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use aurora_canvas::InlineDocument;
use aurora_host::Host;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aurora_chat_model::{ToolStatus, ChatEvent, Item, Picture, Transcript};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::menu::ContextMenuExt as _;
use aurora_ui::{jump_to_end, Name};
use gpui_kit::base::text::{MarkdownExtensions, TextView, TextViewState};
use gpui_kit::base::SelectableText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::*;

use crate::chat::{call_id, id_of, Chat};
use crate::copy::copy_button;
use crate::edit::Editing;
use crate::glide::{Clicked, Glide};
use crate::made::Made;
use crate::mentions::{marked_words, Chip};
use crate::headroom::{Headroom, Pin, Place};
use crate::markdown::{extensions, Around};
use crate::motion::{Grow, InRoom, Room as _, Unfold, Whole};
use aurora_ui::reply_style;
use crate::pictures::Pictures;
use crate::pills::{chip_icon, Pills};
use crate::reveal::Reveal;
use crate::selected::{self, Selected};
use crate::work_log::card::{card, gutter, off_spine, on_spine, Card, CardState, Header};
use crate::work_log::entries::{entries, Entry};
use crate::work_log::follow::Scroll;
use crate::work_log::header::worked;
use crate::work_log::mcp::{self, McpServer};
use crate::work_log::header::{argument, is_arriving, now_doing, tally_line, Speed};
use crate::notes;
use crate::work_log::model::{Call, NoteKind, Placement, Row};
use crate::diff::Heights;
use crate::work_log::results::{self, Shown};
use crate::work_log::runs::{self, RunState};
use crate::work_log::split::{is_long_text, is_work, Tally};
use crate::work_log::steps::{
    call_line, step, Line, Mark, Opened, Toggle,
};
use crate::work_log::store::OpenCards;
use crate::work_log::summary::Summary;
use crate::work_log::thought::thought;
use crate::work_log::viewport::{Child, TakeOver};
use crate::work_log::waiting::is_waiting_call;

mod end;
mod footer;
mod keys;
mod options;
mod opening;
mod plain;
mod question;
mod said;
mod short;
mod travel;
mod wheel;
use question::Question;
use travel::Travel;

pub use options::{use_saved_options, Options, TextPace, GLIDE_MS};
pub use said::{Waiting, WaitingAsk};
pub use short::LastReply;
use options::SavedOptions;

/// About the height of a row of a chat, until it has been measured.
const ROW_GUESS: Pixels = px(96.0); // theme-exempt: a guess, replaced by the measure
/// The card shown while a turn has produced nothing yet.
const WAITING: &str = "waiting";

/// The widest a bubble on the right is, of the column.
const BUBBLE_SHARE: f32 = 0.82;
/// The live speed is worked out over this much writing.
const SPEED_WINDOW_MS: i64 = 3000;
/// A command this old can be moved to the background (`ToolCallCard.tsx`).
const OFFER_BACKGROUND_AFTER_MS: i64 = 10_000;
/// How long a refusal is said before the button comes back.
const REFUSAL_SHOWN_MS: i64 = 4_000;
/// A wait this old can be cut short.
const OFFER_STOP_WAITING_AFTER_MS: i64 = 3_000;

/// A running step says for how long, after this.
const COUNTED_AFTER_MS: i64 = 3_000;
/// What a step came to arrives softly for this long after it ended.
const FRESH_MS: i64 = 600;

/// The small button a row carries at its end.
fn row_button(id: SharedString, words: &'static str, busy: bool, cx: &App) -> gpui_kit::component::button::Button {
    let t = theme::get(cx);
    let size = t.control.xs;
    aurora_ui::button(id, words, aurora_ui::ButtonKind::Secondary, cx)
        .h(size.height)
        .px(size.pad)
        .text_role(Role::Label, cx)
        // Pressed, it says at once that it is on it, and takes no second click.
        .loading(busy)
}

fn fold_key(chapter: &str) -> String {
    format!("fold:{chapter}")
}

/// The person's message: a band as wide as the reply it heads, its pictures
/// over the words and its buttons in the corner. The pinned copy is the same
/// band, so nothing changes shape when it is pinned. The buttons show while the
/// pointer is on the band, or always when the person chose that (`shown`); their
/// place is kept either way, so no word moves.
fn message_band(
    pictures: Option<AnyElement>,
    words: Option<Div>,
    actions: AnyElement,
    shown: bool,
    cx: &App,
) -> Div {
    let t = theme::get(cx);
    let (color, space) = (t.color, t.space);
    div()
        .group("message")
        .w_full()
        .flex()
        .flex_col()
        .gap(space.s1h)
        .pl(space.s3)
        .pr(space.s1h)
        .py(space.s1h)
        .rounded(t.radius.bubble)
        .border(theme::stroke::HAIRLINE)
        .border_color(color.outline)
        .bg(color.bubble_user)
        .text_role(Role::Own, cx)
        .children(pictures)
        .children(words.map(|words| {
            // The buttons have a place of their own: no word ends under them.
            div()
                .flex()
                .items_end()
                .gap(space.s2)
                .child(words.flex_1().min_w_0().py(space.half))
                .child(
                    div()
                        .flex_none()
                        .when(!shown, |this| {
                            this.opacity(0.).group_hover("message", |this| this.opacity(1.))
                        })
                        .child(actions),
                )
        }))
}

/// A thought's or a note's words, as they are.
fn thought_text(id: &str, text: &str, cx: &App) -> Shown {
    let t = theme::get(cx);
    let words = SelectableText::new(
        SharedString::from(format!("result-{id}-words")),
        text.to_string(),
    )
    .selection_color(t.color.selection);
    Shown {
        head: None,
        body: div()
            .w_full()
            .text_role(Role::Thought, cx)
            .text_color(t.color.text_muted)
            .child(words)
            .into_any_element(),
    }
}

/// A reply's parsed Markdown, made the first time it is drawn.
struct Markdown {
    state: Entity<TextViewState>,
    extensions: MarkdownExtensions,
    around: Arc<Mutex<Around>>,
    /// The words as last given, when that was, and the same with a link on each
    /// file they name.
    linked: Option<(SharedString, u64, SharedString)>,
}

/// What the reader asks of the window from the transcript.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TranscriptEvent {
    /// "Run in background" on a running command: the call's id is the command's.
    RunInBackground { tool_use_id: String },
    /// "Stop waiting" on a call that only waits: the engine's
    /// `agent_stop_waiting {threadId, callId}`.
    StopWaiting { chat_id: String, tool_use_id: String },
    /// "Open in Canvas" on a made picture.
    ShowArtifact {
        chat_id: String,
        artifact_id: String,
        title: String,
    },
    /// A sent message was changed: cut the chat back to it and send `text`
    /// with the same pictures.
    EditMessage {
        chat_id: String,
        user_item_id: String,
        text: String,
        pictures: Vec<Picture>,
    },
    /// "Retry": rewind the chat to before this message of the person's and
    /// send it again. Map the item id to the saved message; do not count rows.
    Retry {
        chat_id: String,
        user_item_id: String,
        text: String,
        pictures: Vec<Picture>,
    },
    /// What the person did with the message that waits for the model. The
    /// message box keeps it.
    Waiting { chat_id: String, what: WaitingAsk },
}

impl EventEmitter<TranscriptEvent> for TranscriptView {}

pub struct TranscriptView {
    pub(crate) chat: Chat,
    entries: Vec<Entry>,
    list: ListState,
    /// The same list, ending where the chat does.
    place: end::ChatPlace,
    /// The chat's own hold on the keyboard, taken by a click in it.
    focus: FocusHandle,
    /// Where each chat left up from its end was left: the row, and how far in.
    places: HashMap<String, (String, Pixels)>,
    /// The window's scale factor, as last drawn.
    scale: f32,
    /// The list's size, read while it is not being drawn.
    view: Size<Pixels>,
    markdown: HashMap<String, Markdown>,
    /// Opened steps and thoughts, by id.
    pub(crate) open_steps: HashSet<String>,
    /// Where the reader left each opened result.
    results: HashMap<String, Rc<RefCell<Scroll>>>,
    /// How tall the lines of each opened edit are, so only those near the view
    /// are made.
    lines: HashMap<String, Rc<RefCell<Vec<Heights>>>>,
    /// The reader clicked something: the chat stays where it is until they
    /// scroll to the end or ask for it.
    pinned: bool,
    cards: HashMap<String, CardState>,
    remembered: OpenCards,
    pictures: Pictures,
    /// The pinned question: what it decides, what is drawn, and how.
    head: Headroom,
    /// The question at the top edge, as last found, and how far past it is.
    edge: Option<(usize, Place)>,
    /// Where the page stood in the last frame the reader dragged the thumb.
    thumb: Option<f32>,
    /// The last change of the pinned copy: its number, whether it came in, and
    /// whether it was placed without a slide.
    slide: (usize, bool, bool),
    head_height: f32,
    options: Options,
    /// Steps and thoughts the reader opened or closed by hand: a thought they
    /// touched no longer opens or folds by itself.
    chosen: HashSet<String>,
    /// Without work cards: what the reader said of a run of calls (kept until
    /// its turn starts or ends) and of a chapter (until the next chapter).
    run_choice: HashMap<String, (bool, bool)>,
    chapter_choice: HashMap<String, (bool, String)>,
    /// Each finished turn's tally, counted once.
    summaries: HashMap<String, Option<Summary>>,
    /// What `/` put on each of the person's messages, by item id.
    chips: HashMap<String, Vec<Chip>>,
    /// The message that waits for the model, by chat, and how many there were.
    waits: HashMap<String, said::Line>,
    waited: usize,
    /// The step or card just clicked, and whether the rows were laid out with
    /// it once; then the page's own move after it (`glide.rs`).
    clicked: Option<(Clicked, bool)>,
    glide: Option<Glide>,
    /// Where the last frame stood: what is on screen until the next one.
    drawn: Option<ListOffset>,
    /// Pictures and background outcomes read for `generate_image` steps.
    pub(crate) made: Made,
    pub(crate) canvas_offer: bool,
    /// Offer to change a sent message.
    edit: bool,
    editing: Option<Editing>,
    /// The dropped connection being got back, if any.
    retrying: Option<SharedString>,
    /// The reader's hand moved the page since the last frame.
    moved_by_hand: bool,
    /// Where inline canvases read their documents; without it they stay steps.
    canvas_host: Option<Arc<dyn Host>>,
    canvases: HashMap<String, Entity<InlineDocument>>,
    /// Long messages: which overflow their six lines, and which are opened.
    long: HashSet<String>,
    unfolded: HashSet<String>,
    /// Off until the window says it does them.
    retry: bool,
    /// Takes selected words into the message box; none offers only Copy.
    take_selected: Option<Rc<selected::Take>>,
    stop_waiting: bool,
    mcp: Rc<[McpServer]>,
    /// Off until the window says it can move a command to the background.
    background: bool,
    /// Commands being moved, and the ones that refused with when to stop saying so.
    handing: HashSet<String>,
    refused: HashMap<String, i64>,
    /// What was in the chat when it was opened: it is there, it does not fade in.
    here: HashSet<String>,
    /// Who the messages on the right are from, where it is not the reader.
    user_label: Option<SharedString>,
    /// When text arrived and how much, for the running card's speed.
    written: Vec<(i64, usize)>,
    /// The reply being written out a little behind its arrival.
    reveal: Option<Reveal>,
    born: Instant,
    /// The question the page is held at, and the room under the chat for it
    /// (`view/question.rs`).
    question: Option<Question>,
    room: Pixels,
    /// Which question each chat was left at.
    asked: HashMap<String, Question>,
    /// The height of each reply written in this turn, as it follows its lines.
    grows: HashMap<String, Rc<RefCell<Grow>>>,
    /// Results opening or folding now (`view/opening.rs`).
    unfolds: HashMap<String, Rc<RefCell<Unfold>>>,
    /// The page on its way to the end of the chat.
    travel: Option<Travel>,
    /// A turn of the mouse wheel the page is still taking up (`view/wheel.rs`),
    /// and which of a frame's rows listens for it.
    wheel: Option<wheel::Wheel>,
    ear: Rc<wheel::Ear>,
    /// Background runs, by the call that started each.
    runs: HashMap<String, RunState>,
    /// Runs of calls that are being worked on, or were a moment ago: until
    /// when a finished one stays open.
    lingering: HashMap<String, Option<Instant>>,
    /// The clock and speed, changed together once a second.
    now_ms: i64,
    speed: Option<Speed>,
    clock: Option<Task<()>>,
}

/// What the window's list says about each background run, for every chat view
/// there is: the chat, one beside it, a sub-agent's.
struct ListedRuns(HashMap<String, RunState>);

impl Global for ListedRuns {}

/// Tell every chat view what became of the background runs.
pub fn tell_runs(runs: HashMap<String, RunState>, cx: &mut App) {
    if cx.try_global::<ListedRuns>().is_none_or(|listed| listed.0 != runs) {
        cx.set_global(ListedRuns(runs));
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

impl TranscriptView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, theme::LIST_OVERDRAW);
        list.set_follow_mode(FollowMode::Tail);
        // The "latest" button depends on where the reader is.
        let view = cx.entity().downgrade();
        list.set_scroll_handler(move |_, _, cx| {
            let view = view.clone();
            // After the scroll is applied, not while the list is being painted.
            cx.defer(move |cx| {
                view.update(cx, |view, cx| {
                    // The reader's hand goes before the page's own.
                    (view.glide, view.clicked, view.travel) = (None, None, None);
                    view.wheel = None;
                    view.release();
                    cx.notify();
                })
                .ok();
            });
        });
        // A changed setting changes every row's height.
        cx.observe_global::<theme::Theme>(|this, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        cx.observe_global::<SavedOptions>(|this, cx| {
            if let Some(&SavedOptions(options)) = cx.try_global::<SavedOptions>() {
                this.set_options(options, cx);
            }
        })
        .detach();
        cx.observe_global::<ListedRuns>(|this, cx| {
            let runs = cx.global::<ListedRuns>().0.clone();
            this.set_runs(runs, cx);
        })
        .detach();
        let runs = cx.try_global::<ListedRuns>().map(|listed| listed.0.clone());
        let options = cx.try_global::<SavedOptions>().map(|saved| saved.0);
        Self {
            chat: Chat::default(),
            mcp: Rc::default(),
            entries: Vec::new(),
            view: Size::default(),
            scale: 1.0,
            place: end::ChatPlace::new(&list),
            list,
            focus: cx.focus_handle(),
            places: HashMap::new(),
            markdown: HashMap::new(),
            open_steps: HashSet::new(),
            results: HashMap::new(),
            lines: HashMap::new(),
            pinned: false,
            cards: HashMap::new(),
            remembered: OpenCards::default(),
            pictures: Pictures::default(),
            head: Headroom::default(),
            edge: None,
            thumb: None,
            slide: (0, false, true),
            head_height: 0.0,
            options: options.unwrap_or_default(),
            chosen: HashSet::new(),
            run_choice: HashMap::new(),
            chapter_choice: HashMap::new(),
            summaries: HashMap::new(),
            chips: HashMap::new(),
            waits: HashMap::new(),
            waited: 0,
            clicked: None,
            glide: None,
            drawn: None,
            made: Made::default(),
            canvas_offer: false,
            edit: false,
            editing: None,
            retrying: None,
            moved_by_hand: false,
            canvas_host: None,
            canvases: HashMap::new(),
            long: HashSet::new(),
            unfolded: HashSet::new(),
            retry: false,
            take_selected: None,
            stop_waiting: false,
            background: false,
            handing: HashSet::new(),
            refused: HashMap::new(),
            here: HashSet::new(),
            user_label: None,
            written: Vec::new(),
            reveal: None,
            born: Instant::now(),
            question: None,
            room: px(0.0),
            asked: HashMap::new(),
            grows: HashMap::new(),
            unfolds: HashMap::new(),
            travel: None,
            wheel: None,
            ear: Rc::default(),
            runs: runs.unwrap_or_default(),
            lingering: HashMap::new(),
            now_ms: now_ms(),
            speed: None,
            clock: None,
        }
    }

    /// Show "Run in background" on long commands. Only for a window that does
    /// it: it subscribes to [`TranscriptEvent`].
    pub fn offer_background(&mut self, offer: bool, cx: &mut Context<Self>) {
        self.background = offer;
        cx.notify();
    }

    /// The command was not moved (usually it had just finished). Says so for a
    /// few seconds, then offers the button again.
    pub fn background_failed(&mut self, tool_use_id: &str, cx: &mut Context<Self>) {
        self.handing.remove(tool_use_id);
        self.refused
            .insert(tool_use_id.to_string(), now_ms() + REFUSAL_SHOWN_MS);
        cx.notify();
    }

    /// "Stop waiting" at the end of a row that only waits.
    fn stop_waiting_control(&mut self, call: &Call, cx: &mut Context<Self>) -> Option<AnyElement> {
        let offered = self.stop_waiting
            && call.running
            && call
                .started_ms
                .is_some_and(|at| self.now_ms - at >= OFFER_STOP_WAITING_AFTER_MS)
            && is_waiting_call(&call.tool, &call.args);
        if !offered {
            return None;
        }
        let id = call.id.clone();
        let chat = self.chat.id.clone();
        let button = row_button(
            SharedString::from(format!("stop-waiting:{id}")),
            "Stop waiting",
            self.handing.contains(call_id(&id)),
            cx,
        )
        .on_click(cx.listener({
            let id = id.clone();
            move |view, _, _, cx| {
                cx.stop_propagation();
                view.handing.insert(call_id(&id).to_string());
                cx.emit(TranscriptEvent::StopWaiting {
                    chat_id: chat.clone(),
                    tool_use_id: call_id(&id).to_string(),
                });
                cx.notify();
            }
        }));
        Some(
            div()
                .flex_none()
                .debug_selector(move || format!("stop-waiting-{id}"))
                .child(button)
                .into_any_element(),
        )
    }

    /// The button at the end of a command's row once it has run for a while.
    fn background_control(&mut self, call: &Call, cx: &mut Context<Self>) -> Option<AnyElement> {
        let long = self.background
            && call.running
            && call.tool == "shell_execute"
            && call
                .started_ms
                .is_some_and(|at| self.now_ms - at >= OFFER_BACKGROUND_AFTER_MS);
        if !long {
            return None;
        }
        let t = theme::get(cx);
        if self.refused.get(call_id(&call.id)).is_some_and(|&until| self.now_ms < until) {
            let words = div()
                .flex_none()
                .text_role(Role::Label, cx)
                .text_color(t.color.text_subtle)
                .child("still in the foreground");
            return Some(words.into_any_element());
        }
        let id = call.id.clone();
        let button = row_button(
            SharedString::from(format!("background:{id}")),
            "Run in background",
            self.handing.contains(call_id(&id)),
            cx,
        )
        .on_click(cx.listener({
            let id = id.clone();
            move |view, _, _, cx| {
                // The row under the button opens the step; this click is only ours.
                cx.stop_propagation();
                view.handing.insert(call_id(&id).to_string());
                cx.emit(TranscriptEvent::RunInBackground {
                    tool_use_id: call_id(&id).to_string(),
                });
                cx.notify();
            }
        }));
        Some(
            div()
                .flex_none()
                .debug_selector(move || format!("background-{id}"))
                .child(button)
                .into_any_element(),
        )
    }

    /// The background runs as the window lists them, by their ids: a command's row
    /// says what became of it.
    pub fn set_runs(&mut self, runs: HashMap<String, RunState>, cx: &mut Context<Self>) {
        if self.runs != runs {
            self.runs = runs;
            self.remeasure();
            cx.notify();
        }
    }

    /// Name the sender over each message ("Parent agent" in a sub-agent's tab).
    pub fn label_user(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.user_label = Some(label.into());
        self.list.remeasure();
        cx.notify();
    }

    /// Keep which cards are open in this folder, the native window's own.
    pub fn remember_in(&mut self, folder: &Path) {
        self.remembered = OpenCards::load(folder);
    }

    /// Replace what is shown with a saved chat, scrolled to its end.
    pub fn show(&mut self, transcript: Transcript, cx: &mut Context<Self>) {
        // Coming from another chat, or from the empty view the window shows
        // while this one is read: not the same chat read again.
        let arriving = self.entries.is_empty() || self.chat.id != transcript.chat_id;
        if arriving {
            self.keep_place();
            self.note_question();
            self.drop_question();
        }
        self.chat.show(transcript);
        self.here = self.chat.items.iter().map(|item| id_of(item).to_string()).collect();
        // A call still running says the turn is, whoever opened the chat.
        let running = self.chat.items.iter().any(|item| {
            matches!(item, Item::Tool { status: ToolStatus::Running, .. })
        });
        if running {
            self.chat.joined(true);
        }
        // Opened steps and their scroll places are kept: ids are unique, and a
        // chat reopened shows what the reader had open.
        self.markdown.clear();
        self.pictures.clear();
        self.canvases.clear();
        // A chat just opened is not the reader scrolling up.
        self.head.reset();
        (self.edge, self.thumb, self.drawn) = (None, None, None);
        self.slide = (self.slide.0, false, true);
        self.retrying = None;
        self.editing = None;
        self.cards.clear();
        self.summaries.clear();
        self.written.clear();
        self.reveal = None;
        self.grows.clear();
        self.unfolds.clear();
        (self.glide, self.clicked, self.travel) = (None, None, None);
        self.wheel = None;
        self.lingering.clear();
        self.clock = None;
        self.entries = self.build();
        // One more row than there are entries: the room kept while pinned.
        self.list.reset(self.entries.len() + 1);
        self.guess_heights();
        self.follow_end();
        // Back where the reader had scrolled to, if they left it up there.
        if let Some((key, offset)) = self.places.get(&self.chat.id).filter(|_| arriving) {
            if let Some(item_ix) = self.entries.iter().position(|entry| entry.key() == *key) {
                self.list.scroll_to(ListOffset {
                    item_ix,
                    offset_in_item: *offset,
                });
            }
        } else if arriving {
            self.find_question();
        }
        cx.notify();
    }

    /// Note where the chat on screen is left. One left at its end is opened at
    /// its end again, whatever has been added since.
    fn keep_place(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        let at = self.list.logical_scroll_top();
        // At the end means its last line is in view; a view only held still,
        // by a card opened at the end, has not been scrolled away.
        let view = self.list.viewport_bounds();
        let at_end = self.is_at_end()
            || self
                .list
                .bounds_for_item(self.entries.len() - 1)
                .is_some_and(|last| last.bottom() <= view.bottom() + theme::stroke::HAIRLINE);
        match self.entries.get(at.item_ix) {
            Some(entry) if !at_end => {
                self.places
                    .insert(self.chat.id.clone(), (entry.key(), at.offset_in_item));
            }
            _ => {
                self.places.remove(&self.chat.id);
            }
        }
    }

    fn build(&self) -> Vec<Entry> {
        let cards = self.options.work_cards;
        let mut built = entries(&self.chat.items, self.chat.running, cards);
        // While nothing has arrived, the running card (or two bars) says
        // Aurora is working.
        let at_work = self.chat.running || self.chat.is_asking();
        if at_work && matches!(built.last(), None | Some(Entry::User { .. })) {
            built.push(if cards {
                Entry::Card {
                    key: WAITING.to_string(),
                    work: Vec::new(),
                    tally: Tally::default(),
                    running: true,
                    speed: None,
                }
            } else {
                Entry::Waiting
            });
        }
        if let Some(text) = &self.chat.failure {
            built.push(Entry::Error { text: text.clone() });
        }
        // Last, whatever still comes: the model reads it after that.
        built.extend(self.waiting_row());
        built
    }

    /// Take one engine event. Events about another chat are ignored.
    pub fn apply(&mut self, event: &ChatEvent, cx: &mut Context<Self>) {
        if self.retrying.is_some() && brings_the_reply(event) {
            self.retrying = None;
            self.remeasure_room();
        }
        self.waiting_was_read(event, cx);
        if !self.chat.apply(event) {
            return;
        }
        match event {
            ChatEvent::TextDelta { text, .. } | ChatEvent::ArgsDelta { text, .. } => {
                self.written.push((now_ms(), text.len()));
            }
            // The page stays where it is: only a message moves it (`opened_by`).
            ChatEvent::TurnStarted { .. } => {
                self.editing = None;
                self.grows.clear();
                self.start_clock(cx);
            }
            ChatEvent::TurnFinished { .. } | ChatEvent::TurnFailed { .. } => {
                self.summaries.clear();
                self.clock = None;
                self.written.clear();
                self.speed = None;
            }
            _ => {}
        }
        if let Some(opener) = self.chat.take_opener() {
            self.opened_by(&opener);
        }
        self.follow_reveal(cx);
        self.rebuild(cx);
        cx.notify();
    }

    /// The rows as the chat is now. Only what changed is laid out again.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let was = self.running_card();
        let next = self.build();
        let same = self
            .entries
            .iter()
            .zip(&next)
            .take_while(|(old, new)| old.key() == new.key())
            .count();
        if same < self.entries.len() || same < next.len() {
            self.list.splice(same..self.entries.len(), next.len() - same);
        }
        for at in 0..same {
            if self.entries[at] != next[at] {
                self.list.remeasure_items(at..at + 1);
            }
        }
        self.entries = next;
        // A card that has ended is told before anything is drawn: the rows under
        // it are laid out first, and would be spaced for a card still running.
        let reduce = theme::get(cx).reduce_motion;
        for entry in &self.entries {
            if let Entry::Card { key, running: false, .. } = entry {
                if let Some(state) = self.cards.get_mut(key) {
                    state.settle(false, self.scale, reduce);
                }
            }
        }
        // Rows the card was drawing get their own room back, and the other way.
        let is = self.running_card();
        if was != is {
            let from = was.into_iter().chain(is).min().unwrap_or(0);
            let count = self.list.item_count();
            self.list.remeasure_items(from.min(count)..count);
        }
    }

    /// Only the last words of a turn being written come on screen gradually, a
    /// thought's as a reply's; anything else is drawn whole the moment there is
    /// something after it.
    fn follow_reveal(&mut self, cx: &App) {
        let pace = self.options.text_pace;
        let still = pace == TextPace::Instant || theme::get(cx).reduce_motion;
        let writing = match self.chat.items.last() {
            Some(Item::Assistant { id, markdown }) if self.chat.running && !still => {
                Some((id.clone(), markdown.len()))
            }
            Some(Item::Thinking { id, text, .. }) if self.chat.running && !still => {
                Some((id.clone(), text.len()))
            }
            _ => None,
        };
        let Some((id, len)) = writing else {
            self.reveal = None;
            return;
        };
        let now = self.born.elapsed();
        match &mut self.reveal {
            Some(reveal) if reveal.id == id => reveal.arrived(len, now),
            // Its first words are shown as they are.
            _ => self.reveal = Some(Reveal::new(id, pace, len, now)),
        }
    }

    /// One frame of the reply being written out.
    fn write_out(&mut self, window: &mut Window) {
        let now = self.born.elapsed();
        let Some(reveal) = &mut self.reveal else {
            return;
        };
        if reveal.done() {
            return;
        }
        let more = reveal.frame(now);
        window.request_animation_frame();
        if more {
            // The words are in the last rows, or in the running card above them.
            let count = self.list.item_count();
            let from = self
                .running_card()
                .unwrap_or_else(|| count.saturating_sub(2));
            self.list.remeasure_items(from.min(count)..count);
        }
    }

    /// How much of a reply is on screen, for a test or a replay.
    pub fn shown_text(&self, id: &str) -> Option<usize> {
        let text = self.chat.items.iter().rev().find_map(|item| match item {
            Item::Assistant { id: other, markdown } if other == id => Some(markdown),
            _ => None,
        })?;
        Some(match &self.reveal {
            Some(reveal) if reveal.id == id => reveal.cut(text).len(),
            _ => text.len(),
        })
    }

    fn start_clock(&mut self, cx: &mut Context<Self>) {
        self.tick();
        self.clock = Some(cx.spawn(async move |view, cx| loop {
            let second = Duration::from_secs(1); // theme-exempt: the card's clock
            cx.background_executor().timer(second).await;
            let alive = view.update(cx, |view, cx| {
                view.tick();
                cx.notify();
            });
            if alive.is_err() {
                return;
            }
        }));
    }

    /// The speed and the clock change in the same frame.
    fn tick(&mut self) {
        self.now_ms = now_ms();
        let from = self.now_ms - SPEED_WINDOW_MS;
        self.written.retain(|&(at, _)| at >= from);
        let characters: usize = self.written.iter().map(|&(_, n)| n).sum();
        self.speed = (characters > 0).then(|| Speed {
            // About four characters a token.
            tokens_per_second: characters as f64 / 4.0 / (SPEED_WINDOW_MS as f64 / 1000.0),
            estimated: false,
        });
    }

    /// A thought opens while it is being written and folds after, until the
    /// reader has said otherwise (`transcriptReasoning` "live").
    fn follow_thought(&mut self, id: &str, live: bool) {
        if self.options.work_cards || !self.options.reasoning_live || self.chosen.contains(id) {
            return;
        }
        if live {
            self.open_steps.insert(id.to_string());
        } else {
            self.open_steps.remove(id);
        }
    }

    /// Open or close one step, as a click on its title would.
    pub fn toggle_step_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let scale = self.scale;
        self.toggle_step(id, None, scale, cx);
    }

    /// Open or close the newest card, as a click on its header would.
    pub fn toggle_newest_card(&mut self, cx: &mut Context<Self>) {
        let newest = self.entries.iter().rev().find_map(|entry| match entry {
            Entry::Card { key, tally, .. } => Some((key.clone(), tally.first_call.clone())),
            _ => None,
        });
        if let Some((key, first_call)) = newest {
            self.toggle_card(&key, first_call.as_deref(), cx);
            self.follow_end();
        }
    }

    /// Draw inline canvases in the reply, reading their documents through the
    /// window's host (`thread_artifact_list` only).
    pub fn draw_canvases(&mut self, host: Arc<dyn Host>, cx: &mut Context<Self>) {
        self.canvas_host = Some(host);
        self.canvases.clear();
        cx.notify();
    }

    /// A document shown inside the reply: part of the answer, never a step.
    fn canvas(&mut self, call: &Call, width: Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        let host = self.canvas_host.clone()?;
        let t = theme::get(cx);
        let result = results::json(call.result.as_deref());
        let found = |key: &str| {
            result
                .as_ref()
                .and_then(|r| results::string(r, key))
                .map(str::to_string)
        };
        let element = match (result.is_some(), found("artifactId")) {
            (true, Some(artifact)) => {
                let chat = self.chat.id.clone();
                let version = found("versionTag").unwrap_or_default();
                let title = argument(&call.args, "title").unwrap_or_default();
                let document = self.canvases.entry(call.id.clone()).or_insert_with(|| {
                    cx.new(|cx| InlineDocument::new(host, chat, artifact, version, title, cx))
                });
                document.clone().into_any_element()
            }
            _ if call.running => div()
                .text_role(Role::Help, cx)
                .text_color(t.color.text_muted)
                .child("Writing a canvas…")
                .into_any_element(),
            _ => return None,
        };
        let id = call.id.clone();
        Some(
            div()
                .debug_selector(move || format!("canvas-{id}"))
                .w(width)
                .min_w_0()
                .child(element)
                .into_any_element(),
        )
    }

    /// A call's own tool name (`delete_path`), by the call's id.
    pub fn tool_name(&self, id: &str) -> Option<String> {
        // The newest call of that id is the one being asked about.
        self.chat.items.iter().rev().find_map(|item| match item {
            Item::Tool { id: other, call, .. } if call_id(other) == id => {
                let inner = (call.tool == "call_tool")
                    .then(|| serde_json::from_str::<serde_json::Value>(&call.args).ok())
                    .flatten()
                    .and_then(|args| args["name"].as_str().map(str::to_string));
                inner.or_else(|| (!call.tool.is_empty()).then(|| call.tool.clone()))
            }
            _ => None,
        })
    }

    /// How many times the pinned copy has come or gone, for a replay to check
    /// it does not flicker.
    pub fn pin_changes(&self) -> usize {
        self.slide.0
    }

    /// Whether the pinned copy is on screen, or sliding onto it.
    pub fn pin_showing(&self) -> bool {
        self.slide.1
    }

    /// Where each row on screen is drawn, for a replay to check nothing jumps.
    pub fn row_tops(&self) -> Vec<(String, f32)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(at, entry)| {
                let bounds = self.list.bounds_for_item(at)?;
                Some((entry.key(), f32::from(bounds.top())))
            })
            .collect()
    }

    /// The rows in their order, on screen or not.
    pub fn row_keys(&self) -> Vec<String> {
        self.entries.iter().map(Entry::key).collect()
    }

    /// Put a row at the top of the view, as a reader who scrolled there.
    pub fn scroll_to_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.list.pause_following_tail();
        self.list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    /// The connection dropped and the same request is going out again. The line
    /// leaves by itself as soon as anything of the reply arrives. `attempt` is
    /// the try that failed, 1-based.
    pub fn retrying(&mut self, attempt: u32, max_attempts: u32, reason: &str, cx: &mut Context<Self>) {
        self.retrying = Some(retry_label(attempt, max_attempts, reason).into());
        self.remeasure_room();
        cx.notify();
    }

    /// The reader's own hand moved the page by this much (positive is down):
    /// the wheel, a touchpad, a key, the thumb. The only thing the pinned
    /// question listens to.
    fn hand(&mut self, delta: f32) {
        if delta != 0.0 {
            self.head.hand(delta);
            self.moved_by_hand = true;
        }
    }

    /// How far the thumb in the reader's hand took the page since the last
    /// frame. A frame in which the rows are measured again says nothing.
    fn follow_the_thumb(&mut self) {
        if !self.list.is_scrollbar_dragging() {
            self.thumb = None;
            return;
        }
        let at = -f32::from(self.list.scroll_px_offset_for_scrollbar().y);
        if let Some(from) = self.thumb.replace(at) {
            self.hand(at - from);
        }
    }

    /// What stands around the running card's body, as last drawn: its row less
    /// the body, and the air over the message box. Read before the list lays its
    /// rows out, since it cannot be asked while it does.
    fn measure_running_card(&mut self, cx: &App) {
        let Some(at) = self
            .entries
            .iter()
            .rposition(|entry| matches!(entry, Entry::Card { running: true, .. }))
        else {
            return;
        };
        let Some(row) = self.list.bounds_for_item(at).map(|bounds| bounds.size.height) else {
            return;
        };
        let air = theme::get(cx).space.s3;
        let Entry::Card { key, .. } = &self.entries[at] else {
            return;
        };
        if let Some(state) = self.cards.get_mut(key) {
            let body = px(state.scroll.borrow().drawn);
            if body > px(0.) && row > body && !state.is_folding() {
                state.around = Some(row - body + air);
            }
        }
    }

    /// The question whose turn is at the top edge, and how far past the edge its
    /// own place is.
    fn at_the_edge(&self, cx: &App) -> Option<(usize, Place)> {
        let edge = self.list.viewport_bounds().top();
        // A row that ends within a pixel of the edge is above it: a question
        // stands at the top on whole device pixels, not to the last fraction.
        let first = (0..self.entries.len()).find(|&at| {
            self.list
                .bounds_for_item(at)
                .is_some_and(|bounds| bounds.bottom() > edge + theme::stroke::HAIRLINE)
        });
        // A frame in which no row has its place yet says nothing new.
        let Some(first) = first else { return self.edge };
        let question = (0..=first)
            .rev()
            .find(|&at| matches!(self.entries[at], Entry::User { .. }))?;
        // The bubble sits under the air between turns, the pinned copy's nearly at
        // the top. It takes over when the bubble has come up to it: any sooner
        // and the bubble shows below the copy, the question twice.
        let space = theme::get(cx).space;
        let air = if question == 0 { space.s6 } else { space.s5 };
        let lead = air - space.s1 + theme::stroke::HAIRLINE;
        let place = if question < first {
            Place::Past
        } else {
            match self.list.bounds_for_item(question) {
                Some(bounds) if edge - bounds.top() > lead => Place::Partly,
                _ => Place::InView,
            }
        };
        Some((question, place))
    }

    /// What floats over the list and depends on where its rows are: the pinned
    /// question and the "Latest" button. Built and drawn only after the list
    /// has laid its rows out in this frame. Asked any earlier, a row whose text
    /// has just grown has no place yet, which read as "no question above": the
    /// pinned copy left for a frame and slid back in, once per streamed word.
    fn over_the_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.drawn = Some(self.list.logical_scroll_top());
        self.follow_the_thumb();
        self.hold_question(window, cx);
        if self.is_at_end() {
            self.head.at_the_end();
        }
        let pinned = self.pinned(window, cx);
        let space = theme::get(cx).space;
        self.note_the_end(f32::from(space.s3));
        // The arrow is for something of the chat that is out of view below. The
        // room kept under a question is no part of it, and neither is where the
        // list counts its own end: asked that, it showed the arrow with the last
        // line in view (Alvan's recording, 2026-12-31).
        let away = !self.is_question_held()
            && (self.pinned || !self.list.is_following_tail())
            && self.entries.len().checked_sub(1).is_some_and(|last| {
                self.list
                    .bounds_for_item(last)
                    .is_none_or(|item| item.bottom() > self.list.viewport_bounds().bottom())
            });
        // Not while a card opens or closes, or the page glides after a click:
        // what is out of view is still moving.
        let folding = self.cards.values().any(CardState::is_folding);
        self.after_click(folding, window, cx);
        self.go_on(window, cx);
        self.roll_on(window, cx);
        let gliding = self.glide.is_some()
            || self.clicked.is_some()
            || self.travel.is_some()
            || !self.unfolds.is_empty();
        let latest = (away && !folding && !gliding).then(|| {
            let jump = cx.listener(|this, _, _, cx| {
                this.go_to_end(cx);
                cx.notify();
            });
            div()
                .debug_selector(|| "latest-jump".into())
                .child(jump_to_end("latest", jump, cx))
        });
        div()
            .size_full()
            .relative()
            // The pinned question slides out of this edge.
            .overflow_hidden()
            .child(pinned)
            // Floating over the bottom edge: the chat runs down to the message
            // box, and the button is only there away from the end.
            .children(latest.map(|latest| {
                div()
                    .absolute()
                    .bottom(space.s2)
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(latest)
            }))
            .into_any_element()
    }

    /// The pinned copy of the question, and the fade under the top edge when
    /// there is none.
    fn pinned(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let by_hand = std::mem::take(&mut self.moved_by_hand);
        let found = self.at_the_edge(cx);
        self.edge = found;
        // With work cards the question slides away and back (`headroom.rs`).
        // Without them it is pinned while the reader asks for that, or not at all.
        let cards = self.options.work_cards;
        // A new question is on its way to the top: the one before it leaves, or
        // it would lie over the new one as it arrives.
        let coming_up = self.is_on_its_way();
        let pin = found.map_or(Pin::Away, |(_, place)| match () {
            () if coming_up => Pin::Away,
            () if cards => self.head.look(place),
            () if self.options.sticky_user && place != Place::InView => Pin::Pinned,
            () => Pin::Away,
        });
        let showing = pin == Pin::Pinned;
        if showing != self.slide.1 {
            // Slid over the reply; placed where it takes over from the question
            // itself.
            let place = found.map(|(_, place)| place);
            let slides = coming_up || cards && (by_hand || place == Some(Place::Past));
            self.slide = (self.slide.0 + 1, showing, !slides);
        }
        let first = self.list.logical_scroll_top();
        let scrolled = first.item_ix > 0 || first.offset_in_item > px(0.0);
        let t = theme::get(cx);
        let color = t.color;
        let reduce = t.reduce_motion;
        let mut layer = div().absolute().top_0().left_0().right_0();
        if !showing && scrolled {
            layer = layer.child(
                // Over the rows: it must take no room in the layer.
                div().absolute().top_0().left_0().h(theme::EDGE_FADE).w_full().bg(linear_gradient(
                    180.0,
                    linear_color_stop(color.conversation, 0.0),
                    linear_color_stop(color.conversation.opacity(0.0), 1.0),
                )),
            );
        }
        let (number, coming, snap) = self.slide;
        let Some((question, place)) = found else { return layer };
        // Away and never slid: nothing to draw at all.
        if place == Place::InView || (!coming && (snap || reduce || number == 0)) {
            return layer;
        }
        let Some(Entry::User { id, text, .. }) = self.entries.get(question).cloned() else {
            return layer;
        };
        if text.is_empty() {
            return layer;
        }
        let words = self.message_words(&format!("pin:{id}"), SharedString::from(text.clone()), cx);
        let me = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let tall = f32::from(bounds.size.height);
                let me = me.clone();
                cx.defer(move |cx| {
                    me.update(cx, |view, cx| {
                        if (view.head_height - tall).abs() > 0.5 {
                            view.head_height = tall;
                            cx.notify();
                        }
                    })
                    .ok();
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let t = theme::get(cx);
        let (color, radius, space) = (t.color, t.radius, t.space);
        let copy = copy_button(
            SharedString::from(format!("copy-pin:{id}")),
            text.into(),
            window,
            cx,
        );
        // Opaque: the reply scrolls under it.
        let bubble = div()
            .relative()
            .w_full()
            .max_w(theme::COLUMN_WIDTH)
            .px(space.s6)
            .pt(space.s1)
            .child(
                div()
                    .rounded(radius.bubble)
                    .bg(color.conversation)
                    .child(message_band(
                        None,
                        Some(words),
                        copy.into_any_element(),
                        self.options.actions_visible,
                        cx,
                    )),
            )
            .child(measure);
        let tall = self.head_height;
        let holder = div()
            .w_full()
            .flex()
            .justify_center()
            .debug_selector(|| "pinned-question".into())
            .relative()
            // The whole band is the sheet, as today: no line of the reply shows
            // above the bubble or beside it, and it fades away under it.
            .bg(color.conversation)
            // A click on it is not a click on the step it covers. Gone, it covers
            // nothing: the card's title stands in that place.
            .when(coming, |this| this.block_mouse_except_scroll())
            .child(bubble)
            .child(
                div()
                    .absolute()
                    .top_full()
                    .left_0()
                    .h(space.s3)
                    .w_full()
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(color.conversation, 0.0),
                        linear_color_stop(color.conversation.opacity(0.0), 1.0),
                    )),
            );
        let holder = if snap || reduce {
            holder.into_any_element()
        } else {
            holder
                .with_animation(
                    ("pinned-question", number),
                    Animation::new(theme::motion::GLIDE).with_easing(|t| theme::motion::ENTER.at(t)),
                    move |holder, t| {
                        let in_view = if coming { t } else { 1.0 - t };
                        // None of it in view means nothing painted: before the
                        // first measure its height reads as 0, which drew it
                        // whole for a frame and then jumped it out to slide in.
                        holder
                            .top(px((in_view - 1.0) * tall))
                            // The curve answers a hair above 0 at its start.
                            .when(in_view < 0.01, |holder| holder.opacity(0.0))
                    },
                )
                .into_any_element()
        };
        layer.child(holder)
    }

    fn follow_end(&mut self) {
        self.pinned = false;
        // With a question at the top, that is the end.
        if self.stand_at_question() {
            return;
        }
        self.remeasure_room();
        self.list.scroll_to_end();
        self.list.set_follow_mode(FollowMode::Tail);
    }

    fn remeasure_room(&mut self) {
        let count = self.list.item_count();
        self.list.remeasure_items(count.saturating_sub(1)..count);
    }

    /// Hold the view exactly where it is: what the reader touches must not move,
    /// whatever arrives or folds under it.
    pub(crate) fn freeze(&mut self) {
        (self.glide, self.clicked, self.travel) = (None, None, None);
        self.wheel = None;
        // The list's own place, not one worked out from where rows were drawn: a
        // row whose text has just grown has no place until the next frame, and
        // the next row that had one took the view somewhere else.
        let mut held = self.list.logical_scroll_top();
        if held.item_ix >= self.list.item_count() {
            // Sent to the end and not drawn there yet: what is on screen is the
            // last frame's. Without one there is no row to hold, and the room
            // kept below would be all there is to see.
            let Some(drawn) = self.drawn.filter(|at| at.item_ix < self.list.item_count()) else {
                return;
            };
            held = drawn;
        }
        self.list.set_follow_mode(FollowMode::Normal);
        self.list.scroll_to(held);
        // Room below, so a fold cannot pull the page down to fill it.
        self.pinned = true;
        self.leave_question();
        self.remeasure_room();
    }

    /// The reader scrolled: from the end of the chat it follows again.
    fn release(&mut self) {
        self.touch_question();
        if self.pinned {
            self.pinned = false;
            // Following again is offered, not taken: the list resumes by itself
            // once the reader is at the end. (Setting the mode scrolls to the
            // end, so their place is put back.)
            let place = self.list.logical_scroll_top();
            self.remeasure_room();
            self.list.set_follow_mode(FollowMode::Tail);
            self.list.scroll_to(place);
        }
    }

    pub(crate) fn remeasure(&mut self) {
        let count = self.list.item_count();
        self.list.remeasure_items(0..count);
    }

    fn toggle_card(&mut self, key: &str, first_call: Option<&str>, cx: &mut Context<Self>) {
        let reduce = theme::get(cx).reduce_motion;
        let scale = self.scale;
        // A card not drawn yet has no state to flip.
        let running = self.entries.iter().any(|entry| {
            matches!(entry, Entry::Card { key: other, running: true, .. } if other == key)
        });
        // A running card keeps its size, so the chat goes on as it was: still
        // following, or where the reader had left it.
        if !running {
            self.freeze();
        }
        let state = self
            .cards
            .entry(key.to_string())
            .or_insert_with(|| CardState::new(running, false));
        state.toggle(running, scale, reduce);
        if let Some(call) = first_call {
            self.remembered.set(&self.chat.id, call, state.open);
        }
        self.remeasure();
        cx.notify();
    }

    /// The room changed: every row is measured again, and the reader keeps
    /// their place.
    fn resized(&mut self, size: Size<Pixels>) -> bool {
        if size == self.view {
            return false;
        }
        self.view = size;
        self.thumb = None;
        self.list.remeasure();
        // A change of width forgets every height.
        self.guess_heights();
        true
    }

    /// Give every row not yet drawn a guessed height. With none it counts for
    /// nothing: a long chat then had almost no length, so the bar barely moved
    /// off the end and a page up leapt hundreds of turns.
    fn guess_heights(&self) {
        // Returns the same list, its state shared.
        let _ = self.list.clone().with_uniform_item_height(ROW_GUESS);
    }

    fn take_over(&self, cx: &mut Context<Self>) -> TakeOver {
        let view = cx.entity().downgrade();
        Rc::new(move |_, cx| {
            view.update(cx, |view, _| view.freeze()).ok();
        })
    }

    fn toggle_with(&self, card: Option<String>, cx: &mut Context<Self>) -> Toggle {
        let view = cx.entity().downgrade();
        Rc::new(move |id: &str, window: &mut Window, cx: &mut App| {
            let scale = window.scale_factor();
            view.update(cx, |view, cx| {
                view.toggle_step(id, card.as_deref(), scale, cx)
            })
            .ok();
        })
    }

    /// A call's opened step. A made picture needs the view: it reads files.
    fn opened_call(
        &mut self,
        call: &Call,
        follow: bool,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<Opened> {
        // A picture that was made, captured or read is drawn; it needs the
        // view, which reads the file.
        let pictured = call.tool == "generate_image"
            || (matches!(
                call.tool.as_str(),
                "browser_screenshot" | "canvas_screenshot" | "file_read"
            )
                && crate::made::holds_picture(call.result.as_deref()));
        if !pictured || !self.is_shown(&call.id) {
            let place = if self.is_shown(&call.id) {
                results::Place {
                    files: self.lines.entry(call.id.clone()).or_default().clone(),
                    seen: self.results.get(&call.id).map(|scroll| scroll.borrow().sight()).unwrap_or_default(),
                    width,
                }
            } else {
                self.lines.remove(&call.id);
                results::Place::default()
            };
            let opened = self.opened(&call.id, follow, cx, |cx| results::show(call, &place, cx));
            return opened.map(|opened| Opened { corner: results::corner(call), ..opened });
        }
        let body = self.made_picture(call, cx);
        let opened = self.opened(&call.id, follow, cx, |_| Shown { head: None, body });
        opened.map(|opened| Opened { bare: true, ..opened })
    }

    fn call_step(
        &mut self,
        call: &Call,
        mut line: Line,
        width: Pixels,
        toggle: Toggle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut opened = self.opened_call(call, call.running, width, cx);
        if let (Some(opened), true) = (opened.as_mut(), call.tool.starts_with("mcp_")) {
            // The only place the chat says a payload left, and unasked.
            let words = mcp::delivery(&call.tool, &self.mcp);
            let t = theme::get(cx);
            let body = std::mem::replace(&mut opened.body, Empty.into_any_element());
            opened.body = div()
                .flex()
                .flex_col()
                .gap(t.space.s2)
                .child(body)
                .child(
                    div()
                        .text_role(Role::Label, cx)
                        .text_color(t.color.text_subtle)
                        .child(words),
                )
                .into_any_element();
        }
        runs::tell(&mut line, call, &self.runs);
        // A step that takes a while counts; most are over before it would show.
        let running = call.started_ms.filter(|_| call.running).map(|from| self.now_ms - from);
        if let Some(so_far) = running.filter(|ms| *ms >= COUNTED_AFTER_MS && !call.tool.starts_with("mcp_")) {
            line.time = Some(worked(so_far));
        }
        line.fresh = call
            .ended_ms
            .is_some_and(|at| !self.here.contains(&call.id) && (0..FRESH_MS).contains(&(now_ms() - at)));
        line.action = self
            .background_control(call, cx)
            .or_else(|| self.stop_waiting_control(call, cx));
        step(line, opened, width, toggle, cx)
    }

    /// Calls in a row to one server: its header, and one line each under it.
    fn lane(
        &mut self,
        calls: &[Call],
        servers: &[McpServer],
        width: Pixels,
        toggle: Toggle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        let (space, border) = (t.space, t.color.border);
        let inner = width - space.s4 - space.s3 - theme::stroke::HAIRLINE;
        let head = mcp::header(calls, servers, width, cx);
        let mut rows = div()
            .ml(space.s4)
            .pl(space.s3)
            .border_l(theme::stroke::HAIRLINE)
            .border_color(border)
            .flex()
            .flex_col();
        for call in calls {
            let tool = call.tool.as_str();
            let mut line = call_line(call);
            line.title = mcp::operation(tool, servers).into();
            line.tile = Some(
                mcp::tile(mcp::initials(tool, servers), mcp::remote(tool, servers), cx)
                    .into_any_element(),
            );
            line.detail = if call.running {
                "Waiting for the server\u{2026}".into()
            } else {
                let took = call.started_ms.zip(call.ended_ms).map(|(from, to)| to - from);
                let took = took.filter(|ms| *ms >= 500).map(worked);
                [Some(mcp::outcome(call)), took]
                    .into_iter()
                    .flatten()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" \u{00b7} ")
            };
            rows = rows.child(self.call_step(call, line, inner, toggle.clone(), cx));
        }
        div()
            .debug_selector({
                let id = calls[0].id.clone();
                move || format!("lane-{id}")
            })
            .w(width)
            .flex()
            .flex_col()
            .child(head)
            .child(rows)
            .into_any_element()
    }

    /// The servers in the window's MCP list, so a lane can name them.
    pub fn set_mcp_servers(&mut self, servers: Vec<McpServer>, cx: &mut Context<Self>) {
        if *self.mcp != *servers {
            self.mcp = servers.into();
            self.list.remeasure();
            cx.notify();
        }
    }

    fn opened(
        &mut self,
        id: &str,
        follow: bool,
        cx: &mut Context<Self>,
        show: impl FnOnce(&App) -> Shown,
    ) -> Option<Opened> {
        if !self.is_shown(id) {
            return None;
        }
        let scroll = self
            .results
            .entry(id.to_string())
            .or_insert_with(|| {
                Rc::new(RefCell::new(if follow {
                    Scroll::following()
                } else {
                    Scroll::default()
                }))
            })
            .clone();
        let head_scroll = self.results.entry(format!("{id}:head")).or_default().clone();
        let Shown { head, body } = show(cx);
        Some(Opened {
            head,
            head_scroll,
            body,
            corner: None,
            scroll,
            take_over: Some(self.take_over(cx)),
            bare: false,
            unfold: self.unfolds.get(id).cloned(),
        })
    }

    /// A reply's text as Markdown.
    fn prose(
        &mut self,
        id: &str,
        text: &str,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chat = self.chat.id.clone();
        let view = cx.entity().downgrade();
        let live = self.chat.running;
        let text = match &self.reveal {
            Some(reveal) if reveal.id == id => reveal.cut(text),
            _ => text,
        };
        let parsed = self.markdown.entry(id.to_string()).or_insert_with(|| {
            let around = Arc::new(Mutex::new(Around::default()));
            Markdown {
                state: cx.new(|cx| TextViewState::markdown(text, cx)),
                extensions: extensions(&chat, id, around.clone()),
                around,
                linked: None,
            }
        });
        let stamp = crate::file_names::stamp(cx);
        let text = match &parsed.linked {
            Some((was, then, with)) if was.as_ref() == text && *then == stamp => with.clone(),
            _ => {
                let given = SharedString::from(text.to_string());
                let with = crate::file_names::linked(text, |name| crate::file_names::file_of(&chat, name, cx))
                    .map_or_else(|| given.clone(), SharedString::from);
                parsed.linked = Some((given, stamp, with.clone()));
                with
            }
        };
        *parsed.around.lock().unwrap_or_else(PoisonError::into_inner) = Around {
            width,
            live,
            source: text.clone(),
            view: Some(view),
            layout: self.options.reply_layout,
        };
        parsed
            .state
            .update(cx, |state, cx| state.set_text(&text, cx));
        let (state, extensions) = (parsed.state.clone(), parsed.extensions.clone());
        let style = reply_style(text.trim_start().starts_with('#'), window, cx);
        let t = theme::get(cx);
        div()
            .w_full()
            .min_w_0()
            .text_role(Role::Reply, cx)
            .font_weight(t.font.message_weight)
            .child(
                TextView::new(&state)
                    // Without this a click hands any address to Windows.
                    .on_link_click({
                        let chat = SharedString::from(chat.clone());
                        move |href, _, window, cx| crate::links::open(&chat, href, window, cx)
                    })
                    .link_tooltip({
                        let chat = SharedString::from(chat.clone());
                        move |href, window, cx| crate::links::hint(&chat, href, window, cx)
                    })
                    .style(style)
                    .markdown_extensions(extensions)
                    .selectable(true),
            )
            .into_any_element()
    }

    /// The elements of one row of a turn, each with its id. A run of calls is
    /// one element per call.
    #[allow(clippy::too_many_arguments)]
    fn row_elements(
        &mut self,
        row: &Row,
        card: Option<&str>,
        live: bool,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(String, AnyElement)> {
        let toggle = self.toggle_with(card.map(str::to_string), cx);
        match row {
            Row::Content { id, text } => {
                let element = self.prose(id, text, width, window, cx);
                let text = div()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("prose-{id}")
                    })
                    .w_full()
                    .min_w_0()
                    .child(element);
                vec![(id.clone(), text.into_any_element())]
            }
            Row::Thinking {
                id,
                text,
                duration_ms,
                ..
            } => {
                self.follow_thought(id, live);
                let written = match &self.reveal {
                    Some(reveal) if reveal.id == *id => reveal.cut(text),
                    _ => text,
                }
                .to_string();
                let opened = self.opened(id, live, cx, |cx| thought_text(id, &written, cx));
                vec![(id.clone(), thought(id, *duration_ms, live, opened, width, toggle, cx))]
            }
            Row::Tools { id: run, calls } => {
                let servers = self.mcp.clone();
                let mut out = Vec::new();
                let mut rest = calls.as_slice();
                while let Some(first) = rest.first() {
                    let key = mcp::key(&first.tool, &servers);
                    // Calls in a row to one MCP server are one lane.
                    let run = match &key {
                        Some(_) => rest
                            .iter()
                            .take_while(|c| mcp::key(&c.tool, &servers) == key)
                            .count(),
                        None => 1,
                    };
                    let (lane, after) = rest.split_at(run);
                    rest = after;
                    if key.is_some() {
                        let element = self.lane(lane, &servers, width, toggle.clone(), cx);
                        out.push((first.id.clone(), element));
                    } else {
                        let line = call_line(first);
                        out.push((first.id.clone(), self.call_step(first, line, width, toggle.clone(), cx)));
                    }
                }
                if card.is_none() && !self.options.work_cards {
                    return self.run_group(run, calls, out, live, width, cx);
                }
                out
            }
            Row::Canvas { id, call, side } => {
                if *side == Some(Placement::Inline) && !call.failed {
                    if let Some(element) = self.canvas(call, width, cx) {
                        return vec![(id.clone(), element)];
                    }
                }
                if call.tool == "present_artifact" {
                    return vec![(id.clone(), self.document_card(call, width, cx))];
                }
                let opened = self.opened_call(call, false, width, cx);
                let element = step(call_line(call), opened, width, toggle, cx);
                vec![(id.clone(), element)]
            }
            Row::Chapter { id, title } => {
                // The whole line folds what is under it, up to the next chapter.
                let closed = self.is_folded(id);
                let chapter = id.clone();
                let element = self.chapter_head(
                    id,
                    title,
                    closed,
                    None,
                    width,
                    move |view, cx| view.toggle_chapter(&chapter, cx),
                    cx,
                );
                vec![(id.clone(), element)]
            }
            Row::Note {
                id,
                kind,
                title,
                text,
            } => {
                let failed = title == crate::chat::FAILED_TITLE;
                match kind {
                    NoteKind::AgentReport => {
                        let read = notes::report(text);
                        let open = self.open_steps.contains(id);
                        let words = self.prose(
                            id,
                            &read.body,
                            width - theme::get(cx).space.s3 * 2.0,
                            window,
                            cx,
                        );
                        let key = id.clone();
                        let toggle = toggle.clone();
                        let open_close = move |window: &mut Window, cx: &mut App| {
                            toggle(&key, window, cx)
                        };
                        let element = notes::report_card(
                            id, title, &read, words, open, width, open_close, cx,
                        );
                        return vec![(id.clone(), element)];
                    }
                    NoteKind::Compaction => {
                        return vec![(id.clone(), notes::compaction(id, text, width, cx))];
                    }
                    NoteKind::Said => {
                        return vec![(id.clone(), self.said(id, text, width, window, cx))];
                    }
                    // A made picture's prompt stays a step; a failed reply keeps
                    // its red mark.
                    NoteKind::Notice if !failed && title != "Picture" => {
                        return vec![(id.clone(), notes::notice(id, text, width, cx))];
                    }
                    _ => {}
                }
                let line = Line {
                    id: id.clone(),
                    mark: if failed { Mark::Failed } else { Mark::None },
                    icon: Name::ReportSubmit,
                    title: title.clone().into(),
                    live: false,
                    detail: note_detail(title, text),
                    file: None,
                    files: Vec::new(),
                    outcome: None,
                    time: None,
                    fresh: false,
                    action: None,
                    tile: None,
                };
                let opened = self.opened(id, false, cx, |cx| thought_text(id, text, cx));
                vec![(id.clone(), step(line, opened, width, toggle, cx))]
            }
        }
    }

    fn card_element(
        &mut self,
        at: usize,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(Entry::Card {
            key,
            work,
            tally,
            running,
            speed,
        }) = self.entries.get(at).cloned()
        else {
            return div().into_any_element();
        };
        let reduce = theme::get(cx).reduce_motion;
        let scale = window.scale_factor();
        let first_call = tally.first_call.clone();
        let remembered = first_call
            .as_deref()
            .is_some_and(|call| self.remembered.is_open(&self.chat.id, call));
        if !self.cards.contains_key(&key) {
            // The waiting card becomes the first real one.
            let waiting = self.cards.remove(WAITING).filter(|_| running);
            let state = waiting.unwrap_or_else(|| CardState::new(running, remembered));
            self.cards.insert(key.clone(), state);
        }
        if let Some(state) = self.cards.get_mut(&key) {
            state.settle(running, scale, reduce);
            state.scroll.borrow_mut().set_pace(self.options.glide_ms);
        }

        let now = self.now_ms;
        let mut rows = Vec::new();
        let mut folded = false;
        for (number, row) in work.iter().enumerate() {
            if self.options.hide_reasoning && matches!(row, Row::Thinking { .. }) {
                continue;
            }
            match row {
                Row::Chapter { id, .. } => folded = self.is_folded(id),
                _ if folded => continue,
                _ => {}
            }
            let live = running && number + 1 == work.len();
            let moves_in = !is_work(row);
            for (id, element) in self.row_elements(row, Some(&key), live, width, window, cx) {
                // A step new to this running turn fades in where it lands.
                let started = match row {
                    Row::Tools { calls, .. } => {
                        calls.iter().find(|c| c.id == id).and_then(|c| c.started_ms)
                    }
                    _ => None,
                };
                // Here when the chat was opened: it did not arrive.
                let arrives =
                    self.options.smooth_tools && !reduce && !moves_in && !self.here.contains(&id);
                // Under one name from first to last: what moves inside a row (its
                // tick fading in, the spinner) is known by the names around it,
                // and starts over when one of them goes.
                let name = SharedString::from(format!("arrive:{id}"));
                let element = if arrives && is_arriving(started, running, now) {
                    div()
                        .child(element)
                        .with_animation(name, Animation::new(theme::motion::SLOW), |this, t| this.opacity(t))
                        .into_any_element()
                } else if moves_in {
                    element
                } else {
                    div().id(name).child(element).into_any_element()
                };
                rows.push(Child { id, element });
            }
        }
        // What is written under the running card is laid out with it, where it
        // will sit once the card takes it.
        let mut below = Vec::new();
        let mut joined = 0;
        if running && self.running_card() == Some(at) {
            for entry in self.entries[at + 1..].to_vec() {
                let Entry::Row(row) = entry else { continue };
                let said = matches!(row, Row::Note { kind: NoteKind::Said, .. });
                // These rows share the running card's layout, not its chapter state.
                for (id, element) in self.row_elements(&row, None, false, width, window, cx) {
                    // A message right under the last step stands on the spine
                    // already, so nothing moves when the card takes it. It is not
                    // one of the card's own: those are no controls while it is
                    // closed, and this one has an "Edit".
                    let element = if said && self.options.spine && below.len() == joined {
                        joined += 1;
                        on_spine(element, width, true, cx)
                    } else {
                        off_spine(element, width, cx)
                    };
                    below.push(Child { id, element });
                }
            }
        }
        // Every row sits on the spine; the last one ends it.
        let count = rows.len() + joined;
        for (number, row) in rows.iter_mut().enumerate() {
            let element = std::mem::replace(&mut row.element, Empty.into_any_element());
            row.element = if self.options.spine {
                on_spine(element, width, number + 1 == count, cx)
            } else {
                off_spine(element, width, cx)
            };
        }

        let finished = tally
            .started_ms
            .zip(tally.ended_ms)
            .map(|(start, end)| end - start);
        let header = Header {
            running,
            doing: now_doing(&work, &(0..work.len()).collect::<Vec<_>>()),
            tally: tally_line(&tally),
            spent_ms: if running {
                tally.started_ms.map(|start| (now - start).max(0))
            } else {
                finished
            },
            speed: if running { self.speed } else { speed },
            steps: tally.thoughts + tally.calls,
        };
        let view = cx.entity().downgrade();
        let toggle: Rc<dyn Fn(&mut Window, &mut App)> = {
            let key = key.clone();
            Rc::new(move |_, cx| {
                view.update(cx, |view, cx| {
                    view.toggle_card(&key, first_call.as_deref(), cx)
                })
                .ok();
            })
        };
        // Reading back inside a running card is the card's own: the chat goes on
        // following, as today.
        let take_over: TakeOver = if running {
            Rc::new(|_, _| {})
        } else {
            self.take_over(cx)
        };
        let view_height = self.view.height;
        let window_height = window.viewport_size().height;
        let answering = running && self.running_card().is_none();
        let Some(state) = self.cards.get_mut(&key) else {
            return div().into_any_element();
        };
        if answering {
            state.detach();
        }
        card(
            Card {
                key: &key,
                header,
                state,
                rows,
                below,
                width,
                view_height,
                window_height,
                take_over,
                toggle,
            },
            window,
            cx,
        )
    }

    /// Today's `ReconnectCard`: a runtime notice, not the model talking.
    fn retry_line(&self, label: SharedString, cx: &App) -> AnyElement {
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let column = if self.view.width > px(0.) {
            self.view.width.min(theme::COLUMN_WIDTH)
        } else {
            theme::COLUMN_WIDTH
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .child(
                div().w(column).px(space.s6).py(space.s2).child(
                    div()
                        .debug_selector(|| "retrying".into())
                        .flex()
                        .items_center()
                        .gap(space.s2)
                        .px(space.s3)
                        .py(space.s2)
                        .rounded(radius.md)
                        .border_l(theme::stroke::HAIRLINE * 2.0)
                        .border_color(color.warning)
                        .bg(color.warning_soft)
                        .text_role(Role::Help, cx)
                        .child(Spinner::new().xsmall().color(color.warning))
                        .child(div().flex_1().min_w_0().child(label)),
                ),
            )
            .into_any_element()
    }

    /// A click on a chapter heading: its steps fold away or come back. Kept
    /// per chat, with the open cards.
    fn toggle_chapter(&mut self, id: &str, cx: &mut Context<Self>) {
        self.freeze();
        let folded = self.is_folded(id);
        self.remembered.set(&self.chat.id, &fold_key(id), !folded);
        self.remeasure();
        cx.notify();
    }

    fn is_folded(&self, id: &str) -> bool {
        self.remembered.is_open(&self.chat.id, &fold_key(id))
    }

    /// Show "Stop waiting" on calls that only wait, after 3 s.
    pub fn offer_stop_waiting(&mut self, offer: bool, cx: &mut Context<Self>) {
        self.stop_waiting = offer;
        cx.notify();
    }

    /// Offer "Add to message" and "Add as quote" on selected words.
    pub fn offer_selected(
        &mut self,
        take: impl Fn(Selected, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.take_selected = Some(Rc::new(take));
        cx.notify();
    }

    /// Show "Retry" on a finished or failed turn.
    pub fn offer_retry(&mut self, offer: bool, cx: &mut Context<Self>) {
        self.retry = offer;
        cx.notify();
    }

    /// Apply the saved transcript choices.
    pub fn set_options(&mut self, options: Options, cx: &mut Context<Self>) {
        if self.options != options {
            let cards = self.options.work_cards != options.work_cards;
            self.options = options;
            // What opened by itself is not kept across the change.
            self.open_steps.retain(|id| self.chosen.contains(id));
            if cards {
                self.cards.clear();
                self.entries = self.build();
                self.list.reset(self.entries.len() + 1);
                self.guess_heights();
                self.follow_end();
            }
            self.remeasure();
            cx.notify();
        }
    }

    /// What `/` put on the open chat's messages, by item id. The window reads
    /// them from the saved chat.
    pub fn set_chips(&mut self, chips: HashMap<String, Vec<Chip>>, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.chips, chips);
        self.chips_that_wait();
        if self.chips != before {
            self.remeasure();
            cx.notify();
        }
    }

    /// The chat just shown has a turn under way (it waits for an approval, or
    /// was left while working). Call it after [`Self::show`]: the card says
    /// "Working", not "Worked".
    pub fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        if self.chat.running == running {
            return;
        }
        // The window says this right after showing a chat: a reader put back
        // where they were stays there.
        let held = (!self.list.is_following_tail()).then(|| self.list.logical_scroll_top());
        self.chat.joined(running);
        self.entries = self.build();
        self.list.reset(self.entries.len() + 1);
        self.guess_heights();
        if running {
            self.start_clock(cx);
        }
        self.follow_end();
        if let Some(place) = held.filter(|place| place.item_ix < self.entries.len()) {
            self.list.scroll_to(place);
        }
        cx.notify();
    }

    /// The person stopped this background run: a picture it was making says so.
    pub fn background_stopped(&mut self, process_id: &str, cx: &mut Context<Self>) {
        self.made.stopped(process_id);
        self.remeasure();
        cx.notify();
    }

    /// What the running card says it is doing ("Deleting notes.txt"), for a
    /// status line elsewhere. `None` when no turn is at work.
    pub fn now_doing(&self) -> Option<String> {
        if !self.chat.running {
            return None;
        }
        if !self.options.work_cards {
            return self.doing_without_cards();
        }
        let Some(Entry::Card { work, .. }) = self.live_card().and_then(|at| self.entries.get(at))
        else {
            return None;
        };
        let all: Vec<usize> = (0..work.len()).collect();
        Some(now_doing(work, &all)).filter(|words| !words.is_empty())
    }

    /// The same, but only for a call that is running: once it has ended the
    /// model has the word, and thinks.
    pub fn now_running(&self) -> Option<String> {
        let doing = self.now_doing()?;
        let calls = self.entries.iter().rev().find_map(|entry| match entry {
            Entry::Card { work, .. } => Some(work.last()),
            Entry::Row(row) => Some(Some(row)),
            _ => None,
        });
        let ended = matches!(calls.flatten(), Some(Row::Tools { calls, .. }) if calls.last().is_some_and(|call| !call.running));
        Some(if ended { "Thinking".into() } else { doing })
    }

    /// Show the pencil on sent messages. The window must handle
    /// [`TranscriptEvent::EditMessage`].
    pub fn offer_edit(&mut self, offer: bool, cx: &mut Context<Self>) {
        self.edit = offer;
        cx.notify();
    }

    fn start_editing(&mut self, id: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.freeze();
        self.editing = Some(Editing::new(id.to_string(), text, window, cx));
        self.remeasure();
        cx.notify();
    }

    pub(crate) fn stop_editing(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        self.remeasure();
        cx.notify();
    }

    pub(crate) fn send_edit(&mut self, cx: &mut Context<Self>) {
        if self.chat.running {
            return;
        }
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let text = editing.words.read(cx).value().trim().to_string();
        let found = self.entries.iter().find_map(|entry| match entry {
            Entry::User { id, pictures, .. } if *id == editing.id => {
                Some((id.clone(), pictures.clone()))
            }
            _ => None,
        });
        let Some((user_item_id, pictures)) = found else {
            return self.stop_editing(cx);
        };
        if text.is_empty() && pictures.is_empty() {
            return;
        }
        cx.emit(TranscriptEvent::EditMessage {
            chat_id: self.chat.id.clone(),
            user_item_id,
            text,
            pictures,
        });
        self.stop_editing(cx);
    }

    /// The message that opened the turn holding entry `at`, as a retry.
    fn retry_of(&self, at: usize) -> Option<TranscriptEvent> {
        if !self.retry || self.chat.running {
            return None;
        }
        let event = self.entries[..=at.min(self.entries.len().checked_sub(1)?)]
            .iter()
            .rev()
            .find_map(|entry| match entry {
                Entry::User { id, text, pictures, .. } => Some(TranscriptEvent::Retry {
                    chat_id: self.chat.id.clone(),
                    user_item_id: id.clone(),
                    text: text.clone(),
                    pictures: pictures.clone(),
                }),
                _ => None,
            })?;
        let TranscriptEvent::Retry { user_item_id, .. } = &event else {
            return None;
        };
        // A reply a background job started is not the person's message
        // again: today offers nothing there.
        (!self.chat.woken_since(user_item_id)).then_some(event)
    }

    /// A message's words: six lines at most until the reader opens it
    /// (`MessageBubble.tsx`). The words are laid out whole inside a clipped
    /// box, so whether they overflow is read from what was laid out.
    pub(crate) fn message_words(&mut self, id: &str, text: SharedString, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let color = t.color;
        let own = t.roles.get(Role::Own);
        let most = own.size * own.line * theme::CLAMP_LINES as f32;
        let open = self.unfolded.contains(id);
        let long = self.long.contains(id);
        let me = cx.entity().downgrade();
        let key = id.to_string();
        let measure = canvas(
            move |bounds, _, cx| {
                let over = bounds.size.height > most + theme::stroke::HAIRLINE;
                let (me, key) = (me.clone(), key.clone());
                cx.defer(move |cx| {
                    me.update(cx, |view, cx| view.measured(&key, over, cx)).ok();
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        // A file mentioned with `@` reads by its name, marked; so does what
        // `/` attached, where it stands.
        let own = self.chips.get(id.strip_prefix("pin:").unwrap_or(id));
        let (shown, marked, loose) = marked_words(&text, own.map_or(&[][..], Vec::as_slice));
        let loose: Vec<Chip> = loose.into_iter().cloned().collect();
        // Each pill under the words says what it is on hover.
        let pills_under = (!marked.is_empty())
            .then(|| Pills::new(id, &shown, &marked, own.map_or(&[][..], Vec::as_slice)));
        let tags: Vec<_> = marked
            .iter()
            .flat_map(|mark| {
                let words = mark.words();
                aurora_ui::tag_colors(&shown[words.clone()], cx)
                    .into_iter()
                    .map(move |(tag, style)| (words.start + tag.start..words.start + tag.end, style))
            })
            .collect();
        let words = div()
            .id(SharedString::from(format!("user-words:{id}")))
            .relative()
            .flex_none()
            .children(pills_under.map(|pills| div().absolute().top_0().left_0().size_full().child(pills)))
            .child(
                SelectableText::new(SharedString::from(format!("user:{id}")), shown)
                    .highlights(tags)
                    .selection_color(color.selection),
            )
            .child(measure);
        let key = id.to_string();
        // Chips with no place in the words stand over them, as today.
        let pills = (!loose.is_empty()).then(|| {
            let t = theme::get(cx);
            div()
                .flex()
                .flex_wrap()
                .gap(t.space.s1)
                .pb(t.space.s1)
                .children(loose.iter().map(|chip| {
                    let icon = aurora_ui::icon(chip_icon(&chip.kind)).size(theme::icon::SM);
                    let id = format!("chip-{id}-{}", chip.title);
                    let hint = chip.hint.clone().map(SharedString::from);
                    aurora_ui::pill_with(
                        icon.into_any_element(),
                        &chip.title,
                        t.control.xs.height,
                        theme::COLUMN_WIDTH,
                        false,
                        cx,
                    )
                    .text_role(Role::Quiet, cx)
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .when_some(hint, |this, hint| {
                        this.tooltip(aurora_ui::element_tooltip(chip.title.clone(), hint))
                    })
                }))
        });
        div()
            .flex()
            .flex_col()
            .children(pills)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .debug_selector({
                        let id = id.to_string();
                        move || format!("words-{id}")
                    })
                    .when(!open, |this| this.max_h(most).overflow_hidden())
                    .child(words),
            )
            .when(long, |this| {
                let size = theme::get(cx).control.sm;
                let chevron = aurora_ui::icon(Name::ChevronDown);
                let chevron = if open {
                    chevron.rotate(radians(std::f32::consts::PI))
                } else {
                    chevron
                };
                let words = if open { "Show less" } else { "Show full message" };
                let button = aurora_ui::icon_button_of(
                    SharedString::from(format!("more:{key}")),
                    chevron,
                    words,
                    size,
                    cx,
                )
                .on_click(cx.listener({
                    let key = key.clone();
                    move |view, _, _, cx| view.toggle_message(&key, cx)
                }));
                let key = key.clone();
                this.child(
                    div()
                        .flex()
                        .justify_center()
                        .debug_selector(move || format!("more-{key}"))
                        .child(button),
                )
            })
    }

    fn measured(&mut self, id: &str, over: bool, cx: &mut Context<Self>) {
        // An opened message is taller than the clamp too, so it stays long.
        if over != self.long.contains(id) {
            if over {
                self.long.insert(id.to_string());
            } else {
                self.long.remove(id);
                self.unfolded.remove(id);
            }
            self.remeasure();
            cx.notify();
        }
    }

    fn toggle_message(&mut self, id: &str, cx: &mut Context<Self>) {
        self.freeze();
        if !self.unfolded.remove(id) {
            self.unfolded.insert(id.to_string());
        }
        self.remeasure();
        cx.notify();
    }

    fn live_card(&self) -> Option<usize> {
        self.entries
            .iter()
            .rposition(|entry| matches!(entry, Entry::Card { running: true, .. }))
    }

    /// The running card whose item also draws what is written after it: short
    /// lines, which the next step takes in. A long reply is the answer and is
    /// written in the chat.
    fn running_card(&self) -> Option<usize> {
        let card = self.live_card()?;
        let answer = self.entries[card + 1..]
            .iter()
            .any(|entry| matches!(entry, Entry::Row(row) if is_long_text(row)));
        (!answer).then_some(card)
    }

    fn row(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(entry) = self.entries.get(at).cloned() else {
            // Also the air between the last line and the message box.
            let air = theme::get(cx).space.s3;
            let room = if self.pinned { self.view.height } else { self.room.max(air) };
            let line = self.retrying.clone().map(|label| self.retry_line(label, cx));
            return div()
                .min_h(room)
                .w_full()
                .flex()
                .flex_col()
                .children(line)
                .child(div().h(air))
                .into_any_element();
        };
        // Drawn by the running card above it.
        if matches!(entry, Entry::Row(_)) && self.running_card().is_some_and(|card| at > card) {
            return div().into_any_element();
        }
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let view_width = self.view.width;
        let column = if view_width > px(0.) {
            view_width.min(theme::COLUMN_WIDTH)
        } else {
            theme::COLUMN_WIDTH
        };
        let width = column - space.s6 * 2.0;

        if self.options.hide_reasoning && matches!(entry, Entry::Row(Row::Thinking { .. })) {
            return div().into_any_element();
        }
        let resting = if self.options.actions_visible { 1.0 } else { theme::opacity::FAINT };
        let content = match &entry {
            Entry::User { id, .. }
                if self.editing.as_ref().is_some_and(|e| e.id == *id) =>
            {
                self.editing.as_ref().map_or_else(|| Empty.into_any_element(), |e| e.view(cx))
            }
            Entry::User { id, text, pictures, .. } => {
                let tiles = (!pictures.is_empty()).then(|| self.pictures.tiles(id, pictures, cx));
                let words = (!text.is_empty())
                    .then(|| self.message_words(id, SharedString::from(text.clone()), cx));
                let text = SharedString::from(text.clone());
                let shown = tiles.is_some() || words.is_some();
                let pencil = (words.is_some() && self.edit && !self.chat.running).then(|| {
                    let (id, words) = (id.clone(), text.to_string());
                    let size = theme::get(cx).control.sm;
                    let button = aurora_ui::icon_button(
                        SharedString::from(format!("edit:{id}")),
                        Name::Pencil,
                        "Edit message",
                        size,
                        cx,
                    )
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |view, _, window, cx| view.start_editing(&id, &words, window, cx)
                    }));
                    div().debug_selector(move || format!("edit-{id}")).child(button)
                });
                let copy = words.is_some().then(|| {
                    copy_button(SharedString::from(format!("copy-user:{id}")), text, window, cx)
                });
                let actions = div()
                    .flex()
                    .items_center()
                    .gap(space.s1)
                    .children(pencil)
                    .children(copy)
                    .into_any_element();
                let id = id.clone();
                let away = self.is_question_away(&id).then(|| format!("away-{id}"));
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(space.s1)
                    .when_some(away, |this, name| this.opacity(0.0).debug_selector(move || name))
                    .children(self.user_label.clone().map(|label| {
                        div().text_role(Role::Quiet, cx).text_color(color.text_subtle).child(label)
                    }))
                    .children(shown.then(|| {
                        let band = message_band(
                            tiles.map(IntoElement::into_any_element),
                            words,
                            actions,
                            self.options.actions_visible,
                            cx,
                        )
                        .debug_selector(move || format!("user-{id}"));
                        // Without work cards, and not pinned, the message is a
                        // bubble on the right (`.agw-bubble-user`).
                        if self.options.work_cards || self.options.sticky_user {
                            band
                        } else {
                            div()
                                .flex()
                                .justify_end()
                                .child(band.w_auto().max_w(relative(BUBBLE_SHARE)))
                        }
                    }))
                    .into_any_element()
            }
            Entry::Card { .. } => self.card_element(at, width, window, cx),
            Entry::Waiting => self.waiting_bars(width, cx),
            Entry::Section {
                id,
                title,
                rows,
                newest,
                live,
                era,
            } => self.section(id, title, rows, *newest, *live, era, width, window, cx),
            Entry::Row(row) => {
                // The same place and width while its turn runs and after: the
                // card's rows stand on this edge too (`work_log/card.rs`).
                let cards = self.options.work_cards;
                let live = !cards && self.chat.running && at + 1 == self.entries.len();
                // Without cards the spine runs beside the steps, in the margin.
                let gutter = gutter(cx);
                let spine = !cards && self.options.spine;
                let elements = self.row_elements(row, None, live, width, window, cx);
                let last = self
                    .entries
                    .get(at + 1)
                    .is_none_or(|next| matches!(next, Entry::User { .. }));
                let count = elements.len();
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(space.half)
                    .children(elements.into_iter().enumerate().map(|(n, (_, element))| {
                        if spine {
                            div()
                                .ml(-gutter)
                                .child(on_spine(element, width, last && n + 1 == count, cx))
                                .into_any_element()
                        } else {
                            element
                        }
                    }))
                    .into_any_element()
            }
            Entry::Error { text } => {
                // The engine's own words, then the way to try again.
                let again = self.retry_of(at).map(|event| {
                    let button = aurora_ui::button(
                        "turn-retry",
                        "Retry",
                        aurora_ui::ButtonKind::Secondary,
                        cx,
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())));
                    div()
                        .flex()
                        .child(div().debug_selector(|| "turn-retry".into()).child(button))
                });
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(space.s2)
                    .px(space.s3)
                    .py(space.s2)
                    .rounded(radius.md)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(color.removed_line)
                    .bg(color.removed_soft)
                    .text_role(Role::Help, cx)
                    .line_height(relative(theme::LINE_BODY))
                    .child(
                        SelectableText::new("turn-error", text.clone())
                            .selection_color(color.selection),
                    )
                    .children(again)
                    .into_any_element()
            }
        };

        let footer = self.footer(at, resting, window, cx);

        // More room between turns than between the parts of a reply.
        let previous = at.checked_sub(1).map(|i| &self.entries[i]);
        let taken_from_card = matches!(previous, Some(Entry::Card { key, .. })
            if self.cards.get(key).is_some_and(|state| state.detached));
        let gap = match (previous, &entry) {
            _ if taken_from_card => space.s1h,
            (None, _) => space.s6,
            (_, Entry::User { .. }) | (Some(Entry::User { .. }), _) => space.s5,
            _ => space.s2h,
        };
        // The room the card's body had under its last line, kept for text the
        // card has just let go.
        let under_room = self.chat.running
            && at + 1 == self.entries.len()
            && self.live_card().is_some_and(|card| {
                at > card && self.running_card().is_none()
            });
        let inside = self.growing(at, &entry, width, content, footer, cx);
        div()
            .w_full()
            .flex()
            .justify_center()
            .pt(gap)
            .when(under_room, |this| this.pb(space.s3))
            .child(
                div()
                    .w_full()
                    .max_w(theme::COLUMN_WIDTH)
                    .min_w_0()
                    .px(space.s6)
                    .child(inside),
            )
            .into_any_element()
    }

    /// A row's content and footer. The reply being written opens its room line
    /// by line, so the page that follows it glides instead of stepping.
    fn growing(
        &mut self,
        at: usize,
        entry: &Entry,
        width: Pixels,
        content: AnyElement,
        footer: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let whole = div().w_full().min_w_0().child(content).children(footer);
        let Entry::Row(Row::Content { id, .. }) = entry else {
            return whole.into_any_element();
        };
        let child = whole.w(width).into_any_element();
        let still = theme::get(cx).reduce_motion;
        let written_now = self.chat.running && at + 1 == self.entries.len();
        if !written_now && !self.grows.contains_key(id) {
            return InRoom { child, room: Rc::new(RefCell::new(Whole)), width, still }.into_any_element();
        }
        let room = self.grows.entry(id.clone()).or_default().clone();
        room.borrow_mut().most = f32::from(self.view.height / 2.0);
        InRoom { child, room, width, still }.into_any_element()
    }

    /// Rows still opening are measured again in this frame.
    fn grow_on(&mut self) {
        if self.grows.values().any(|grow| grow.borrow().is_moving()) {
            let count = self.list.item_count();
            self.list.remeasure_items(count.saturating_sub(3)..count);
        }
    }
}

impl Render for TranscriptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale = window.scale_factor();
        self.ear.new_frame();
        self.write_out(window);
        self.grow_on();
        self.open_on();
        self.measure_running_card(cx);
        self.note_away();
        let t = theme::get(cx);
        let color = t.color;
        let font = t.ui_font.clone();
        let size = t.roles.get(Role::Name).size;
        // Drawn after the list, from the places its rows have in this frame.
        let view = cx.entity();
        let over = canvas(
            move |bounds, window, cx| {
                let mut over = view.update(cx, |view, cx| view.over_the_list(window, cx));
                let room = bounds.size.map(AvailableSpace::Definite);
                over.prepaint_as_root(bounds.origin, room, window, cx);
                over
            },
            |_, mut over, window, cx| over.paint(window, cx),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        // The list's real size, read where it is laid out: a card's width and
        // height follow it, whatever else in the window changes. It stands before
        // the list, so the rows are made for the size they get in this frame. Told
        // a frame later, a running card was too short for a view that had just
        // grown, and the page showed the question over it for that frame (seen on
        // film, 2027-01-02: a box under the chat that closed).
        let me = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                me.update(cx, |view, cx| {
                    if view.resized(bounds.size) {
                        view.draw_again(window, cx);
                    }
                })
                .ok();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let take = self.take_selected.clone();

        div()
            .size_full()
            // Narrow hosts: long code lines scroll inside, never push the width.
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(color.conversation)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .text_color(color.text)
            .font_family(font)
            .text_size(size)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .debug_selector(|| "chat-list".into())
                    .id("chat-list")
                    // Heard after the list has scrolled, in the same event.
                    .on_scroll(cx.listener(|this, _, _, _| this.stop_at_the_end()))
                    .child(measure)
                    .child(
                        list(
                            self.list.clone(),
                            cx.processor(|this, at, window, cx| {
                                let row = this.row(at, window, cx);
                                this.hearing(at, row, cx)
                            }),
                        )
                        .size_full(),
                    )
                    // Above the rows, so nothing in the reply is drawn over it.
                    .child(over)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .w(theme::SCROLLBAR_WIDTH)
                            .child(Scrollbar::vertical(&self.place)),
                    )
                    .context_menu(move |popup, window, cx| {
                        selected::build(popup, take.clone(), window, cx)
                    }),
            )

    }
}

/// Whether an event shows the retry worked, or that there is none to wait for.
fn brings_the_reply(event: &ChatEvent) -> bool {
    match event {
        ChatEvent::TextDelta { .. }
        | ChatEvent::ArgsDelta { .. }
        | ChatEvent::TurnFinished { .. }
        | ChatEvent::TurnFailed { .. } => true,
        // The half reply being emptied is the retry starting, not its end.
        ChatEvent::ItemUpsert { item, .. } => !matches!(
            item,
            Item::Assistant { markdown: text, .. } | Item::Thinking { text, .. } if text.is_empty()
        ),
        _ => false,
    }
}

/// Today's `retryCause` and label.
fn retry_label(attempt: u32, max_attempts: u32, reason: &str) -> String {
    let text = reason.to_lowercase();
    let server = text.match_indices("http 5").any(|(at, found)| {
        text[at + found.len()..].chars().take(2).filter(char::is_ascii_digit).count() == 2
    });
    let cause = if text.contains("credential validation failed") {
        "Anthropic isn't accepting requests right now"
    } else if text.starts_with("rate limited") {
        "Rate limited"
    } else if server {
        "The provider isn't answering"
    } else {
        "Connection lost"
    };
    let running = (attempt + 1).min(max_attempts);
    format!("{cause} \u{2014} retrying ({running} of {max_attempts})")
}

/// What a note says after its title: the first line of its text, unless that
/// only says the title again (a background job's ending does).
fn note_detail(title: &str, text: &str) -> String {
    let first = text.lines().next().unwrap_or_default().trim();
    let said = title.trim().trim_end_matches('\u{2026}').trim_end_matches("...");
    if !said.is_empty() && first.starts_with(said) {
        String::new()
    } else {
        first.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::note_detail;

    #[test]
    fn an_ending_line_says_its_words_once() {
        let words = "Finished Start-Sleep -Seconds 6 \u{00b7} exit 0";
        assert_eq!(note_detail(words, words), "");
        assert_eq!(note_detail("Finished a very long comm\u{2026}", "Finished a very long command \u{00b7} exit 0"), "");
        assert_eq!(note_detail("The reply failed", "no answer\nmore"), "no answer");
    }
}

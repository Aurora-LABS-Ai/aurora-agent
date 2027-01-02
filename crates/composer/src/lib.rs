//! The message box, as today's window has it: the words above, one row of
//! controls below. Enter sends, Shift+Enter is a new line.

mod annotate;
mod chat_words;
mod disc;
mod drafts;
mod drum;
mod edge_light;
mod elements;
mod file_pill;
mod mention;
mod menu;
mod model_picker;
mod picker;
mod plus;
mod pictures;
mod queue;
mod quota;
mod refine;
mod ring;
mod ring_face;
mod slash;
mod slash_picker;
mod suggest;
mod terminal_text;
mod typing;
mod voice;

pub use mention::OpenTerminal;
pub use model_picker::ModelPicker;
pub use ring::ContextRing;
pub use slash::Ask;
pub use disc::send_button;
pub use queue::Waiting;
pub use slash_picker::Attached;

use std::sync::Arc;

use aurora_models::Models;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use theme::stroke;
use gpui_kit::component::input::{
    Backspace, Enter, Escape, IndentInline, InlineToken, InlineTokenError, InputContent, InputEvent,
    MoveDown, MoveRight, MoveUp, Textarea, TextareaState,
};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ExternalPaths,
    deferred, div, relative, App, AppContext as _, Bounds, Context, Entity, EventEmitter, Focusable as _,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Render, px,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};

/// The words' area at rest and the most it grows to, in lines.
const MIN_ROWS: usize = 2;
const MAX_ROWS: usize = 9;

/// The message box's surface: fill, outline, corner and text, for another box
/// that must read as the same one.
pub fn box_surface(cx: &App) -> gpui_kit::Div {
    let t = theme::get(cx);
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(t.radius.composer)
        .border(stroke::HAIRLINE)
        .border_color(t.color.outline_strong)
        .bg(t.color.composer)
        .text_color(t.color.text)
        .text_role(Role::Name, cx)
}

/// What the person asked for.
pub enum ComposerEvent {
    Send(String),
    Stop,
    /// What waits for the running reply changed: [`Composer::waiting`].
    Waiting,
}

pub struct Composer {
    input: Entity<TextareaState>,
    running: bool,
    /// The box on the home screen, under the wordmark.
    home: bool,
    /// Aurora Chat is shown: its words, no project things.
    chat_surface: bool,
    /// The open chat's deep-research stamp, kept for the model list.
    deep_here: Option<bool>,
    /// Off when there is no chat to send into.
    ready: bool,
    picker: picker::Picker,
    slash: slash_picker::SlashPicker,
    tray: pictures::Tray,
    /// The drawing dialog, while a card is being marked.
    annotator: Option<annotate::Annotator>,
    queue: queue::Queue,
    drafts: drafts::Drafts,
    elements: elements::Elements,
    refine: refine::Refine,
    /// On the box's line while a prompt is refined.
    edge_light: Entity<edge_light::EdgeLight>,
    suggest: suggest::Suggest,
    typing: typing::Typing,
    terminal_text: terminal_text::TerminalText,
    /// The saved choice of where the model button sits.
    model_at_top: bool,
    /// Drawn by the window in the chat header.
    ring: Option<Entity<ContextRing>>,
    /// Where the box was drawn: a press on it keeps the `@` and `/` lists.
    box_frame: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// What the pills of the message last sent attach.
    attached: Attached,
    /// Drawn in the row once the window gives it the models.
    model: Option<Entity<ModelPicker>>,
    /// Set once the window sends turn values ([`Composer::offer_turn_values`]).
    turn_values_folder: Option<Option<std::path::PathBuf>>,
    /// The microphone and read aloud, once the box has an engine.
    voice: Option<voice::Voice>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(MIN_ROWS, MAX_ROWS)
                .submit_on_enter(true)
        });
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.refine_follows_words(cx);
                    this.save_drafts_soon(cx);
                    this.typing_changed(window, cx);
                    cx.notify();
                }
                _ => {}
            });
        // Another program, Alt+Tab, minimize: nothing is left floating.
        // Only on leaving: a window that opened without the keyboard reports
        // itself inactive once, and nothing was left then.
        let mut was = window.is_window_active();
        cx.observe_window_activation(window, move |this, window, cx| {
            let active = window.is_window_active();
            if was && !active {
                this.dismiss_floating(window, cx);
            }
            was = active;
        })
        .detach();
        // Every change, the caret's included: the picker follows the caret.
        let watch = cx.observe(&input, |this, _, cx| {
            this.refresh_picker(cx);
            this.refresh_slash(cx);
            this.typing_caret(cx);
        });
        Self {
            input,
            running: false,
            home: false,
            chat_surface: false,
            deep_here: None,
            ready: false,
            picker: picker::Picker::default(),
            slash: slash_picker::SlashPicker::default(),
            tray: pictures::Tray::default(),
            annotator: None,
            queue: queue::Queue::default(),
            drafts: drafts::Drafts::default(),
            elements: elements::Elements::default(),
            refine: refine::Refine::default(),
            edge_light: cx.new(|_| edge_light::EdgeLight::default()),
            suggest: suggest::Suggest::default(),
            typing: typing::Typing::default(),
            terminal_text: Default::default(),
            model_at_top: false,
            ring: None,
            box_frame: Default::default(),
            attached: Attached::default(),
            model: None,
            turn_values_folder: None,
            voice: None,
            _subscriptions: [subscription, watch],
        }
    }

    /// `ready`: there is a chat to send into. `running`: its reply is coming.
    pub fn set_state(&mut self, ready: bool, running: bool, cx: &mut Context<Self>) {
        self.ready = ready;
        self.running = running;
        if let Some(model) = &self.model {
            model.update(cx, |model, cx| model.set_running(running, cx));
        }
        if !running {
            self.flush_queued(cx);
        }
        cx.notify();
    }

    /// On the home screen: today's longer invitation, and the `@` and `/` lists
    /// open downward, into the room under the box.
    pub fn set_home(&mut self, home: bool, cx: &mut Context<Self>) {
        self.home = home;
        cx.notify();
    }

    /// Agent (`false`) or Plan, as the next message will be sent.
    pub fn plan(&self, cx: &App) -> bool {
        self.model.as_ref().is_some_and(|m| m.read(cx).plan())
    }

    /// `false` when it cannot change now (a reply is running, Aurora Chat).
    pub fn toggle_plan(&mut self, cx: &mut Context<Self>) -> bool {
        self.model
            .clone()
            .is_some_and(|model| model.update(cx, |model, cx| model.toggle_plan(cx)))
    }

    /// Aurora Chat: whether the chat on screen is, or the new one will be,
    /// deep research. Read when a chat's first message is sent.
    pub fn deep_research(&self, cx: &App) -> bool {
        self.model.as_ref().is_some_and(|m| m.read(cx).deep_research())
    }

    /// What the open chat was born as: `None` for one not written yet.
    pub fn set_deep_here(&mut self, here: Option<bool>, cx: &mut Context<Self>) {
        self.deep_here = here;
        if let Some(model) = &self.model {
            model.update(cx, |model, cx| model.set_deep_here(here, cx));
        }
    }

    /// The model button above the words instead of beside Send.
    pub fn set_model_at_top(&mut self, at_top: bool, cx: &mut Context<Self>) {
        self.model_at_top = at_top;
        cx.notify();
    }

    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_draft(window, cx);
        self.fill_box(text.to_string(), window, cx);
    }

    /// Put `content` in the box, the caret after it: the person goes on from
    /// the end, not the start.
    pub(crate) fn fill_box(
        &mut self,
        content: impl Into<InputContent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let content = content.into();
        let end = content.text().len();
        self.box_filled(content.text().to_string());
        self.input.update(cx, |input, cx| {
            input.set_value(content, window, cx);
            input.set_selected_range(end..end, cx);
        });
        // Only typing says that the words changed.
        self.refine_follows_words(cx);
        self.save_drafts_soon(cx);
        cx.notify();
    }

    /// Put words where the caret is, as typing would.
    pub fn type_in(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_draft(window, cx);
        self.input.update(cx, |input, cx| input.insert(words.to_string(), window, cx));
        cx.notify();
    }

    /// Put a pill where the caret is: one unit that shows `label` and stands
    /// for `text` in the message. `id` says what it refers to (`file:…`).
    pub fn insert_pill(
        &mut self,
        id: &str,
        text: &str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), InlineTokenError> {
        self.follow_draft(window, cx);
        let token = InlineToken::new(id.to_string(), text.to_string()).with_label(label.to_string());
        self.input.update(cx, |input, cx| input.replace_with_token(token, window, cx))?;
        cx.notify();
        Ok(())
    }

    /// Show the model button. Make one `Models` for the window and share it.
    pub fn set_models(
        &mut self,
        models: Arc<Models>,
        host: Arc<dyn aurora_host::Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.join_pc_voice(host.clone(), window, cx);
        let picker = cx.new(|cx| ModelPicker::new(models, host, window, cx));
        cx.subscribe_in(&picker, window, |this, _, _: &model_picker::Closed, window, cx| {
            this.focus(window, cx);
        })
        .detach();
        let back = self.input.focus_handle(cx);
        picker.update(cx, |picker, _| picker.back = Some(back));
        // The window may have named the product before there were models.
        let chat = self.chat_surface;
        picker.update(cx, |picker, cx| picker.set_chat_surface(chat, cx));
        let here = self.deep_here;
        picker.update(cx, |picker, cx| picker.set_deep_here(here, cx));
        self.model = Some(picker);
        self.give_turn_values(cx);
        cx.notify();
    }

    /// The context ring for the chat header. Call once, after
    /// [`Composer::set_models`]; `None` before that. It follows `set_chat`.
    pub fn context_ring(
        &mut self,
        models: Arc<Models>,
        host: Arc<dyn aurora_host::Host>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ContextRing>> {
        let picker = self.model.clone()?;
        let chat = self.queue.chat.clone();
        let ring = cx.new(|cx| {
            let mut ring = ContextRing::new(host, models, picker, cx);
            ring.set_chat(chat, cx);
            ring
        });
        self.ring = Some(ring.clone());
        Some(ring)
    }

    /// The chat on screen, the model saved on it, and its saved mode
    /// (`Some(true)` is Plan).
    pub fn set_chat(
        &mut self,
        chat: Option<String>,
        pinned: Option<String>,
        plan: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if let Some(ring) = &self.ring {
            ring.update(cx, |ring, cx| ring.set_chat(chat.clone(), cx));
        }
        if self.queue.chat != chat {
            self.voice_chat(chat.clone());
            self.cancel_refine(cx);
            // Marks on one chat's picture do not follow into another.
            self.annotator = None;
            if self.list_open() {
                self.dismiss(cx);
            }
            self.queue.chat = chat.clone();
            self.queue.error = None;
            self.refresh_queued(cx);
            self.read_refine(cx);
        }
        if let Some(model) = &self.model {
            model.update(cx, |model, cx| model.set_chat(chat, pinned, plan, cx));
        }
    }

    /// Read providers and models again (after they were changed elsewhere
    /// than through the shared `Models`).
    pub fn reload_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(model) = &self.model {
            model.update(cx, |model, cx| model.reload(cx));
        }
        // Voice input and read aloud may have been changed there too.
        self.read_voice(window, cx, false);
    }

    /// Aurora Chat: the shortlist and picture models, no Agent / Plan.
    pub fn set_chat_surface(&mut self, chat_surface: bool, cx: &mut Context<Self>) {
        self.chat_surface = chat_surface;
        if let Some(model) = &self.model {
            model.update(cx, |model, cx| model.set_chat_surface(chat_surface, cx));
        }
        cx.notify();
    }

    /// The window sends [`Composer::turn_values`] with every turn: show the
    /// reasoning list and the Fast switch, their choices kept in `folder`.
    pub fn offer_turn_values(&mut self, folder: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.turn_values_folder = Some(folder);
        self.give_turn_values(cx);
    }

    fn give_turn_values(&mut self, cx: &mut Context<Self>) {
        if let (Some(model), Some(folder)) = (&self.model, self.turn_values_folder.clone()) {
            model.update(cx, |model, cx| model.offer_turn_values(folder, cx));
        }
    }

    /// The `values` of the next turn on the picked model (`EngineTurn.values`);
    /// `None` when nothing was chosen here.
    pub fn turn_values(&self, cx: &App) -> Option<serde_json::Value> {
        self.model.as_ref()?.read(cx).turn_values()
    }

    pub fn open_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(model) = &self.model {
            model.update(cx, |model, cx| model.open(window, cx));
        }
    }

    /// For pictures: a provider's page, or the reasoning list of the first
    /// row, once the models have loaded.
    #[doc(hidden)]
    pub fn show_models(&mut self, provider: &str, fly: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(model) = self.model.clone() else { return };
        let provider = provider.to_string();
        let wait = cx.background_executor().timer(theme::motion::SHIMMER / 8);
        cx.spawn_in(window, async move |_, cx| {
            wait.await;
            // Fails only once the window is gone.
            let _ = model.update_in(cx, |model, window, cx| model.preview(&provider, fly, window, cx));
        })
        .detach();
    }

    /// The model button has nothing picked. Without a button there is nothing
    /// to say.
    fn no_model(&self, cx: &App) -> bool {
        self.model
            .as_ref()
            .is_some_and(|model| model.read(cx).selection().is_empty())
    }

    /// What to hand `send` as the model: empty while nothing is picked, and then
    /// nothing is sent (the box says why).
    pub fn model(&self, cx: &App) -> String {
        self.model.as_ref().map(|m| m.read(cx).selection()).unwrap_or_default()
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.input.focus_handle(cx);
        window.focus(&handle, cx);
    }

    /// Close whatever of the box's is floating: the model list, the `@` and `/`
    /// lists, the microphone question and the context card. For the window to
    /// call on a page change, and when the browser's page is pressed.
    pub fn dismiss_floating(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_open() {
            self.dismiss(cx);
        }
        self.refuse_mic(window, cx);
        if let Some(model) = &self.model {
            model.update(cx, |model, cx| model.dismiss(window, cx));
        }
        if let Some(ring) = &self.ring {
            ring.update(cx, |ring, cx| ring.leave(cx));
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Never send one chat's words into another.
        self.follow_draft(window, cx);
        if self.running {
            self.queue_message(window, cx);
            return;
        }
        let pictures = !self.tray.staged.is_empty();
        if !self.ready || !(self.has_words(cx) || pictures) {
            return;
        }
        // The window says why on its own line above the box; a second one here
        // was drawn over it.
        if self.no_model(cx) {
            return;
        }

        // The model may have changed since the pictures were added.
        if pictures && !self.sees_pictures(cx) {
            self.warn(pictures::NO_VISION, cx);
            return;
        }
        self.attached = self.collect_attached(cx);
        let typed = self.input.read(cx).content();
        self.remember_sent(typed, self.tray.staged.clone());
        self.spend_suggestions();
        self.attached.pictures =
            self.tray.staged.drain(..).map(|image| image.bytes.clone()).collect();
        let text = self.words_with_folders(cx);
        self.set_text("", window, cx);
        // Now, not after a pause: a program closed right after sending would
        // bring the message back as something not sent yet.
        self.save_drafts(cx);
        cx.emit(ComposerEvent::Send(text));
    }

    /// The words as sent: with the note about folder pills.
    fn words_with_folders(&self, cx: &App) -> String {
        let state = self.input.read(cx);
        let folders: Vec<String> = state
            .tokens()
            .iter()
            .filter_map(|t| t.token().id().strip_prefix("dir:").map(str::to_string))
            .collect();
        let words = self.with_terminal_text(self.words_with_element_numbers(cx));
        with_folder_note(words.trim().to_string(), &folders)
    }

    /// The person has something in the box: words, pills, or a picture waiting.
    /// Not [`Self::attached`], which is what went with the last message: asked
    /// there, a chat was never woken again once a picture had been sent (Alvan's
    /// build that ended without a word, 2026-12-30).
    pub fn is_writing(&self, cx: &App) -> bool {
        !self.input.read(cx).value().trim().is_empty() || !self.tray.staged.is_empty()
    }

    /// Words or a file pill. `/` pills alone say nothing to answer.
    fn has_words(&self, cx: &App) -> bool {
        let state = self.input.read(cx);
        let mut rest = state.value().to_string();
        let mut commands: Vec<_> = state
            .tokens()
            .iter()
            .filter(|t| t.token().id().starts_with("cmd:"))
            .map(|t| t.range())
            .collect();
        commands.sort_by_key(|range| range.start);
        for range in commands.into_iter().rev() {
            rest.replace_range(range, "");
        }
        !rest.trim().is_empty()
    }

    /// Keys the open list takes before the text does.
    fn take_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(key, Key::Close) && !self.list_open() && self.refuse_mic(window, cx) {
            cx.stop_propagation();
            return;
        }
        if !self.list_open() {
            return;
        }
        match key {
            Key::Up => self.step(false, cx),
            Key::Down => self.step(true, cx),
            Key::Pick if self.row_count() > 0 => {
                let row =
                    if self.slash.open() { self.slash.selected } else { self.picker.selected };
                self.pick_row(row, window, cx);
            }
            // Nothing matched: Enter and Tab keep their usual meaning.
            Key::Pick => return,
            Key::Close => self.dismiss(cx),
        }
        cx.stop_propagation();
    }
}

#[derive(Clone, Copy)]
enum Key {
    Up,
    Down,
    Pick,
    Close,
}

/// A folder is a different ask from a file: say so once, as today's window does.
fn with_folder_note(text: String, folders: &[String]) -> String {
    let (word, them) = match folders.len() {
        0 => return text,
        1 => ("Folder", "it"),
        _ => ("Folders", "them"),
    };
    format!("{text}\n\n({word} the user pointed to: {} — look inside {them}.)", folders.join(", "))
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_draft(window, cx);
        let t = theme::get(cx);
        let color = t.color;
        let value = self.input.read(cx).value();
        let empty = value.is_empty();
        let something = self.has_words(cx) || !self.tray.staged.is_empty();
        let no_model = self.no_model(cx);
        let can_send = self.ready && something && !no_model;

        let (space, radius) = (t.space, t.radius);
        // The field adds this much of its own at its smallest size. It is the
        // Kit's, so it does not follow the spacing setting.
        let field = Size::XSmall.input_px();
        let at_home = self.home.then(|| {
            if self.chat_surface {
                "Ask anything"
            } else {
                "Describe a task — type @ for files, / for skills and rules"
            }
        });
        let placeholder = match (self.slash.enabled(), self.picker.has_project()) {
            (true, true) => "Message Aurora — / for skills, @ for files",
            (true, false) => "Message Aurora — / for skills",
            (false, true) => "Message Aurora — @ for files",
            (false, false) => "Message Aurora",
        };
        let placeholder = at_home.unwrap_or(placeholder);
        let (strong, changing) = self.refine.words(t.reduce_motion);
        if changing {
            window.request_animation_frame();
        }
        let editor = div()
            .relative()
            .opacity(strong)
            // Words 14 from the top and 16 from the sides.
            .pt(space.s3 + space.half)
            .pb(space.s2)
            .px(space.s4 - field)
            .when(empty, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(space.s3 + space.half)
                        .left(space.s4)
                        .right(space.s3)
                        .truncate()
                        .line_height(relative(theme::LINE_WINDOW))
                        .text_color(color.text_subtle)
                        .child(placeholder),
                )
            })
            .child(
                Textarea::new(&self.input)
                    .appearance(false)
                    .with_size(Size::XSmall)
                    .aria_label("Message Aurora")
                    .token({
                        let composer = cx.entity().downgrade();
                        move |context, _, cx| {
                            let id = context.token().id();
                            if let Some((path, folder)) = file_pill::path_of(id) {
                                return file_pill::render(context, file_pill::icon(path, folder), cx).into_any_element();
                            }
                            let (element, terminal) = composer.upgrade().map_or((None, None), |c| {
                                let c = c.read(cx);
                                (c.element_tooltip(id), c.terminal_tooltip(id))
                            });
                            let name = match slash::parse_token_id(id) {
                                Some((kind, _)) => slash_picker::icon(kind),
                                None if id.starts_with("el:") => ui::Name::BrowserClick,
                                None if id.starts_with("term:") => ui::Name::Terminal,
                                None => ui::Name::FileRead,
                            };
                            let icon = ui::icon(name).size(theme::icon::SM).into_any_element();
                            let title = context.token().label().clone();
                            file_pill::render(context, icon, cx)
                                .id(gpui_kit::SharedString::from(id.to_string()))
                                .when_some(element, |this, facts| this.tooltip(ui::element_tooltip(title, facts)))
                                .when_some(terminal, |this, words| this.tooltip(ui::tooltip(words)))
                                .into_any_element()
                        }
                    })
                    .text_role(Role::Name, cx)
                    .line_height(relative(theme::LINE_WINDOW)),
            )
            // Typing help's grey words, over the box at the caret.
            .children(
                self.ghost_layer(cx)
                    .map(|ghost| div().absolute().top_0().left_0().size_full().text_role(Role::Name, cx).child(ghost)),
            );

        // While a reply runs, anything in the box turns Stop into Send.
        let queueing = self.queue.enabled() && (self.has_words(cx) || !self.tray.staged.is_empty());
        let button = if self.running && !queueing {
            disc::stop(cx)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.voice_stopped_turn(window, cx);
                    this.replies_stopped();
                    cx.emit(ComposerEvent::Stop);
                }))
        } else {
            disc::send(can_send || queueing, cx)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
        };
        let plus = self.plus_button(cx);
        let at_top = self.model_at_top;
        let band = self.model.clone().filter(|_| at_top).map(|model| {
            div()
                .debug_selector(|| "model-band".into())
                .flex()
                .px(space.s2)
                .pt(space.s1h)
                .child(model)
        });
        let row = div()
            .flex()
            .items_center()
            .children(plus)
            .child(div().flex_1())
            .gap(space.s1h)
            .px(space.s2)
            .pb(space.s1h)
            .children(self.model.clone().filter(|_| !at_top))
            .children(self.refine_button(cx))
            .children(self.speaker_button(cx))
            .children(self.mic_button(cx))
            .child(button);

        // The list opens to the side of the box with more room and is never
        // taller than that room. Before the box was drawn: where it always was.
        let drawn = self.box_frame.get();
        let (above, below) = (drawn.top(), window.viewport_size().height - drawn.bottom());
        let downward = if drawn.size.height > px(0.) { below > above } else { self.home };
        let spare = theme::get(cx).space.s6 * 2.;
        let tallest = if drawn.size.height > px(0.) {
            (if downward { below } else { above } - spare).max(spare).min(theme::BLOCK_MAX_HEIGHT)
        } else {
            theme::BLOCK_MAX_HEIGHT
        };
        let list = if self.slash.open() {
            let none = format!("Nothing matches “{}”.", self.slash.query().unwrap_or_default());
            let (sections, selected) = (self.slash.sections(), self.slash.selected);
            let scroll = self.slash.scroll.clone();
            Some(menu::render(sections, selected, none, &scroll, tallest, cx).into_any_element())
        } else if self.picker.open() {
            let query = self.picker.query().unwrap_or_default();
            let none = format!("No file or folder matches “{}”.", query.trim());
            let (sections, selected) = (self.picker.sections(), self.picker.selected);
            let scroll = self.picker.scroll.clone();
            Some(menu::render(sections, selected, none, &scroll, tallest, cx).into_any_element())
        } else {
            None
        };
        // A problem of the box's own, else what the microphone or read aloud say.
        let problem = self
            .problem()
            .map(|words| (words, true))
            .or_else(|| self.voice_line());

        let surface = box_surface(cx)
            .id("composer")
            .debug_selector(|| "composer-box".into())
            .cursor_text()
            .relative()
            .children(self.voice_curtain(cx))
            // A press anywhere in the box puts the caret back in the words.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus(window, cx)),
            )
            .children(band)
            .children(self.picture_cards(cx))
            .child(editor)
            .child(row)
            .drag_over::<ui::DragPaths>(move |style, _, _, _| style.border_color(color.accent))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(color.accent))
            .on_drop(cx.listener(Self::drop_rows))
            .on_drop(cx.listener(Self::drop_paths));

        div()
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .max_w(theme::COLUMN_WIDTH)
            .capture_action(cx.listener(Self::paste_pictures))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| this.take_key(Key::Up, window, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| this.take_key(Key::Down, window, cx)))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| this.take_key(Key::Pick, window, cx)))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.take_words(window, cx) {
                    cx.stop_propagation();
                } else {
                    this.take_key(Key::Pick, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if !this.list_open() && this.drop_words(cx) {
                    cx.stop_propagation();
                } else {
                    this.take_key(Key::Close, window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, window, cx| {
                if this.take_words(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Backspace, window, cx| {
                if this.undo_fix(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .when_some(list, |this, list| {
                let weak = cx.weak_entity();
                // Drawn after everything else, so it lies over the transcript.
                this.child(deferred(
                    ui::floating("composer-menu", move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.dismiss(cx));
                    })
                    .absolute()
                    .left_0()
                    .right_0()
                    .map(|at| match downward {
                        true => at.top(relative(1.)).pt(space.s1h),
                        false => at.bottom(relative(1.)).pb(space.s1h),
                    })
                    .child(list),
                ))
            })
            .children(self.drum(cx))
            .children(self.annotator_layer(window, cx))
            .children(self.mic_question(cx))
            .child({
                let frame = self.box_frame.clone();
                ui::floating_part(
                    "composer-menu",
                    div()
                        .relative()
                        .on_children_prepainted(move |bounds, _, _| {
                            if let Some(at) = bounds.first() {
                                frame.set(*at);
                            }
                        })
                        .child(surface)
                        // After the box, whose own line is drawn last of it.
                        .child(div().absolute().inset_0().child(self.edge_light.clone())),
                )
            })
            // Floats over the end of the chat, so the box does not move when a
            // warning comes and goes.
            .when_some(problem, |this, (problem, soft)| {
                this.child(deferred(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(relative(1.))
                        .flex()
                        .pb(space.s1)
                        .child(
                            div()
                                .debug_selector(|| "composer-problem".into())
                                .max_w_full()
                                .px(space.s3)
                                .py(space.s1)
                                .rounded(radius.md)
                                .border(stroke::HAIRLINE)
                                .border_color(color.outline)
                                .bg(color.popover)
                                .text_role(Role::Help, cx)
                                .text_color(if soft { color.warning } else { color.removed })
                                .child(problem),
                        ),
                ))
            })
    }
}

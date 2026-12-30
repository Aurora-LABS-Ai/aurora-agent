//! What is waiting on the person: the approval bar (`ApprovalBar.tsx`) and the
//! `ask_question` card (`QuestionPrompt.tsx`). It goes directly above the
//! message box.
//!
//! The window hands it the engine's prompt events and carries its answers
//! back; this package knows no engine. Nothing is ever allowed by itself.

mod approval;
mod compact;
mod questions;
mod words;

use aurora_chat_model::{Prompt, PromptEvent, QuestionAnswer};
use aurora_theme as theme;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use crate::TranscriptView;

/// What the person decided. The window sends it to the engine.
#[derive(Clone, Debug, PartialEq)]
pub enum PromptAnswer {
    /// Allow this one call.
    Approve { tool_use_id: String },
    /// Allow it, and set this tool to run without asking from now on. Only
    /// offered after [`PromptDock::offer_always`].
    AlwaysApprove { tool_use_id: String, tool_name: String },
    Reject { tool_use_id: String },
    /// `None` is Skip.
    Questions { tool_use_id: String, answers: Option<Vec<QuestionAnswer>> },
}

/// One question's answer as it is being written.
#[derive(Default)]
struct Draft {
    selected: Vec<String>,
    /// Made when the card is first drawn, which is when there is a window.
    words: Option<Entity<TextareaState>>,
}

/// The card's own state, kept with its prompt so a change of chat loses nothing.
#[derive(Default)]
struct Form {
    drafts: Vec<Draft>,
    scroll: ScrollHandle,
    collapsed: bool,
}

struct Waiting {
    chat_id: String,
    prompt: Prompt,
    /// The answer is on its way; the card waits for the engine to close it.
    sent: bool,
    error: Option<SharedString>,
    form: Form,
}

impl Waiting {
    fn id(&self) -> &str {
        match &self.prompt {
            Prompt::Approval { tool_use_id, .. } | Prompt::Questions { tool_use_id, .. } => tool_use_id,
        }
    }

    fn is_approval(&self) -> bool {
        matches!(self.prompt, Prompt::Approval { .. })
    }
}

pub struct PromptDock {
    waiting: Vec<Waiting>,
    /// An answered approval still on its way out.
    leaving: Option<Waiting>,
    chat: Option<String>,
    /// Where a call's own tool name is read from.
    transcript: Option<Entity<TranscriptView>>,
    always: bool,
    /// Drawn for a small window ([`Self::set_compact`]).
    compact: bool,
    approval_focus: FocusHandle,
    question_focus: FocusHandle,
    /// The prompt the keyboard was last given to.
    focused: Option<String>,
    subscriptions: Vec<(String, Subscription)>,
}

impl EventEmitter<PromptAnswer> for PromptDock {}

impl PromptDock {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            waiting: Vec::new(),
            leaving: None,
            chat: None,
            transcript: None,
            always: false,
            compact: false,
            approval_focus: cx.focus_handle(),
            question_focus: cx.focus_handle(),
            focused: None,
            subscriptions: Vec::new(),
        }
    }

    /// The transcript of the open chat, so an approval can name the tool.
    pub fn follow(&mut self, transcript: Entity<TranscriptView>) {
        self.transcript = Some(transcript);
    }

    /// Show "Always" on approvals. Only for a window that saves it.
    pub fn offer_always(&mut self, offer: bool) {
        self.always = offer;
    }

    /// For a small window with a title of its own: no card and no head, and
    /// Enter sends the answer. A question is not skipped by Escape there,
    /// because nothing on the screen says so.
    pub fn set_compact(&mut self) {
        self.compact = true;
    }

    /// What waits now, for a second dock made after it was asked.
    pub fn open_prompts(&self) -> Vec<PromptEvent> {
        self.waiting
            .iter()
            .filter(|item| !item.sent)
            .map(|item| PromptEvent::Open { chat_id: item.chat_id.clone(), prompt: item.prompt.clone() })
            .collect()
    }

    /// The open chat. Prompts of other chats wait, unshown.
    pub fn set_chat(&mut self, chat_id: Option<&str>, cx: &mut Context<Self>) {
        if self.chat.as_deref() != chat_id {
            self.chat = chat_id.map(str::to_string);
            self.focused = None;
            cx.notify();
        }
    }

    pub fn apply(&mut self, event: &PromptEvent, cx: &mut Context<Self>) {
        match event {
            PromptEvent::Open { chat_id, prompt } => {
                let item = Waiting {
                    chat_id: chat_id.clone(),
                    prompt: prompt.clone(),
                    sent: false,
                    error: None,
                    form: Form {
                        drafts: match prompt {
                            Prompt::Questions { questions, .. } => {
                                questions.iter().map(|_| Draft::default()).collect()
                            }
                            Prompt::Approval { .. } => Vec::new(),
                        },
                        collapsed: false,
                        scroll: ScrollHandle::new(),
                    },
                };
                self.remove(item.id().to_string().as_str());
                self.waiting.push(item);
            }
            PromptEvent::Closed { tool_use_id, .. } => {
                // The bar on screen tucks away behind the message box.
                let shown = self.front(true).is_some_and(|item| item.id() == tool_use_id.as_str());
                if shown && !theme::get(cx).reduce_motion {
                    let at = self.waiting.iter().position(|item| item.id() == tool_use_id.as_str());
                    self.leaving = at.map(|at| {
                        let mut item = self.waiting.remove(at);
                        item.sent = true;
                        item
                    });
                    cx.spawn(async move |dock, cx| {
                        cx.background_executor().timer(theme::motion::GLIDE).await;
                        dock.update(cx, |dock, cx| {
                            dock.leaving = None;
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                }
                self.remove(tool_use_id);
            }
        }
        cx.notify();
    }

    /// The engine would not take an answer: say why and let them try again.
    pub fn failed(&mut self, tool_use_id: &str, reason: impl Into<SharedString>, cx: &mut Context<Self>) {
        if let Some(item) = self.find_mut(tool_use_id) {
            item.sent = false;
            item.error = Some(reason.into());
            cx.notify();
        }
    }

    /// Whether the open chat has something waiting.
    pub fn is_waiting(&self) -> bool {
        self.front(true).is_some() || self.front(false).is_some()
    }

    /// Escape pressed outside the dock: refuse the approval, else skip the
    /// question. `false` when nothing is waiting.
    pub fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(id) = self.front(true).map(|item| item.id().to_string()) {
            self.reject(&id, cx);
        } else if let Some(id) = self.front(false).map(|item| item.id().to_string()) {
            self.skip(&id, cx);
        } else {
            return false;
        }
        true
    }

    fn remove(&mut self, tool_use_id: &str) {
        self.waiting.retain(|item| item.id() != tool_use_id);
        self.subscriptions.retain(|(id, _)| id != tool_use_id);
        if self.focused.as_deref() == Some(tool_use_id) {
            self.focused = None;
        }
    }

    /// The oldest of a kind for the open chat.
    fn front(&self, approval: bool) -> Option<&Waiting> {
        self.waiting.iter().find(|item| {
            Some(item.chat_id.as_str()) == self.chat.as_deref() && item.is_approval() == approval
        })
    }

    fn find_mut(&mut self, tool_use_id: &str) -> Option<&mut Waiting> {
        self.waiting.iter_mut().find(|item| item.id() == tool_use_id)
    }

    fn answer(&mut self, tool_use_id: &str, answer: PromptAnswer, cx: &mut Context<Self>) {
        let Some(item) = self.find_mut(tool_use_id) else { return };
        if item.sent {
            return;
        }
        item.sent = true;
        item.error = None;
        cx.emit(answer);
        cx.notify();
    }

    fn approve(&mut self, id: &str, cx: &mut Context<Self>) {
        self.answer(id, PromptAnswer::Approve { tool_use_id: id.to_string() }, cx);
    }

    fn reject(&mut self, id: &str, cx: &mut Context<Self>) {
        self.answer(id, PromptAnswer::Reject { tool_use_id: id.to_string() }, cx);
    }

    fn skip(&mut self, id: &str, cx: &mut Context<Self>) {
        let answer = PromptAnswer::Questions { tool_use_id: id.to_string(), answers: None };
        self.answer(id, answer, cx);
    }

    /// Something is ticked or typed.
    fn answered(&self, id: &str, cx: &App) -> bool {
        self.waiting
            .iter()
            .find(|item| item.id() == id)
            .is_some_and(|item| item.form.drafts.iter().any(|d| !d.selected.is_empty() || !d.text(cx).is_empty()))
    }

    /// Send what is ticked and typed; an untouched question is left out.
    fn carry_on(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(item) = self.waiting.iter().find(|item| item.id() == id) else { return };
        let Prompt::Questions { questions, .. } = &item.prompt else { return };
        let answers = questions
            .iter()
            .zip(&item.form.drafts)
            .filter_map(|(question, draft)| {
                let text = draft.text(cx);
                (!draft.selected.is_empty() || !text.is_empty()).then(|| QuestionAnswer {
                    question_id: question.id.clone(),
                    selected: draft.selected.clone(),
                    text,
                })
            })
            .collect();
        let answer = PromptAnswer::Questions { tool_use_id: id.to_string(), answers: Some(answers) };
        self.answer(id, answer, cx);
    }

    /// Tick or untick. A question that takes one answer lets the old one go,
    /// and ticking the chosen one again clears it.
    fn pick(&mut self, id: &str, at: usize, option: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.find_mut(id) else { return };
        let Prompt::Questions { questions, .. } = &item.prompt else { return };
        let multiple = questions.get(at).is_some_and(|q| q.allow_multiple);
        let Some(draft) = item.form.drafts.get_mut(at) else { return };
        let had = draft.selected.iter().any(|chosen| chosen == option);
        if had {
            draft.selected.retain(|chosen| chosen != option);
        } else {
            if !multiple {
                draft.selected.clear();
            }
            draft.selected.push(option.to_string());
        }
        let hint = questions::placeholder(!draft.selected.is_empty());
        if let Some(words) = draft.words.clone() {
            words.update(cx, |state, cx| state.set_placeholder(hint, window, cx));
        }
        cx.notify();
    }

    /// Put the open chat's question card in a state, for the example's pictures.
    #[doc(hidden)]
    pub fn fill_for_picture(
        &mut self,
        ticks: &[(usize, &str)],
        note: (usize, &str),
        folded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.front(false).map(|item| item.id().to_string()) else { return };
        self.make_fields(&id, window, cx);
        for (at, option) in ticks {
            self.pick(&id, *at, option, window, cx);
        }
        let words = self.find_mut(&id).and_then(|item| item.form.drafts.get(note.0)?.words.clone());
        if let Some(words) = words.filter(|_| !note.1.is_empty()) {
            words.update(cx, |state, cx| state.set_value(note.1.to_string(), window, cx));
        }
        if folded {
            self.fold(&id, cx);
        }
    }

    /// Press the open chat's approval, as its button would.
    #[doc(hidden)]
    pub fn press_for_picture(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.front(true).map(|item| item.id().to_string()) {
            self.approve(&id, cx);
        }
    }

    fn fold(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(item) = self.find_mut(id) {
            item.form.collapsed = !item.form.collapsed;
            cx.notify();
        }
    }

    /// The text boxes of the card on screen, made the first time it is drawn.
    fn make_fields(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let compact = self.compact;
        let Some(item) = self.waiting.iter_mut().find(|item| item.id() == id) else { return };
        for draft in item.form.drafts.iter_mut().filter(|draft| draft.words.is_none()) {
            let hint = questions::placeholder(!draft.selected.is_empty());
            let words = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, if compact { 4 } else { 6 })
                    .submit_on_enter(compact)
                    .placeholder(hint)
            });
            let prompt = id.to_string();
            let subscription = cx.subscribe(&words, move |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { shift: false, .. } if compact => {
                    if this.answered(&prompt, cx) {
                        this.carry_on(&prompt, cx);
                    }
                }
                InputEvent::PressEnter { secondary: true, .. } => this.carry_on(&prompt, cx),
                // The count in the head follows what is typed.
                InputEvent::Change => cx.notify(),
                _ => {}
            });
            self.subscriptions.push((id.to_string(), subscription));
            draft.words = Some(words);
        }
    }
}

impl Draft {
    fn text(&self, cx: &App) -> String {
        self.words
            .as_ref()
            .map(|words| words.read(cx).value().trim().to_string())
            .unwrap_or_default()
    }
}

impl Render for PromptDock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let approval = self.front(true).map(|item| item.id().to_string());
        let question = self.front(false).map(|item| item.id().to_string());
        if let Some(id) = &question {
            self.make_fields(id, window, cx);
        }
        // A new prompt takes the keyboard, so Escape and Enter work at once.
        let front = approval.clone().or_else(|| question.clone());
        if front.is_some() && front != self.focused {
            let handle = if approval.is_some() {
                &self.approval_focus
            } else {
                &self.question_focus
            };
            window.focus(handle, cx);
        }
        self.focused = front;
        if self.compact {
            return self.compact_card(approval, question, cx);
        }

        let t = theme::get(cx);
        let mut dock = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .font_family(t.ui_font.clone())
            .text_color(t.color.text);
        // The bar glides open, and shut again once answered.
        let motion = || Animation::new(theme::motion::GLIDE).with_easing(|t| theme::motion::ENTER.at(t));
        let still = t.reduce_motion;
        let gone = self
            .leaving
            .as_ref()
            .filter(|item| Some(item.chat_id.as_str()) == self.chat.as_deref())
            .map(|item| item.id().to_string());
        if let Some(bar) = gone.clone().and_then(|id| self.approval(&id, cx)) {
            let id = gone.unwrap_or_default();
            dock = dock.child(
                div().w_full().flex().justify_center().overflow_hidden().child(bar).with_animation(
                    SharedString::from(format!("approval-out:{id}")),
                    motion(),
                    |this, t| this.max_h(theme::APPROVAL_HEIGHT * (1.0 - t)).opacity(1.0 - t),
                ),
            );
        }
        if let Some(id) = approval {
            if let Some(bar) = self.approval(&id, cx) {
                let holder = div().w_full().flex().justify_center().overflow_hidden().child(bar);
                dock = dock.child(if still {
                    holder.into_any_element()
                } else {
                    holder
                        .with_animation(
                            SharedString::from(format!("approval-in:{id}")),
                            motion(),
                            |this, t| this.max_h(theme::APPROVAL_HEIGHT * t).opacity(t),
                        )
                        .into_any_element()
                });
            }
        }
        if let Some(id) = question {
            dock = dock.children(self.questions(&id, cx));
        }
        dock
    }
}

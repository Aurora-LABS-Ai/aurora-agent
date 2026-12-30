//! The model button in the message box's row, and what it opens: today's
//! three-part picker. The state and every rule about models are
//! `aurora-models`'; this holds what is open and answers the keys.

mod deep;
mod listing;
mod own;
mod view;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_host::Host;
use aurora_models::picker::PickerModel;
use aurora_models::reasoning::{self, Choice};
use aurora_models::Models;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable as _, Pixels,
    Point, ScrollHandle, Subscription, Task, Window,
};
use serde_json::json;

use listing::{Ask, Line, Listing, View};

/// The list was closed from the keyboard or by a pick: the message box takes
/// the keys back.
pub struct Closed;

/// The reasoning list beside the menu.
pub(crate) struct Fly {
    /// The row it belongs to, and that row's model.
    row: usize,
    model: String,
    /// The line the arrows are on; the Fast switch is one past the choices.
    index: usize,
}

pub struct ModelPicker {
    models: Arc<Models>,
    host: Arc<dyn Host>,
    /// The open chat and the model its record holds.
    chat: Option<String>,
    pinned: Option<String>,
    /// Aurora Chat: a shortlist, picture models, no Agent / Plan.
    chat_surface: bool,
    plan: bool,
    /// Deep research: the saved choice for a new chat, and what the open chat
    /// was born as (`deep.rs`).
    deep_next: bool,
    deep_here: Option<bool>,
    /// A reply is running: the mode cannot change under it.
    pub(crate) running: bool,
    /// Where the All list stood before a provider's page was opened from it.
    all_scroll: Point<Pixels>,
    search: Entity<ui::InputState>,
    open: bool,
    view: View,
    pictures: bool,
    /// The row the arrows or the pointer are on.
    selected: usize,
    fly: Option<Fly>,
    /// Opens the reasoning list after the pointer has rested.
    rest: Option<Task<()>>,
    scroll: ScrollHandle,
    /// Where the menu was drawn, to put the reasoning list beside its row.
    frame: Rc<Cell<Bounds<Pixels>>>,
    /// Where the reasoning list and the button were drawn: a press on either
    /// is not a press outside.
    fly_frame: Rc<Cell<Bounds<Pixels>>>,
    button_frame: Rc<Cell<Bounds<Pixels>>>,
    /// Where the keyboard goes when a press outside closes the list and takes
    /// nothing for itself: the message box.
    pub(crate) back: Option<FocusHandle>,
    /// A read or a write the engine refused, in its words.
    problem: Option<String>,
    /// Reasoning, thinking and Fast, once the window sends them with a turn.
    /// Until then their controls would do nothing, so there are none.
    own: Option<own::Own>,
    _subscription: Subscription,
}

impl EventEmitter<Closed> for ModelPicker {}

impl ModelPicker {
    pub fn new(
        models: Arc<Models>,
        host: Arc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search models"));
        let subscription =
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                ui::InputEvent::Change => {
                    this.selected = 0;
                    this.fly = None;
                    this.scroll.scroll_to_item(0);
                    cx.notify();
                }
                ui::InputEvent::PressEnter { .. } => this.enter(window, cx),
                _ => {}
            });
        let changes = models.subscribe();
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Another program, Alt+Tab, minimize.
        let mut was = window.is_window_active();
        cx.observe_window_activation(window, move |this, window, cx| {
            let active = window.is_window_active();
            if was && !active {
                this.dismiss(window, cx);
            }
            was = active;
        })
        .detach();
        let this = Self {
            fly_frame: Rc::default(),
            button_frame: Rc::default(),
            back: None,
            models,
            host,
            chat: None,
            pinned: None,
            chat_surface: false,
            plan: false,
            deep_next: false,
            deep_here: None,
            running: false,
            all_scroll: Point::default(),
            search,
            open: false,
            view: View::Frequent,
            pictures: false,
            selected: 0,
            fly: None,
            rest: None,
            scroll: ScrollHandle::new(),
            frame: Rc::default(),
            problem: None,
            own: None,
            _subscription: subscription,
        };
        this.write(cx, |models| async move { models.load().await });
        this.read_mode(cx);
        this
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.write(cx, |models| async move { models.load().await });
    }

    fn read_mode(&self, cx: &mut Context<Self>) {
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let settings = host.call("get_app_settings", json!({})).await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                match settings {
                    Ok(settings) => {
                        this.plan = settings["agentExecutionMode"] == "plan";
                        this.deep_next = settings[deep::SETTING].as_bool().unwrap_or(false);
                    }
                    Err(error) => this.problem = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The chat on screen, its saved model, and its saved Agent or Plan.
    pub fn set_chat(
        &mut self,
        chat: Option<String>,
        pinned: Option<String>,
        plan: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        self.chat = chat;
        self.pinned = pinned;
        self.plan = plan.unwrap_or(self.plan);
        self.open = false;
        self.fly = None;
        self.rest = None;
        cx.notify();
    }

    /// Whether the chosen model reads pictures. A model the list does not
    /// know is not said no to.
    pub(crate) fn sees_pictures(&self) -> bool {
        let pick = self.selection();
        let chat = self.chat_surface;
        self.models.read(|s| {
            s.picker_models(chat).iter().find(|row| row.selection() == pick).is_none_or(|row| row.vision)
        })
    }

    pub(crate) fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        if self.running != running {
            self.running = running;
            cx.notify();
        }
    }

    /// Whether a model that makes pictures is set up.
    pub(crate) fn can_make_pictures(&self) -> bool {
        self.models.read(|s| s.picker_models(true).iter().any(|r| r.image))
    }

    pub fn set_chat_surface(&mut self, chat_surface: bool, cx: &mut Context<Self>) {
        self.chat_surface = chat_surface;
        self.pictures = false;
        cx.notify();
    }

    /// What the next message is sent with. Empty while nothing is picked: the
    /// button says "Select model", and nothing may fall back to a default.
    pub fn selection(&self) -> String {
        self.models.read(|s| {
            let found = s.chat_model(self.pinned.as_deref(), self.chat_surface);
            let listed = s
                .picker_models(self.chat_surface)
                .iter()
                .any(|row| row.selection() == found);
            if listed {
                found
            } else {
                String::new()
            }
        })
    }

    /// Open the list, with the search holding the keyboard.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.view = View::Frequent;
        self.fly = None;
        self.search.update(cx, |search, cx| {
            search.set_value("", window, cx);
            search.focus(window, cx);
        });
        self.home(cx);
    }

    /// A provider's page, or the reasoning list, for a picture.
    pub(crate) fn preview(&mut self, provider: &str, fly: bool, window: &mut Window, cx: &mut Context<Self>) {
        if fly {
            self.open_fly(0, cx);
        } else {
            self.open_provider(provider.to_string(), window, cx);
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.fly = None;
        self.rest = None;
        cx.emit(Closed);
        cx.notify();
    }

    /// Close everything because the person went elsewhere. The message box
    /// gets the keyboard at once, so whatever was clicked can still take it.
    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        if let Some(back) = &self.back {
            if self.search.focus_handle(cx).contains_focused(window, cx) {
                window.focus(back, cx);
            }
        }
        self.open = false;
        self.fly = None;
        self.rest = None;
        cx.notify();
    }

    fn listing(&self, cx: &Context<Self>) -> Listing {
        let query = self.search.read(cx).value().to_string();
        let current = self.selection();
        self.models.read(|state| {
            listing::listing(
                state,
                &Ask {
                    view: &self.view,
                    query: &query,
                    current: &current,
                    chat: self.chat_surface,
                    pictures: self.pictures,
                    now: chrono::Utc::now().timestamp_millis(),
                },
            )
        })
    }

    /// Run a read or write against the engine and show why if it fails.
    fn write<F>(&self, cx: &mut Context<Self>, work: impl FnOnce(Arc<Models>) -> F + 'static)
    where
        F: std::future::Future<Output = Result<(), String>> + 'static,
    {
        let models = self.models.clone();
        cx.spawn(async move |this, cx| {
            let outcome = work(models).await;
            let _ = this.update(cx, |this, cx| {
                this.problem = outcome.err();
                cx.notify();
            });
        })
        .detach();
    }

    /// The highlight starts on the picked model, else at the top.
    fn home(&mut self, cx: &mut Context<Self>) {
        let current = self.selection();
        let listing = self.listing(cx);
        self.selected = listing
            .lines
            .iter()
            .filter(|l| l.is_row())
            .position(|l| matches!(l, Line::Model { row, .. } if row.selection() == current))
            .unwrap_or(0);
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn show(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.view = view;
        self.fly = None;
        self.search.update(cx, |search, cx| {
            search.set_value("", window, cx);
            search.focus(window, cx);
        });
        self.home(cx);
    }

    fn open_provider(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        // Back leads to the list the first page was opened from.
        let from_all = match &self.view {
            View::Provider { from_all, .. } => *from_all,
            _ => self.listing(cx).view == View::All,
        };
        if self.listing(cx).view == View::All {
            self.all_scroll = self.scroll.offset();
        }
        self.show(View::Provider { id, from_all }, window, cx);
    }

    fn leave_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let View::Provider { from_all, .. } = self.view {
            let back = if from_all { View::All } else { View::Frequent };
            self.show(back, window, cx);
            if from_all {
                // A new handle: `show` asked the old one to go to the top.
                self.scroll = ScrollHandle::new();
                self.scroll.set_offset(self.all_scroll);
            }
        }
    }

    fn row(&self, index: usize, cx: &Context<Self>) -> Option<Line> {
        self.listing(cx).lines.into_iter().filter(Line::is_row).nth(index)
    }

    /// Show the reasoning list and the Fast switch: the window sends what is
    /// chosen there with each turn. `folder` is the window's own.
    pub fn offer_turn_values(&mut self, folder: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.own = Some(own::Own::load(folder));
        cx.notify();
    }

    /// The `values` of a turn on the picked model, if any were chosen.
    pub fn turn_values(&self) -> Option<serde_json::Value> {
        let own = self.own.as_ref()?;
        let picked = self.selection();
        self.models.read(|s| {
            let row = s.picker_models(self.chat_surface).into_iter().find(|r| r.selection() == picked)?;
            let row_id = row.row_id.as_deref().filter(|_| row.provider_id != "antigravity")?;
            own.get(row_id).for_turn(&row, s.fast_offered(&row))
        })
    }

    /// The row as it will run: what was chosen here over what is saved, and
    /// whether Fast is on.
    fn as_run(&self, row: &PickerModel, saved_fast: bool) -> (PickerModel, bool) {
        let chosen = match (&self.own, &row.row_id) {
            (Some(own), Some(id)) => own.get(id),
            _ => own::Chosen::default(),
        };
        (chosen.over(row), chosen.fast.unwrap_or(saved_fast))
    }

    /// The reasoning choices and the Fast switch (`Some(on)`) of a model.
    fn settings_of(&self, row: &PickerModel) -> (Vec<Choice>, Option<bool>) {
        // Antigravity keeps its saved settings: this window sends it none.
        if self.own.is_none() || row.row_id.is_none() || row.image || row.provider_id == "antigravity" {
            return (Vec::new(), None);
        }
        let (offered, saved) = self.models.read(|s| (s.fast_offered(row), s.fast_on(row)));
        let (row, fast) = self.as_run(row, saved);
        let choices = reasoning::choices(row.reasoning.as_ref(), row.max_output_tokens);
        let choices = if choices.len() > 1 { choices } else { Vec::new() };
        (choices, offered.then_some(fast))
    }

    /// Keep a choice in the window's file, and say so if it cannot be kept.
    fn keep(&mut self, row_id: &str, change: impl FnOnce(&mut own::Chosen), cx: &mut Context<Self>) {
        if let Some(own) = &mut self.own {
            if let Err(error) = own.change(row_id, change) {
                self.problem = Some(error);
            }
        }
        cx.notify();
    }

    fn open_fly(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(Line::Model { row, .. }) = self.row(index, cx) else { return };
        let (choices, fast) = self.settings_of(&row);
        if choices.is_empty() && fast.is_none() {
            return;
        }
        let at = choices.iter().position(|c| c.current).unwrap_or(0);
        self.fly = Some(Fly { row: index, model: row.selection(), index: at });
        cx.notify();
    }

    /// The pointer is on a row; resting there opens its reasoning list.
    fn point(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.selected == index {
            return;
        }
        self.selected = index;
        // Today rests 220ms; the theme's nearest duration is SLOW.
        let wait = cx.background_executor().timer(theme::motion::SLOW);
        self.rest = Some(cx.spawn(async move |this, cx| {
            wait.await;
            let _ = this.update(cx, |this, cx| {
                if this.fly.as_ref().is_none_or(|fly| fly.row != index) {
                    this.fly = None;
                    this.open_fly(index, cx);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn pick(&mut self, row: &PickerModel, cx: &mut Context<Self>) {
        let selection = row.selection();
        let chat = self.chat.clone();
        if chat.is_some() {
            self.pinned = Some(selection.clone());
        }
        self.close(cx);
        let now = chrono::Utc::now().timestamp_millis();
        self.write(cx, move |models| async move {
            if let Some(chat) = chat {
                models.set_chat_model(&chat, &selection).await?;
            }
            models.set_selected_model(&selection).await?;
            models.record_use(&selection, now).await
        });
    }

    /// Enter or a click on row `index`.
    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.row(index, cx) {
            Some(Line::Provider(door)) => self.open_provider(door.id, window, cx),
            Some(Line::Model { row, .. }) => self.pick(&row, cx),
            _ => {}
        }
    }

    /// Choose line `index` of the open reasoning list.
    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(fly) = &self.fly else { return };
        let Some(Line::Model { row, .. }) = self.row(fly.row, cx) else { return };
        let (choices, fast) = self.settings_of(&row);
        let Some(row_id) = row.row_id.clone() else { return };
        match choices.get(index) {
            Some(choice) => {
                let picked = own::Chosen::of(&choice.next);
                self.keep(&row_id, |chosen| *chosen = own::Chosen { fast: chosen.fast, ..picked }, cx);
                self.pick(&row, cx);
            }
            None => {
                if let Some(on) = fast {
                    self.set_fast(row_id, !on, cx);
                }
            }
        }
    }

    fn set_fast(&mut self, row_id: String, on: bool, cx: &mut Context<Self>) {
        self.keep(&row_id, |chosen| chosen.fast = Some(on), cx);
    }

    /// `true` is Plan.
    pub fn plan(&self) -> bool {
        self.plan
    }

    /// The switch in the list, for the command center. It does nothing while a
    /// reply runs (its mode is fixed) or in Aurora Chat, and says which.
    pub fn toggle_plan(&mut self, cx: &mut Context<Self>) -> bool {
        if self.running || self.chat_surface {
            return false;
        }
        self.set_plan(!self.plan, cx);
        true
    }

    fn set_plan(&mut self, plan: bool, cx: &mut Context<Self>) {
        self.plan = plan;
        let mode = if plan { "plan" } else { "agent" };
        let (host, chat) = (self.host.clone(), self.chat.clone());
        cx.spawn(async move |this, cx| {
            let saved = host
                .call("save_app_settings_entries", json!({ "entries": [["agentExecutionMode", mode]] }))
                .await;
            // A chat with no message yet has no record to mark; it takes the
            // setting just saved.
            if let Some(chat) = chat {
                let _ = host.call("thread_set_execution_mode", json!({ "threadId": chat, "mode": mode })).await;
            }
            let _ = this.update(cx, |this, cx| {
                this.problem = saved.err();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.fly {
            Some(fly) => self.choose(fly.index, cx),
            None => self.activate(self.selected, window, cx),
        }
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let listing = self.listing(cx);
        if let Some(fly) = &self.fly {
            let Some(Line::Model { row, .. }) = self.row(fly.row, cx) else { return };
            let (choices, fast) = self.settings_of(&row);
            let last = (choices.len() + usize::from(fast.is_some())).saturating_sub(1);
            if let Some(fly) = &mut self.fly {
                fly.index = next(fly.index, down, last);
            }
        } else {
            let count = listing.lines.iter().filter(|l| l.is_row()).count();
            self.selected = next(self.selected, down, count.saturating_sub(1));
            let child = listing
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.is_row())
                .nth(self.selected)
                .map_or(0, |(child, _)| child);
            self.scroll.scroll_to_item(child);
        }
        cx.notify();
    }

    /// Right goes in: a provider's page, or a row's reasoning list. False when
    /// the key should move the caret instead.
    fn right(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let search = self.search.read(cx);
        if self.fly.is_some() || search.cursor() < search.value().len() {
            return false;
        }
        match self.row(self.selected, cx) {
            Some(Line::Provider(door)) => self.open_provider(door.id, window, cx),
            Some(Line::Model { .. }) => self.open_fly(self.selected, cx),
            _ => return false,
        }
        true
    }

    /// Left goes back out, one level at a time.
    fn left(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.fly.take().is_some() {
            cx.notify();
            return true;
        }
        if !self.search.read(cx).value().is_empty() {
            return false;
        }
        match self.listing(cx).view {
            View::Provider { .. } => self.leave_provider(window, cx),
            View::All if self.listing(cx).has_frequent => self.show(View::Frequent, window, cx),
            _ => return false,
        }
        true
    }

    /// Escape steps back one layer: the reasoning list, then the menu.
    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.fly.take().is_none() {
            self.close(cx);
        }
        cx.notify();
    }
}

fn next(at: usize, down: bool, last: usize) -> usize {
    if down {
        (at + 1).min(last)
    } else {
        at.saturating_sub(1)
    }
}

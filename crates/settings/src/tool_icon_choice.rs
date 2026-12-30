//! "Tool icons" on the Look page (today's Appearance → Layout): the drawing
//! set of the marks on tool rows. Saved where today's Aurora saves it, so the
//! choice carries over. A saved set this build does not know shows as Classic
//! and stays saved until another is chosen.

use aurora_ui as ui;
use gpui_kit::*;
use serde_json::json;

use crate::block::{setting, Setting};
use crate::store::{Loc, Store, THEME_PREFS};

const KEY: Loc = Loc::Pref(THEME_PREFS, "toolIconSet");

pub(crate) struct ToolIconChoice {
    pub(crate) select: Entity<ui::SelectState<ui::Choices>>,
    store: Entity<Store>,
    /// Chosen here: shown, and drawn, even while it cannot be saved.
    chosen: Option<ui::ToolIconSet>,
    _chosen_row: Subscription,
}

fn choices() -> Vec<ui::Choice> {
    ui::ToolIconSet::ALL
        .into_iter()
        .map(|set| ui::Choice::new(set.id(), set.label()).samples(set))
        .collect()
}

fn saved(store: &Store) -> ui::ToolIconSet {
    ui::ToolIconSet::from_id(&store.text(&KEY))
}

impl ToolIconChoice {
    pub fn new<T: 'static>(
        store: Entity<Store>,
        of: impl Fn(&mut T) -> &mut ToolIconChoice + Copy + 'static,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let shown = saved(store.read(cx)).id();
        let select = ui::select_state(choices(), shown, false, window, cx);
        let picked = cx.subscribe(&select, move |page, _, event: &ui::SelectEvent<ui::Choices>, cx| {
            if let ui::SelectEvent::Confirm(Some(id)) = event {
                of(page).choose(ui::ToolIconSet::from_id(id), cx);
                cx.notify();
            }
        });
        // The settings arrive after the page does, and a refused save goes back.
        cx.observe_in(&store, window, move |page, _, window, cx| {
            of(page).follow(window, cx);
            cx.notify();
        })
        .detach();
        Self {
            select,
            store,
            chosen: None,
            _chosen_row: picked,
        }
    }

    /// A set other than Classic is in use.
    pub fn is_changed(&self, cx: &App) -> bool {
        self.chosen.unwrap_or_else(|| saved(self.store.read(cx))) != ui::ToolIconSet::Classic
    }

    /// Back to Classic. A set this build does not know already reads as
    /// Classic, so it is left as it is saved.
    pub fn reset<T>(&mut self, cx: &mut Context<T>) {
        if self.is_changed(cx) {
            self.choose(ui::ToolIconSet::Classic, cx);
        }
    }

    fn follow(&mut self, window: &mut Window, cx: &mut App) {
        let set = self.chosen.unwrap_or_else(|| saved(self.store.read(cx)));
        let shown = SharedString::from(set.id());
        self.select.update(cx, |state, cx| {
            if state.selected_value() != Some(&shown) {
                state.set_selected_value(&shown, window, cx);
            }
        });
    }

    fn choose<T>(&mut self, set: ui::ToolIconSet, cx: &mut Context<T>) {
        // Every window redraws with it at once, saved or not.
        ui::set_tool_icons(set.id(), cx);
        self.chosen = (set != saved(self.store.read(cx))).then_some(set);
        self.store
            .update(cx, |store, cx| store.set(KEY, json!(set.id()), cx));
    }

    /// Why the choice holds here only.
    fn problem(&self, cx: &App) -> Option<String> {
        self.chosen?;
        let store = self.store.read(cx);
        let why = if let Some(why) = store.prefs_locked() {
            why.to_string()
        } else if store.loaded() {
            store.failure(&[KEY])?
        } else {
            "The shared settings could not be read, so this is not saved.".to_string()
        };
        Some(format!("{why} The choice holds for this window until it is closed."))
    }

    pub fn row(&self, cx: &App) -> Setting {
        setting("Tool icons")
            .words("tool icon set classic isometric vernier marks rows")
            .control(ui::select(&self.select))
            .problem(self.problem(cx))
    }
}

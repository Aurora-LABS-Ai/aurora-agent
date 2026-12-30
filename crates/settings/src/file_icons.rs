//! "File icons" on the Look page (today's Appearance → Layout). Unlike the
//! page's other rows it is a setting shared with today's Aurora, so it is saved
//! through the store and can be refused. The choice still holds for this window.
//! The two shipped packs are listed, then the imported ones by name.

use aurora_ui as ui;
use gpui_kit::*;
use serde_json::json;

use crate::block::{setting, Setting};
use crate::store::{Loc, Store};

const KEY: Loc = Loc::App("explorerIconPack");
const MATERIAL: &str = "material";
const VSCODE: &str = "vscode";

pub(crate) struct IconChoice {
    pub(crate) select: Entity<ui::SelectState<ui::Choices>>,
    store: Entity<Store>,
    /// Chosen here: shown, and drawn, even while it cannot be saved.
    chosen: Option<SharedString>,
    _chosen_row: Subscription,
}

fn choices(cx: &App) -> Vec<ui::Choice> {
    let mut all = vec![
        ui::Choice::new(MATERIAL, "Material"),
        ui::Choice::new(VSCODE, "VS Code Icons"),
    ];
    if let Some(imported) = cx.try_global::<ui::IconPackList>() {
        for (id, name) in &imported.0 {
            all.push(ui::Choice::new(id.clone(), name.clone()).meta("Imported"));
        }
    }
    all
}

/// The saved id as one of the listed packs; anything else is the default, as
/// today.
fn known(id: &str, cx: &App) -> SharedString {
    choices(cx)
        .iter()
        .find(|choice| choice.value.as_ref() == id)
        .map_or(MATERIAL.into(), |choice| choice.value.clone())
}

fn dropdown<T: 'static>(
    shown: &str,
    of: impl Fn(&mut T) -> &mut IconChoice + Copy + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
) -> (Entity<ui::SelectState<ui::Choices>>, Subscription) {
    let select = ui::select_state(choices(cx), shown, false, window, cx);
    let picked = cx.subscribe(&select, move |page, _, event: &ui::SelectEvent<ui::Choices>, cx| {
        if let ui::SelectEvent::Confirm(Some(id)) = event {
            of(page).choose(id.clone(), cx);
            cx.notify();
        }
    });
    (select, picked)
}

impl IconChoice {
    pub fn new<T: 'static>(
        store: Entity<Store>,
        of: impl Fn(&mut T) -> &mut IconChoice + Copy + 'static,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let saved = known(&store.read(cx).text(&KEY), cx);
        let (select, picked) = dropdown(&saved, of, window, cx);
        // The settings arrive after the page does, and a refused save goes back.
        cx.observe_in(&store, window, move |page, _, window, cx| {
            of(page).follow(window, cx);
            cx.notify();
        })
        .detach();
        // The imported packs may be read after the page is made.
        cx.observe_global_in::<ui::IconPackList>(window, move |page, window, cx| {
            let shown = of(page).shown(cx);
            let (select, picked) = dropdown(&shown, of, window, cx);
            let choice = of(page);
            choice.select = select;
            choice._chosen_row = picked;
            cx.notify();
        })
        .detach();
        Self { select, store, chosen: None, _chosen_row: picked }
    }

    fn shown(&self, cx: &App) -> SharedString {
        self.chosen
            .clone()
            .unwrap_or_else(|| known(&self.store.read(cx).text(&KEY), cx))
    }

    fn follow(&mut self, window: &mut Window, cx: &mut App) {
        let shown = self.shown(cx);
        self.select.update(cx, |state, cx| {
            if state.selected_value() != Some(&shown) {
                state.set_selected_value(&shown, window, cx);
            }
        });
    }

    fn choose<T>(&mut self, id: SharedString, cx: &mut Context<T>) {
        // Every window redraws with it at once, saved or not.
        ui::set_icon_pack(&id, cx);
        self.chosen = (id != known(&self.store.read(cx).text(&KEY), cx)).then(|| id.clone());
        // Sent as the plain id: the engine writes the JSON itself.
        self.store
            .update(cx, |store, cx| store.set(KEY, json!(id.as_ref()), cx));
    }

    /// Why the choice holds here only.
    fn problem(&self, cx: &App) -> Option<String> {
        self.chosen.as_ref()?;
        let store = self.store.read(cx);
        let why = if store.loaded() {
            store.failure(&[KEY])?
        } else {
            "The shared settings could not be read, so this is not saved.".to_string()
        };
        Some(format!("{why} The choice holds for this window until it is closed."))
    }

    pub fn row(&self, cx: &App) -> Setting {
        setting("File icons")
            .words("explorer icon pack material vs code vscode imported")
            .control(ui::select(&self.select))
            .problem(self.problem(cx))
    }
}

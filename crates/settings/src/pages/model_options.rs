//! "Which model does this job" pickers (today's `useModelOptions.ts`): one
//! first row standing for the default, then every configured model as
//! `providerId:modelKey`.

use aurora_models::{picker, Provider};
use aurora_ui as ui;
use aurora_ui::brand::Who;

use crate::store::Store;

/// The row with its provider's logo, when that provider is still set up.
fn marked(choice: ui::Choice, providers: &[Provider], id: &str) -> ui::Choice {
    match providers.iter().find(|p| p.id == id) {
        Some(p) => choice.provider(Who {
            id: &p.id,
            name: &p.name,
            nickname: p.nickname.as_deref().unwrap_or(""),
            base_url: &p.base_url,
        }),
        None => choice,
    }
}

pub(crate) fn options(
    store: &Store,
    default_label: &'static str,
    default_meta: &'static str,
    chosen: &str,
) -> Vec<ui::Choice> {
    let mut choices = vec![ui::Choice::new("", default_label).meta(default_meta)];
    for row in picker::language_models(store.providers(), store.models()) {
        let choice =
            ui::Choice::new(row.selection(), row.label.clone()).meta(row.provider_name.clone());
        choices.push(marked(choice, store.providers(), &row.provider_id));
    }
    // A saved pick whose provider is gone is still shown, not silently blank.
    if !chosen.is_empty() && !choices.iter().any(|c| c.value.as_ref() == chosen) {
        let choice = ui::Choice::new(chosen.to_string(), chosen.to_string()).meta("not available");
        let id = chosen.split_once(':').map_or("", |(id, _)| id);
        choices.push(marked(choice, store.providers(), id));
    }
    choices
}

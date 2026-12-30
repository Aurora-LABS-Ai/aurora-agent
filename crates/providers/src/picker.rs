//! A dropdown a view keeps, built again when its choices change.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

pub(crate) struct Picker {
    built: (Vec<ui::Choice>, String),
    state: Entity<ui::SelectState<ui::Choices>>,
    _picked: Subscription,
}

pub(crate) fn picker<V: 'static>(
    slot: &mut Option<Picker>,
    choices: Vec<ui::Choice>,
    chosen: String,
    picked: fn(&mut V, String, &mut Window, &mut Context<V>),
    window: &mut Window,
    cx: &mut Context<V>,
) -> ui::Dropdown {
    let built = (choices, chosen);
    if slot.as_ref().is_none_or(|p| p.built != built) {
        let state = ui::select_state(built.0.clone(), &built.1, false, window, cx);
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |view, _, event: &ui::SelectEvent<ui::Choices>, window, cx| {
                if let ui::SelectEvent::Confirm(Some(value)) = event {
                    picked(view, value.to_string(), window, cx);
                }
            },
        );
        *slot = Some(Picker {
            built,
            state,
            _picked: subscription,
        });
    }
    ui::select(&slot.as_ref().expect("built above").state).width(theme::MENU_WIDTH)
}

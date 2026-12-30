//! The "Global instructions" editor: pick a set, write it, switch it on,
//! rename it, delete it (after asking).

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use super::sets::{Sets, LIMIT, NAME_MAX, TEXT_MAX};
use super::Agent;
use aurora_theme::{Role, TextRole as _};
use crate::block::{setting, Block};
use crate::store::{Loc, Store};

const PROFILES: Loc = Loc::App("globalInstructionProfiles");
const ACTIVE: Loc = Loc::App("activeGlobalInstructionProfileId");
const LEGACY: Loc = Loc::App("globalInstructions");

pub(crate) fn sets(store: &Store) -> Sets {
    Sets::resolve(
        &store.get(&PROFILES),
        &store.text(&ACTIVE),
        &store.text(&LEGACY),
    )
}

/// Change the sets and save the three keys that hold them.
fn edit(store: &Entity<Store>, change: impl FnOnce(&mut Sets), cx: &mut App) {
    store.update(cx, |store, cx| {
        let mut next = sets(store);
        change(&mut next);
        let changes = next
            .saved()
            .into_iter()
            .map(|(key, value)| (Loc::App(key), value))
            .collect();
        store.set_all(changes, cx);
    });
}

pub(super) struct Editor {
    /// The set on screen: a view choice, not which set is sent.
    selected: Option<String>,
    text: Entity<ui::TextareaState>,
    name: Entity<ui::InputState>,
    renaming: bool,
}

impl Editor {
    pub fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Agent>) -> Self {
        let text = cx.new(|cx| {
            ui::TextareaState::new(window, cx).rows(6).placeholder(
                "e.g. Always respond in concise, senior-engineer tone.\nPrefer TypeScript.\nNever add comments that just restate the code.\nAsk before large refactors.",
            )
        });
        let target = store.clone();
        cx.subscribe(&text, move |this, text, event: &ui::InputEvent, cx| {
            if !matches!(event, ui::InputEvent::Change) {
                return;
            }
            let Some(id) = this.instructions.showing(&target, cx) else {
                return;
            };
            let typed = text.read(cx).value().to_string();
            edit(&target, |sets| sets.set_text(&id, &typed), cx);
        })
        .detach();
        let name = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Set name"));
        let target = store.clone();
        cx.subscribe(&name, move |this, name, event: &ui::InputEvent, cx| {
            if matches!(
                event,
                ui::InputEvent::PressEnter { .. } | ui::InputEvent::Blur
            ) && this.instructions.renaming
            {
                this.instructions.renaming = false;
                let typed = name.read(cx).value().to_string();
                if let Some(id) = this.instructions.showing(&target, cx) {
                    edit(&target, |sets| sets.rename(&id, &typed), cx);
                }
                cx.notify();
            }
        })
        .detach();
        Self {
            selected: None,
            text,
            name,
            renaming: false,
        }
    }

    /// The id of the set on screen: the one picked, else the sent one, else
    /// the first.
    fn showing(&self, store: &Entity<Store>, cx: &App) -> Option<String> {
        let sets = sets(store.read(cx));
        let has = |id: &str| sets.profiles.iter().any(|p| p.id == id);
        self.selected
            .clone()
            .filter(|id| has(id))
            .or_else(|| (!sets.active.is_empty()).then(|| sets.active.clone()))
            .or_else(|| sets.profiles.first().map(|p| p.id.clone()))
    }

    pub fn sync(&mut self, store: &Entity<Store>, window: &mut Window, cx: &mut Context<Agent>) {
        if !store.read(cx).loaded() {
            return;
        }
        let Some(id) = self.showing(store, cx) else {
            return;
        };
        // Keep showing the same set while its active state changes.
        self.selected = Some(id.clone());
        let saved = sets(store.read(cx))
            .profiles
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| p.text)
            .unwrap_or_default();
        if self.text.read(cx).value().as_ref() != saved {
            self.text
                .update(cx, |state, cx| state.set_value(saved, window, cx));
        }
    }

    pub fn block(&mut self, store: &Entity<Store>, cx: &mut Context<Agent>) -> Block {
        let s = store.read(cx);
        let sets = sets(s);
        let problem = s.failure(&[PROFILES, ACTIVE, LEGACY]);
        let shown = self.showing(store, cx);
        let current = sets.profiles.iter().find(|p| Some(&p.id) == shown.as_ref());
        let page = cx.entity();
        let t = theme::get(cx).clone();

        let tabs = ui::tabs(
            "gi-tabs",
            sets.profiles.iter().map(|p| {
                let mark = if p.id == sets.active { "● " } else { "" };
                (p.id.clone(), format!("{mark}{}", p.name))
            }),
            shown.clone().unwrap_or_default(),
        )
        .on_change({
            let (page, store) = (page.clone(), store.clone());
            move |id, window, cx| {
                let store = store.clone();
                page.update(cx, |this, cx| {
                    this.instructions.selected = Some(id.to_string());
                    this.instructions.renaming = false;
                    this.instructions.sync(&store, window, cx);
                    cx.notify();
                });
            }
        });
        let add = (sets.profiles.len() < LIMIT).then(|| {
            let (page, store) = (page.clone(), store.clone());
            ui::icon_button(
                "gi-add",
                ui::Name::Plus,
                format!("New instruction set (up to {LIMIT})"),
                t.control.sm,
                cx,
            )
            .on_click(move |_, window, cx| {
                let id = uuid::Uuid::new_v4().to_string();
                let added = id.clone();
                edit(
                    &store,
                    |sets| {
                        sets.add(added);
                    },
                    cx,
                );
                let store = store.clone();
                page.update(cx, |this, cx| {
                    this.instructions.selected = Some(id);
                    this.instructions.sync(&store, window, cx);
                    // A new set is named "Persona N": naming it comes first.
                    this.instructions.start_rename(&store, window, cx);
                });
            })
        });

        let mut body = div().flex().flex_col().gap(t.space.s2).child(
            div()
                .flex()
                .items_center()
                .gap(t.space.s2)
                .child(div().flex_1().min_w_0().child(tabs))
                .children(add),
        );

        if let Some(set) = current {
            let id = set.id.clone();
            let active = id == sets.active;
            let count = set.text.chars().count();
            if self.renaming {
                body = body.child(ui::field(&self.name));
            }
            let switch = ui::switch("gi-active", active, format!("Use \"{}\"", set.name))
                .on_change({
                    let (store, id) = (store.clone(), id.clone());
                    move |on, _, cx| {
                        let id = id.clone();
                        edit(&store, |sets| sets.activate(on.then_some(id.as_str())), cx);
                    }
                });
            let rename = ui::button("gi-rename", "Rename", ui::ButtonKind::Ghost, cx).on_click({
                let (page, store) = (page.clone(), store.clone());
                move |_, window, cx| {
                    let store = store.clone();
                    page.update(cx, |this, cx| {
                        this.instructions.start_rename(&store, window, cx)
                    });
                }
            });
            let delete = (sets.profiles.len() > 1).then(|| {
                let (store, id, name) = (store.clone(), id.clone(), set.name.clone());
                ui::button("gi-delete", "Delete", ui::ButtonKind::Danger, cx).on_click(
                    move |_, window, cx| {
                        let (store, id) = (store.clone(), id.clone());
                        ui::confirm(
                            window,
                            cx,
                            ui::Confirm {
                                title: format!("Delete “{name}”?").into(),
                                message: "Its instructions are removed for good.".into(),
                                action: "Delete".into(),
                                destructive: true,
                            },
                            move |_, cx| {
                                let id = id.clone();
                                edit(&store, |sets| sets.remove(&id), cx);
                            },
                        );
                    },
                )
            });
            body = body
                .child(
                    // As wide as the card, whatever that is.
                    div()
                        .w_full()
                        .child(ui::text_area(&self.text).width(theme::COLUMN_WIDTH)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(t.space.s2)
                        .child(switch)
                        .child(
                            div()
                                .flex_1()
                                .text_role(Role::Help, cx)
                                .text_color(t.color.text_subtle)
                                .child(if active {
                                    "Sent with every Build turn"
                                } else {
                                    "Not sent: switch on to use this set"
                                }),
                        )
                        .child(rename)
                        .children(delete)
                        .child(
                            div()
                                .text_role(Role::Quiet, cx)
                                .text_color(if TEXT_MAX.saturating_sub(count) < 200 {
                                    t.color.warning
                                } else {
                                    t.color.text_subtle
                                })
                                .child(format!("{count} / {TEXT_MAX}")),
                        ),
                );
        }

        Block::new("Global instructions")
            .tab("general")
            .row(
                setting("Instruction sets")
                    .words("global instructions persona instruction set active rules")
                    .below(body)
                    .problem(problem),
                cx,
            )
    }

    fn start_rename(
        &mut self,
        store: &Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Agent>,
    ) {
        let Some(id) = self.showing(store, cx) else {
            return;
        };
        let name = sets(store.read(cx))
            .profiles
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| p.name)
            .unwrap_or_default();
        self.renaming = true;
        self.name.update(cx, |state, cx| {
            state.set_value(name.chars().take(NAME_MAX).collect::<String>(), window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }
}

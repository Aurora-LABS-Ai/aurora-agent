//! The open conversation's sub-agents on the icon rail (`SubagentRail.tsx`):
//! one cell per agent; a click opens its card, a double click or the card's
//! pin keeps it there. Pins and grown cards are saved with the conversation.
//! Each card stands level with its own cell.
use aurora_theme::{Role, TextRole};
use crate::agents::model::Agent;
use crate::agents::{Agents, CardEvent};
use crate::chips::beside::beside;
use crate::chips::rail_layout::{mark, stack};
use crate::chips::AgentsEvent;
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{json, Value};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

/// The "+N" cell and its list, among the agent ids.
const MORE: &str = "__more";
/// The name under which the loose card floats.
const LOOSE: &str = "rail-card";

/// Where each cell ends and how tall each card is, as last drawn.
#[derive(Default)]
pub(super) struct Measured {
    cells: HashMap<String, (f32, f32)>,
    pub(super) cards: HashMap<String, f32>,
}

impl Measured {
    /// The centre and the foot of the cell a card belongs to. An agent behind
    /// "+N" has no cell of its own.
    pub(super) fn cell(&self, id: &str) -> Option<(f32, f32)> {
        self.cells.get(id).or_else(|| self.cells.get(MORE)).copied()
    }
}

/// The top of each of these cards that has been measured.
pub(super) fn tops(ids: &[String], measured: &Measured, window_height: f32) -> Vec<(String, f32)> {
    let known: Vec<(&String, (f32, f32))> = ids
        .iter()
        .filter_map(|id| Some((id, (*measured.cards.get(id)?, measured.cell(id)?.1))))
        .collect();
    let boxes: Vec<(f32, f32)> = known.iter().map(|k| k.1).collect();
    let tops = stack(&boxes, f32::from(theme::TITLEBAR_HEIGHT), window_height);
    known.into_iter().map(|k| k.0.clone()).zip(tops).collect()
}

/// Cells the rail gives sub-agents, the "+N" cell included when it shows.
const SLOTS: usize = 5;
/// Cards that can be pinned at once, beside the one open without a pin.
const MAX_PINNED: usize = 3;
const FULL: &str = "Three cards are pinned. Unpin one to pin another.";

struct Card {
    view: Entity<Agents>,
    _events: Subscription,
    _grown: Subscription,
}

pub struct SubagentRail {
    host: Arc<dyn Host>,
    chat: Option<String>,
    /// In the order they started, so a cell never moves under the pointer.
    agents: Vec<Agent>,
    pinned: Vec<String>,
    grown: Vec<String>,
    /// The saved pins of this conversation have been read.
    read_pins: bool,
    open: Option<String>,
    more: bool,
    cards: HashMap<String, Card>,
    notice: Option<SharedString>,
    measured: Rc<RefCell<Measured>>,
    /// The "+N" list, when it is taller than the window.
    list_scroll: ScrollHandle,
    list: Option<Task<()>>,
    pins: Option<Task<()>>,
    save: Option<Task<()>>,
    _listen: Task<()>,
}

impl EventEmitter<AgentsEvent> for SubagentRail {}

/// Which agents get a cell of their own, and which wait behind "+N": running
/// first, then the newest.
fn slots(agents: &[(String, bool, i64)]) -> (Vec<usize>, Vec<usize>) {
    if agents.len() <= SLOTS {
        return ((0..agents.len()).collect(), vec![]);
    }
    let mut ranked: Vec<usize> = (0..agents.len()).collect();
    ranked.sort_by_key(|&i| (!agents[i].1, std::cmp::Reverse(agents[i].2)));
    // One slot goes to the "+N" cell itself.
    let mut shown = ranked[..SLOTS - 1].to_vec();
    shown.sort_unstable();
    (shown, ranked[SLOTS - 1..].to_vec())
}

fn initial(label: &str) -> String {
    label
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "A".into(), |c| c.to_uppercase().collect())
}

fn state_word(agent: &Agent) -> &'static str {
    match agent.status.as_str() {
        "running" => "running",
        "failed" => "failed",
        "killed" => "stopped",
        _ => "finished",
    }
}

impl SubagentRail {
    pub fn new(host: Arc<dyn Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let events = host.events("agent_subagent");
        let listen = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let alive = this.update_in(cx, |s, w, cx| {
                    if s.chat.as_deref() == event["parentThreadId"].as_str()
                        && matches!(event["type"].as_str(), Some("started" | "finished"))
                    {
                        s.reload(w, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        Self {
            host,
            chat: None,
            agents: vec![],
            pinned: vec![],
            grown: vec![],
            read_pins: false,
            open: None,
            more: false,
            cards: HashMap::new(),
            notice: None,
            measured: Default::default(),
            list_scroll: ScrollHandle::new(),
            list: None,
            pins: None,
            save: None,
            _listen: listen,
        }
    }

    /// Follow the open chat. A card left open without a pin stays behind.
    pub fn set_chat(&mut self, chat: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat == chat {
            return;
        }
        self.chat = chat;
        self.agents.clear();
        self.pinned.clear();
        self.grown.clear();
        self.read_pins = false;
        self.open = None;
        self.more = false;
        self.cards.clear();
        self.notice = None;
        *self.measured.borrow_mut() = Measured::default();
        self.list = None;
        self.pins = None;
        self.reload(window, cx);
        cx.notify();
    }

    /// Escape: put away what is not pinned. `false` when nothing was open.
    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.open.is_none() && !self.more {
            return false;
        }
        self.open = None;
        self.more = false;
        self.sync_cards(window, cx);
        cx.notify();
        true
    }

    /// Open the card of the agent with this id, as a click on its cell does.
    pub fn show(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.as_deref() != Some(id) {
            self.toggle_open(id, window, cx);
        }
    }

    pub fn pinned(&self) -> &[String] {
        &self.pinned
    }

    pub fn cards_open(&self) -> usize {
        self.cards.len()
    }

    /// Where a card's top and the foot of its cell were last drawn.
    pub fn placement(&self, id: &str, window_height: Pixels) -> Option<(Pixels, Pixels)> {
        let shown: Vec<String> = self
            .pinned
            .iter()
            .chain(self.open.iter())
            .cloned()
            .chain(self.more.then(|| MORE.to_owned()))
            .collect();
        let measured = self.measured.borrow();
        let tops = tops(&shown, &measured, f32::from(window_height));
        let top = tops.iter().find(|(card, _)| card == id)?.1;
        let foot = measured.cells.get(id)?.1;
        Some((px(top), px(foot)))
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else {
            return;
        };
        let host = self.host.clone();
        self.list = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = host
                .call("agent_subagent_list", json!({ "parentThreadId": chat }))
                .await
                .and_then(|v| serde_json::from_value::<Vec<Agent>>(v).map_err(|e| e.to_string()));
            let _ = this.update_in(cx, |s, w, cx| {
                match answer {
                    Ok(mut agents) => {
                        agents.sort_by_key(|a| a.started_at_ms);
                        s.agents = agents;
                        // Only a conversation with agents has pins to read.
                        if !s.agents.is_empty() && !s.read_pins && s.pins.is_none() {
                            s.read(w, cx);
                        }
                        s.sync_cards(w, cx);
                    }
                    // The chip in the header says why; the rail stays empty.
                    Err(error) => s.notice = Some(error.into()),
                }
                cx.notify();
            });
        }));
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else {
            return;
        };
        let host = self.host.clone();
        self.pins = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = host
                .call("agent_subagent_rail_get", json!({ "parentThreadId": chat }))
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.read_pins = true;
                if let Ok(saved) = answer {
                    let ids = |key: &str| {
                        saved[key]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    };
                    // A pin made before the read landed is kept beside them.
                    let mut pinned = ids("pinned");
                    let new: Vec<String> =
                        s.pinned.drain(..).filter(|id| !pinned.contains(id)).collect();
                    pinned.extend(new);
                    pinned.truncate(MAX_PINNED);
                    s.pinned = pinned;
                    let mut grown = ids("expanded");
                    grown.extend(std::mem::take(&mut s.grown));
                    grown.dedup();
                    s.grown = grown;
                }
                s.sync_cards(w, cx);
                cx.notify();
            });
        }));
    }

    fn write(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else {
            return;
        };
        let host = self.host.clone();
        let args = json!({ "parentThreadId": chat, "pinned": self.pinned, "expanded": self.grown });
        // One write at a time, in the order they were made.
        let earlier = self.save.take();
        self.save = Some(cx.spawn(async move |this, cx| {
            if let Some(earlier) = earlier {
                earlier.await;
            }
            if let Err(error) = host.call("agent_subagent_rail_set", args).await {
                let _ = this.update(cx, |s, cx| {
                    s.notice = Some(format!("Couldn't save the pinned agents: {error}").into());
                    cx.notify();
                });
            }
        }));
    }

    fn toggle_open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A pinned card is already out.
        if self.pinned.iter().any(|p| p == id) {
            return;
        }
        self.more = false;
        self.open = (self.open.as_deref() != Some(id)).then(|| id.to_owned());
        self.sync_cards(window, cx);
        cx.notify();
    }

    fn toggle_pin(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(at) = self.pinned.iter().position(|p| p == id) {
            self.pinned.remove(at);
            self.notice = None;
        } else if self.pinned.len() >= MAX_PINNED {
            self.notice = Some(FULL.into());
            cx.notify();
            return;
        } else {
            self.pinned.push(id.to_owned());
            // The open card becomes the pinned one, not a second copy.
            if self.open.as_deref() == Some(id) {
                self.open = None;
            }
            self.notice = None;
        }
        self.write(cx);
        self.sync_cards(window, cx);
        cx.notify();
    }

    fn sync_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.clone() else {
            return;
        };
        let wanted: Vec<String> = self
            .pinned
            .iter()
            .chain(self.open.iter())
            .filter(|id| self.agents.iter().any(|a| a.agent_id == **id))
            .cloned()
            .collect();
        self.cards.retain(|id, _| wanted.contains(id));
        let full = self.pinned.len() >= MAX_PINNED;
        for id in wanted {
            let pinned = self.pinned.contains(&id);
            if !self.cards.contains_key(&id) {
                let (host, parent, agent) = (self.host.clone(), chat.clone(), id.clone());
                let view = cx.new(|cx| Agents::card_of(host, parent, agent, window, cx));
                if self.grown.contains(&id) {
                    view.update(cx, |v, cx| v.set_grown(true, cx));
                }
                let of = id.clone();
                let events = cx.subscribe_in(&view, window, move |s, _, event, w, cx| {
                    s.card_asked(&of, event, w, cx)
                });
                let of = id.clone();
                let grown = cx.observe(&view, move |s, view, cx| {
                    let Some(more) = view.read(cx).grown() else {
                        return;
                    };
                    if more != s.grown.contains(&of) {
                        if more {
                            s.grown.push(of.clone());
                        } else {
                            s.grown.retain(|g| *g != of);
                        }
                        s.write(cx);
                    }
                });
                self.cards.insert(
                    id.clone(),
                    Card {
                        view,
                        _events: events,
                        _grown: grown,
                    },
                );
            }
            if let Some(card) = self.cards.get(&id) {
                card.view
                    .update(cx, |v, cx| v.set_pinned(pinned, full && !pinned, cx));
            }
        }
    }

    fn card_asked(&mut self, id: &str, event: &CardEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            CardEvent::TogglePin => self.toggle_pin(id, window, cx),
            CardEvent::Close => {
                if self.pinned.iter().any(|p| p == id) {
                    self.toggle_pin(id, window, cx);
                } else {
                    self.open = None;
                    self.sync_cards(window, cx);
                    cx.notify();
                }
            }
            CardEvent::OpenTab => {
                let (Some(parent), Some(agent)) = (
                    self.chat.clone(),
                    self.agents.iter().find(|a| a.agent_id == id),
                ) else {
                    return;
                };
                cx.emit(AgentsEvent::Open {
                    parent,
                    agent: id.to_owned(),
                    title: agent.label().to_owned(),
                });
                if self.open.as_deref() == Some(id) {
                    self.open = None;
                    self.sync_cards(window, cx);
                    cx.notify();
                }
            }
        }
    }

    /// Records where this cell is drawn, so its card can stand beside it.
    fn measure_cell(&self, id: String) -> impl IntoElement {
        let measured = self.measured.clone();
        canvas(
            move |bounds, window, _| {
                let at = (
                    f32::from(bounds.center().x),
                    f32::from(bounds.bottom()),
                );
                if measured.borrow_mut().cells.insert(id.clone(), at) != Some(at) {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    fn cell(&self, index: usize, cx: &Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let c = t.color;
        let agent = &self.agents[index];
        let id = agent.agent_id.clone();
        let pinned = self.pinned.contains(&id);
        let active = pinned || self.open.as_deref() == Some(&id);
        let tip = format!(
            "{} · {}{}",
            agent.label(),
            state_word(agent),
            if pinned { " · pinned" } else { "" }
        );
        let lit = active || agent.running();
        div()
            .id(("rail-agent", index))
            .debug_selector(move || format!("rail-agent-{index}"))
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(t.space.s1)
            .w(t.control.xl.height)
            .h(t.control.xl.height + t.space.s2)
            .rounded(t.radius.md)
            .when(active, |d| d.bg(c.selected))
            .hover(|d| d.bg(c.hover))
            .tooltip(ui::tooltip(tip))
            .child(self.measure_cell(id.clone()))
            // Pinned: an accent bar on the rail's inner edge.
            .when(pinned, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(-t.space.s1h)
                        .top(t.space.s2h)
                        .bottom(t.space.s2h)
                        .w(t.space.half)
                        .rounded(t.radius.sm)
                        .bg(c.accent),
                )
            })
            .child(mark(index, &agent.status, cx))
            .child(
                div()
                    .text_role(Role::Quiet, cx)
                    .line_height(relative(1.))
                                        .text_color(if lit { c.text } else { c.text_muted })
                    .child(initial(agent.label())),
            )
            .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                // The second click of a double click pins.
                if event.click_count() > 1 {
                    s.toggle_pin(&id, w, cx);
                } else {
                    s.toggle_open(&id, w, cx);
                }
            }))
    }

    /// `most`: how tall the list may be, so the last agent can be reached.
    fn hidden_list(&self, hidden: &[usize], most: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let c = t.color;
        let rows = hidden.iter().map(|&index| {
            let agent = &self.agents[index];
            let id = agent.agent_id.clone();
            let description = agent.description.trim();
            let sub = if description.is_empty() {
                state_word(agent).to_owned()
            } else {
                format!("{} · {description}", state_word(agent))
            };
            div()
                .id(("rail-hidden", index))
                .debug_selector(move || format!("rail-hidden-{index}"))
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space.s2)
                .px(t.space.s2)
                .py(t.space.s1h)
                .rounded(t.radius.md)
                .hover(|d| d.bg(c.hover))
                .child(crate::agents::tile(&agent.status, initial(agent.label()), cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_role(Role::Strong, cx)
                                                                .child(agent.label().to_owned()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_role(Role::Quiet, cx)
                                .text_color(c.text_subtle)
                                .child(sub),
                        ),
                )
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.more = false;
                    s.open = None;
                    s.toggle_open(&id, w, cx);
                }))
        });
        div()
            .flex()
            .flex_col()
            .w(theme::MENU_WIDTH * 1.5)
            .p(t.space.s1h)
            .rounded(t.radius.lg)
            .border(theme::stroke::HAIRLINE)
            .border_color(c.border_strong)
            .bg(c.popover)
            .shadow(t.shadow.control.clone())
            .font_family(t.ui_font.clone())
            .text_color(c.text)
            .child(crate::fit(
                "rail-hidden-bar",
                div()
                    .id("rail-hidden-rows")
                    .flex()
                    .flex_col()
                    .max_h(most)
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .children(rows),
                &self.list_scroll,
            ))
    }

    /// One card or the list, as it floats; [`beside`] places it.
    fn held(&self, id: &str, child: AnyElement, cx: &Context<Self>) -> AnyElement {
        let pinned = self.pinned.iter().any(|p| p == id);
        let key = SharedString::from(format!("rail-card-{id}"));
        let selector = key.to_string();
        let holder = div()
            .id(ElementId::Name(key))
            .debug_selector(move || selector.clone())
            .relative()
            .occlude()
            // Inside the card's own id, so each pinned card counts by itself:
            // pressing one is not a press outside the loose card.
            .child(if pinned {
                ui::floating_part(LOOSE, child).into_any_element()
            } else {
                child
            });
        // An unpinned card or the list goes away like anything that floats.
        if pinned {
            holder.into_any_element()
        } else {
            let rail = cx.weak_entity();
            ui::floating(LOOSE, move |window, cx| {
                let _ = rail.update(cx, |s, cx| {
                    s.notice = None;
                    s.dismiss(window, cx);
                });
            })
            .child(holder)
            .into_any_element()
        }
    }
}

impl Render for SubagentRail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.agents.is_empty() {
            return div();
        }
        let t = theme::get(cx);
        let c = t.color;
        let ranked: Vec<(String, bool, i64)> = self
            .agents
            .iter()
            .map(|a| (a.agent_id.clone(), a.running(), a.started_at_ms))
            .collect();
        let (shown, hidden) = slots(&ranked);
        // A cell that is gone no longer anchors anything.
        {
            let mut measured = self.measured.borrow_mut();
            measured.cells.retain(|id, _| {
                (id == MORE && !hidden.is_empty())
                    || shown.iter().any(|&i| ranked[i].0 == *id)
            });
            let (pinned, open, more) = (&self.pinned, &self.open, self.more);
            measured.cards.retain(|id, _| {
                pinned.contains(id) || open.as_ref() == Some(id) || (more && id == MORE)
            });
        }
        let mut cells = div()
            .id("rail-agents")
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space.half)
            .py(t.space.s1)
            .border_t(theme::stroke::HAIRLINE)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(c.border)
            .font_family(t.ui_font.clone())
            .children(shown.iter().map(|&i| self.cell(i, cx)));
        if !hidden.is_empty() {
            let count = hidden.len();
            cells = cells.child(
                div()
                    .id("rail-more")
                    .debug_selector(|| "rail-more".into())
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(t.control.xl.height)
                    .rounded(t.radius.md)
                    .text_role(Role::Quiet, cx)
                                        .text_color(c.text_muted)
                    .when(self.more, |d| d.bg(c.selected))
                    .hover(|d| d.bg(c.hover))
                    // Not over its own open list.
                    .when(!self.more, |d| {
                        d.tooltip(ui::tooltip(format!("{count} more agents")))
                    })
                    .child(self.measure_cell(MORE.to_owned()))
                    .child(format!("+{count}"))
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.more = !s.more;
                        s.open = None;
                        s.sync_cards(w, cx);
                        cx.notify();
                    })),
            );
        }
        // Pressing a cell is not a press outside the loose card.
        let cells = ui::floating_part(LOOSE, cells);
        let mut root = div().relative().flex().flex_col().items_center().child(cells);
        let mut floating = Vec::new();
        for id in self.pinned.iter().chain(self.open.iter()) {
            if let Some(card) = self.cards.get(id) {
                let card = card.view.clone().into_any_element();
                floating.push((id.clone(), self.held(id, card, cx)));
            }
        }
        if self.more && !hidden.is_empty() {
            let most = window.viewport_size().height - theme::TITLEBAR_HEIGHT - t.space.s6 * 2.;
            let list = self.hidden_list(&hidden, most, cx).into_any_element();
            floating.push((MORE.to_owned(), self.held(MORE, list, cx)));
        }
        if !floating.is_empty() {
            let cards = beside(floating, self.measured.clone());
            root = root.child(deferred(cards).with_priority(1));
        }
        if let Some(notice) = &self.notice {
            let note = div()
                .px(t.space.s3)
                .py(t.space.s2)
                .rounded(t.radius.md)
                .bg(c.popover)
                .border(theme::stroke::HAIRLINE)
                .border_color(c.border_strong)
                .text_role(Role::Help, cx)
                .text_color(c.text)
                .child(notice.clone());
            // Beside the foot of the group.
            root = root.child(
                div().absolute().left_full().bottom_0().ml(t.space.s2).child(
                    deferred(anchored().anchor(Anchor::BottomLeft).snap_to_window().child(note))
                        .with_priority(2),
                ),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{initial, slots};

    #[test]
    fn past_five_the_running_and_the_newest_keep_their_cells_in_start_order() {
        let agent = |i: i64, running| (i.to_string(), running, i);
        let few: Vec<_> = (0..5).map(|i| agent(i, false)).collect();
        assert_eq!(slots(&few).0, [0, 1, 2, 3, 4]);
        let mut many: Vec<_> = (0..8).map(|i| agent(i, false)).collect();
        many[1].1 = true;
        let (shown, hidden) = slots(&many);
        assert_eq!(shown, [1, 5, 6, 7]);
        assert_eq!(hidden, [4, 3, 2, 0]);
        assert_eq!(initial("  read the files"), "R");
        assert_eq!(initial("—"), "A");
    }
}

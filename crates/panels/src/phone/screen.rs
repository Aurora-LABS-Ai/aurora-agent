//! The picture of the phone and the person's hand on it: the mouse button and
//! the wheel are one finger, the keyboard is the phone's.
//!
//! Touches and keys each go to the engine one call at a time, in the order
//! they happened.

use aurora_theme::{Role, TextRole};
use super::{place, Phone, Placed};
use aurora_host::Host;
use aurora_theme as theme;
use gpui_kit::*;
use serde_json::json;
use std::{ops::Range, sync::Arc, time::Duration};

pub(super) const SECOND: Duration = Duration::from_secs(1); // theme-exempt: counting seconds, not motion
const WHEEL_IDLE: Duration = Duration::from_millis(140); // theme-exempt: when a wheel "finger" lifts
/// Where the wheel's finger may travel, as a share of the screen from each end.
const EDGE: f32 = 0.06;
/// The engine takes at most this many named keys in one call.
const KEYS_PER_CALL: usize = 40;

enum Key {
    Text(String),
    Named(Vec<&'static str>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Finger {
    Up,
    Pointer,
    Wheel,
}

struct Touch {
    serial: String,
    phase: &'static str,
    x: f32,
    y: f32,
}

pub(super) struct Ripple {
    id: u64,
    x: f32,
    y: f32,
    label: Option<String>,
    agent: bool,
}

pub(super) struct Screen {
    pub(super) focus: FocusHandle,
    pub(super) stage: Bounds<Pixels>,
    /// The width the rail and the gap before it take beside the picture.
    rail: Pixels,
    ripples: Vec<Ripple>,
    next: u64,
    finger: Finger,
    at: (f32, f32),
    wheel_from: (f32, f32),
    lift: Option<Task<()>>,
    touches: async_channel::Sender<Touch>,
    keys: async_channel::Sender<(Option<String>, Key)>,
}

/// The engine's name for a key that is not a character.
fn named(key: &str) -> Option<&'static str> {
    Some(match key {
        "enter" => "enter",
        "backspace" => "backspace",
        "delete" => "delete",
        "tab" => "tab",
        "escape" => "escape",
        "up" => "up",
        "down" => "down",
        "left" => "left",
        "right" => "right",
        "home" => "move_home",
        "end" => "move_end",
        "pageup" => "page_up",
        "pagedown" => "page_down",
        _ => return None,
    })
}

impl Screen {
    pub(super) fn new(host: Arc<dyn Host>, window: &mut Window, cx: &mut Context<Phone>) -> Self {
        let (touches, fingers) = async_channel::unbounded::<Touch>();
        let engine = host.clone();
        // Not tied to the tab: a finger already sent down must still be lifted.
        cx.spawn_in(window, async move |this, cx| {
            let mut held: Option<Touch> = None;
            loop {
                let mut touch = match held.take() {
                    Some(touch) => touch,
                    None => match fingers.recv().await {
                        Ok(touch) => touch,
                        Err(_) => break,
                    },
                };
                // The phone needs the path, not every sample: of the moves
                // that waited, only the newest is sent.
                while touch.phase == "move" {
                    match fingers.try_recv() {
                        Ok(next) if next.phase == "move" => touch = next,
                        Ok(next) => {
                            held = Some(next);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                let args = json!({"serial": touch.serial, "phase": touch.phase, "x": touch.x, "y": touch.y});
                if let Err(e) = engine.call("phone_panel_touch", args).await {
                    let _ = this.update_in(cx, |_, window, cx| Phone::fail(window, cx, e));
                }
            }
        })
        .detach();
        let (keys, typed) = async_channel::unbounded::<(Option<String>, Key)>();
        cx.spawn_in(window, async move |this, cx| {
            let mut held = None;
            loop {
                let (serial, mut key) = match held.take() {
                    Some(job) => job,
                    None => match typed.recv().await {
                        Ok(job) => job,
                        Err(_) => break,
                    },
                };
                // What waited behind the call in flight goes out together:
                // text joins text, and keys join keys up to the engine's limit.
                while let Ok((to, next)) = typed.try_recv() {
                    match (&mut key, next) {
                        (Key::Text(all), Key::Text(more)) if to == serial => all.push_str(&more),
                        (Key::Named(all), Key::Named(more))
                            if to == serial && all.len() + more.len() <= KEYS_PER_CALL =>
                        {
                            all.extend(more)
                        }
                        (_, next) => {
                            held = Some((to, next));
                            break;
                        }
                    }
                }
                let (text, names) = match key {
                    Key::Text(text) => (Some(text), Vec::new()),
                    Key::Named(names) => (None, names),
                };
                let args = json!({"serial": serial, "text": text, "keys": names});
                if let Err(e) = host.call("phone_panel_keyboard", args).await {
                    // What was typed after a failure would land out of context.
                    held = None;
                    while typed.try_recv().is_ok() {}
                    let _ = this.update_in(cx, |_, window, cx| Phone::fail(window, cx, e));
                }
            }
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            stage: Bounds::default(),
            rail: px(0.),
            ripples: Vec::new(),
            next: 0,
            finger: Finger::Up,
            at: (0.5, 0.5),
            wheel_from: (0.5, 0.5),
            lift: None,
            touches,
            keys,
        }
    }

    /// What the phone may take: the stage less the rail beside it.
    pub(super) fn room(&self) -> Bounds<Pixels> {
        let mut room = self.stage;
        room.size.width = (room.size.width - self.rail).max(px(1.)); // theme-exempt: a floor so the picture never has a zero width
        room
    }

    pub(super) fn ripple(&mut self, x: f32, y: f32, label: Option<String>, cx: &mut Context<Phone>) {
        self.add_ripple(x, y, label, true, cx);
    }

    fn add_ripple(
        &mut self,
        x: f32,
        y: f32,
        label: Option<String>,
        agent: bool,
        cx: &mut Context<Phone>,
    ) {
        self.next += 1;
        let id = self.next;
        self.ripples.push(Ripple { id, x, y, label, agent });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(theme::motion::SWEEP).await;
            cx.background_executor().timer(theme::motion::SWEEP).await;
            let _ = this.update(cx, |phone, cx| {
                phone.screen.ripples.retain(|r| r.id != id);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Phone {
    /// Where the phone is drawn: centred together with the rail beside it.
    fn placed(&self) -> Option<Placed> {
        let picture = self.picture.as_ref()?;
        Some(place(
            self.screen.room(),
            picture.width as f32 / picture.height as f32,
            self.skin.is_some(),
        ))
    }

    /// Where the live picture is, and where a finger lands.
    fn shown_at(&self) -> Option<Bounds<Pixels>> {
        self.placed().map(|placed| placed.screen)
    }

    /// Where the pointer is on the picture, as shares of it. `None` beside it.
    fn place(&self, at: Point<Pixels>) -> Option<(f32, f32)> {
        let shown = self.shown_at()?;
        if !shown.contains(&at) && self.screen.finger != Finger::Pointer {
            return None;
        }
        let from = at - shown.origin;
        Some((
            (from.x / shown.size.width).clamp(0., 1.),
            (from.y / shown.size.height).clamp(0., 1.),
        ))
    }

    fn touch(&mut self, phase: &'static str, (x, y): (f32, f32)) {
        self.screen.at = (x, y);
        let Some(serial) = self.watching.clone() else {
            return;
        };
        // Unbounded: only the window closing can refuse it.
        let _ = self.screen.touches.try_send(Touch { serial, phase, x, y });
    }

    pub(super) fn lift(&mut self, phase: &'static str) {
        if self.screen.finger != Finger::Up {
            self.screen.finger = Finger::Up;
            self.screen.lift = None;
            self.touch(phase, self.screen.at);
        }
    }

    fn down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.place(event.position) else {
            return;
        };
        self.lift("up");
        window.focus(&self.screen.focus, cx);
        self.screen.finger = Finger::Pointer;
        self.screen.add_ripple(at.0, at.1, None, false, cx);
        self.touch("down", at);
        cx.notify();
    }

    fn moved(&mut self, event: &MouseMoveEvent, _: &mut Window, _: &mut Context<Self>) {
        if self.screen.finger != Finger::Pointer {
            return;
        }
        // The button came up somewhere that did not tell us.
        if event.pressed_button != Some(MouseButton::Left) {
            return self.lift("cancel");
        }
        if let Some(at) = self.place(event.position) {
            self.touch("move", at);
        }
    }

    /// The wheel as a finger: pressed where the pointer is, dragged by the
    /// wheel's distance, lifted a moment after the last notch.
    fn wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.place(event.position) else {
            return;
        };
        cx.stop_propagation();
        let height = self.screen.stage.size.height;
        let delta = event.delta.pixel_delta(window.line_height()).y;
        if self.screen.finger == Finger::Pointer || delta == px(0.) || height <= px(0.) {
            return;
        }
        if self.screen.finger == Finger::Up {
            let from = (at.0, at.1.clamp(EDGE * 2., 1. - EDGE * 2.));
            self.screen.wheel_from = from;
            self.screen.finger = Finger::Wheel;
            self.touch("down", from);
        }
        // Wheel down shows what is below: the finger moves up.
        let y = self.screen.at.1 + delta / height;
        if !(EDGE..=1. - EDGE).contains(&y) {
            // Out of room: lift at the limit and press again where the wheel
            // began, as a hand does on a long scroll.
            let limit = (self.screen.at.0, y.clamp(EDGE, 1. - EDGE));
            self.touch("move", limit);
            self.touch("up", limit);
            self.touch("down", self.screen.wheel_from);
        } else {
            self.touch("move", (self.screen.at.0, y));
        }
        self.screen.lift = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WHEEL_IDLE).await;
            let _ = this.update(cx, |phone, _| {
                if phone.screen.finger == Finger::Wheel {
                    phone.screen.finger = Finger::Up;
                    phone.touch("up", phone.screen.at);
                }
            });
        }));
    }

    fn type_text(&mut self, text: String) {
        let _ = self
            .screen
            .keys
            .try_send((self.watching.clone(), Key::Text(text)));
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let m = key.modifiers;
        if m.control && !m.alt && key.key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                self.type_text(text);
            }
            return cx.stop_propagation();
        }
        // Shortcuts stay the window's; characters arrive through the input
        // handler, which input methods use too.
        if m.control || m.platform || m.alt {
            return;
        }
        if let Some(name) = named(&key.key) {
            let _ = self
                .screen
                .keys
                .try_send((self.watching.clone(), Key::Named(vec![name])));
            cx.stop_propagation();
        }
    }

    pub(super) fn picture_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let gap = theme::get(cx).space.s3;
        let rail = self.rail(cx);
        let t = theme::get(cx);
        self.screen.rail = t.control.md.height + t.space.s1 * 2. + gap;
        self.size_watch(window, cx);
        let t = theme::get(cx);
        let veil = self.unavailable.clone().or_else(|| {
            if self.picture.is_none() {
                Some("Connecting…".into())
            } else {
                (self.stream == super::Stream::Reconnecting).then(|| "Reconnecting…".into())
            }
        });
        let shown = self
            .picture
            .as_ref()
            .map(|p| p.image.clone())
            .zip(self.placed());
        let origin = self.screen.stage.origin;
        let entity = cx.entity();
        let focus = self.screen.focus.clone();
        let before = self.screen.stage;
        let measure = canvas(
            move |bounds, _, cx| {
                if bounds != before {
                    let entity = entity.clone();
                    cx.defer(move |cx| {
                        entity.update(cx, |phone, cx| {
                            phone.screen.stage = bounds;
                            cx.notify();
                        });
                    });
                }
            },
            {
                let entity = cx.entity();
                move |bounds, _, window, cx| {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                }
            },
        )
        .size_full();
        let mut stage = div()
            .id("phone-screen")
            .debug_selector(|| "phone-screen".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .track_focus(&self.screen.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::down))
            .on_mouse_move(cx.listener(Self::moved))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|phone, _, _, _| phone.lift("up")),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|phone, _, _, _| phone.lift("cancel")),
            )
            .on_scroll(cx.listener(Self::wheel))
            .child(measure);
        // A device picture, placed over `at` in the stage.
        let device = |at: Bounds<Pixels>, image: &Arc<RenderImage>| {
            let from = at.origin - origin;
            div()
                .absolute()
                .left(from.x)
                .top(from.y)
                .w(at.size.width)
                .h(at.size.height)
                .child(img(ImageSource::Render(image.clone())).size_full())
        };
        let turned = |placed: &Placed| usize::from(placed.landscape);
        if let Some((image, placed)) = &shown {
            let at = placed.screen.origin - origin;
            let skin = self.skin.as_ref().filter(|_| placed.skin);
            if let Some(skin) = skin {
                stage = stage.child(
                    device(placed.device, &skin.frame[turned(placed)])
                        .debug_selector(|| "phone-skin".into()),
                );
            }
            // Under the skin's mask the glass has only its own small corners.
            let corner = if skin.is_some() { t.radius.sm } else { t.radius.lg };
            stage = stage.child(
                div()
                    .debug_selector(|| "phone-picture".into())
                    .absolute()
                    .left(at.x)
                    .top(at.y)
                    .w(placed.screen.size.width)
                    .h(placed.screen.size.height)
                    .rounded(corner)
                    .overflow_hidden()
                    .child(img(ImageSource::Render(image.clone())).size_full().rounded(corner)),
            );
            for ripple in &self.screen.ripples {
                let color = if ripple.agent {
                    t.color.added
                } else {
                    t.color.accent
                };
                let x = at.x + placed.screen.size.width * ripple.x;
                let y = at.y + placed.screen.size.height * ripple.y;
                let dot = t.control.sm.height;
                stage = stage.child(
                    div()
                        .absolute()
                        .left(x - dot / 2.)
                        .top(y - dot / 2.)
                        .size(dot)
                        .rounded(t.radius.pill)
                        .border_2()
                        .border_color(color),
                );
                if let Some(label) = &ripple.label {
                    stage = stage.child(
                        div()
                            .absolute()
                            .left(x + dot / 2.)
                            .top(y)
                            .px(t.space.s1)
                            .rounded(t.radius.sm)
                            .bg(t.color.popover)
                            .text_role(Role::Quiet, cx)
                            .child(format!("Tap · {label}")),
                    );
                }
            }
            if let Some(skin) = skin {
                stage = stage.child(device(placed.screen, &skin.mask[turned(placed)]));
            }
        }
        // Beside the phone; at the right edge while there is none.
        let left = shown
            .as_ref()
            .map(|(_, placed)| placed.device.right() - origin.x + gap);
        let beside = div().absolute().top_0().h_full().flex().items_center().child(rail);
        stage = stage.child(match left {
            Some(left) => beside.left(left),
            None => beside.right_0(),
        });
        if let Some(words) = veil {
            stage = stage.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(t.space.s4)
                    .text_role(Role::Name, cx)
                    .text_color(t.color.text_muted)
                    .child(words),
            );
        }
        stage.into_any_element()
    }
}

impl EntityInputHandler for Phone {
    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        None
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, _: &mut Context<Self>) {
        if !text.is_empty() {
            self.type_text(text.into());
        }
    }
    fn replace_and_mark_text_in_range(&mut self, _: Option<Range<usize>>, _: &str, _: Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) {}
    fn bounds_for_range(&mut self, _: Range<usize>, element: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        Some(element)
    }
    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

//! What floats over the window goes away: a hand-made menu, picker, list
//! beside a menu, card or popover. (Kit menus and popovers need nothing: the
//! theme closes them when the window is left.)
//!
//! ```ignore
//! if self.open {
//!     ui::floating("model-picker", cx.listener(..close..)).child(panel)
//! }
//! ui::floating_part("model-picker", trigger_button)   // counts as inside
//! ui::floating("effort-list", close).inside("model-picker").child(list)
//! ```
//!
//! It closes on a press outside every part of it, when the window is left or
//! minimized, on Escape (the newest layer first), and when another one opens
//! that is not inside it; focus then goes back where it was. Its bounds are
//! what counts as inside, so it is placed and sized itself
//! (`ui::floating(..).absolute().bottom_full().child(panel)`), never around a
//! child that places itself.

use std::rc::Rc;

use gpui_kit::*;

type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// One open floating thing, kept while it is drawn.
struct Layer {
    name: SharedString,
    inside: Option<SharedString>,
    close: Close,
    back: Option<FocusHandle>,
    _left: Subscription,
}

/// The newest last.
#[derive(Default)]
struct Open {
    layers: Vec<WeakEntity<Layer>>,
    /// Where each drawn part of a layer is.
    parts: Vec<(SharedString, WeakEntity<Part>)>,
    escape: Option<Subscription>,
}

impl Global for Open {}

#[derive(Default)]
struct Part {
    bounds: Bounds<Pixels>,
}

fn layers(cx: &mut App) -> Vec<Entity<Layer>> {
    let open = cx.default_global::<Open>();
    open.layers.retain(|layer| layer.upgrade().is_some());
    open.parts.retain(|(_, part)| part.upgrade().is_some());
    open.layers.iter().filter_map(WeakEntity::upgrade).collect()
}

/// Whether `layer` is `name` or sits somewhere inside it.
fn within(layer: &Entity<Layer>, name: &SharedString, all: &[Entity<Layer>], cx: &App) -> bool {
    let mut at = Some(layer.clone());
    for _ in 0..all.len() + 1 {
        let Some(here) = at else { return false };
        let here = here.read(cx);
        if here.name == *name {
            return true;
        }
        at = here
            .inside
            .as_ref()
            .and_then(|up| all.iter().find(|l| l.read(cx).name == *up).cloned());
    }
    false
}

/// Closes one layer and gives the keyboard back, unless it has a new place
/// since `held`: what was pressed took it, or `close` put it somewhere. (A
/// layer whose own field was focused before it was drawn remembers that
/// field, and focus on a field that is gone leaves every key dead.)
fn dismiss(layer: &Entity<Layer>, held: Option<FocusHandle>, window: &mut Window, cx: &mut App) {
    // Out of the list at once: the next Escape is for the one under it.
    let weak = layer.downgrade();
    cx.default_global::<Open>().layers.retain(|l| *l != weak);
    let (close, back) = {
        let layer = layer.read(cx);
        (layer.close.clone(), layer.back.clone())
    };
    close(window, cx);
    if window.focused(cx) == held {
        if let Some(back) = back {
            back.focus(window, cx);
        }
    }
}

fn watch_escape(cx: &mut App) {
    if cx.default_global::<Open>().escape.is_some() {
        return;
    }
    let watch = cx.intercept_keystrokes(|event, window, cx| {
        if event.keystroke.key != "escape" || event.keystroke.modifiers.modified() {
            return;
        }
        if let Some(top) = layers(cx).pop() {
            let held = window.focused(cx);
            dismiss(&top, held, window, cx);
            cx.stop_propagation();
        }
    });
    cx.global_mut::<Open>().escape = Some(watch);
}

/// Remembers where this part is, for as long as it is drawn.
fn part(name: SharedString, key: ElementId, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let kept = window.use_keyed_state(key, cx, |_, cx| {
        let weak = cx.weak_entity();
        cx.default_global::<Open>().parts.push((name, weak));
        Part::default()
    });
    canvas(
        move |bounds, _, cx| kept.update(cx, |part, _| part.bounds = bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

#[derive(IntoElement)]
pub struct Floating {
    name: SharedString,
    inside: Option<SharedString>,
    close: Close,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Styled for Floating {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The surface of something that floats. `close` must take it off the screen.
pub fn floating(
    name: impl Into<SharedString>,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> Floating {
    Floating {
        name: name.into(),
        inside: None,
        close: Rc::new(close),
        children: Vec::new(),
        style: StyleRefinement::default(),
    }
}

impl Floating {
    /// Opened from another floating thing, which therefore stays.
    pub fn inside(mut self, name: impl Into<SharedString>) -> Self {
        self.inside = Some(name.into());
        self
    }
}

impl ParentElement for Floating {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Floating {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        watch_escape(cx);
        let (name, inside, close) = (self.name.clone(), self.inside.clone(), self.close.clone());
        let key = ElementId::from(SharedString::from(format!("floating:{name}")));
        let layer = window.use_keyed_state(key, cx, |window, cx| {
            let back = window.focused(cx);
            let left = cx.observe_window_activation(window, |_, window, cx| {
                if !window.is_window_active() {
                    let this = cx.entity();
                    let held = window.focused(cx);
                    window.defer(cx, move |window, cx| dismiss(&this, held, window, cx));
                }
            });
            // Only one at a time, but for what this one was opened from.
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                let all = layers(cx);
                let own: Vec<SharedString> = all
                    .iter()
                    .filter(|other| within(&this, &other.read(cx).name, &all, cx))
                    .map(|other| other.read(cx).name.clone())
                    .collect();
                for other in &all {
                    if *other != this && !own.contains(&other.read(cx).name) {
                        let held = window.focused(cx);
                        dismiss(other, held, window, cx);
                    }
                }
            });
            let weak = cx.weak_entity();
            cx.default_global::<Open>().layers.push(weak);
            Layer {
                name,
                inside,
                close,
                back,
                _left: left,
            }
        });
        layer.update(cx, |layer, _| layer.close = self.close);

        let outside = {
            let layer = layer.downgrade();
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let Some(layer) = layer.upgrade() else { return };
                        let all = layers(cx);
                        if !all.contains(&layer) {
                            return;
                        }
                        let name = layer.read(cx).name.clone();
                        // Its own parts, and those of what is inside it.
                        let ours: Vec<SharedString> = all
                            .iter()
                            .filter(|other| within(other, &name, &all, cx))
                            .map(|other| other.read(cx).name.clone())
                            .collect();
                        let pressed = cx.global::<Open>().parts.iter().any(|(owner, part)| {
                            ours.contains(owner)
                                && part
                                    .upgrade()
                                    .is_some_and(|p| p.read(cx).bounds.contains(&event.position))
                        });
                        if !pressed {
                            let held = window.focused(cx);
                            window.defer(cx, move |window, cx| dismiss(&layer, held, window, cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        };

        let own = part(
            self.name.clone(),
            SharedString::from(format!("floating-surface:{}", self.name)).into(),
            window,
            cx,
        );
        // Relative unless the owner placed it.
        let mut surface = div().relative();
        surface.style().refine(&self.style);
        surface.children(self.children).child(own).child(outside)
    }
}

/// Something that counts as part of a floating thing though it is drawn apart
/// from it: the button that opened it.
#[derive(IntoElement)]
pub struct FloatingPart {
    name: SharedString,
    child: AnyElement,
}

pub fn floating_part(name: impl Into<SharedString>, child: impl IntoElement) -> FloatingPart {
    FloatingPart {
        name: name.into(),
        child: child.into_any_element(),
    }
}

impl RenderOnce for FloatingPart {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let own = part(
            self.name.clone(),
            SharedString::from(format!("floating-part:{}", self.name)).into(),
            window,
            cx,
        );
        div().relative().child(self.child).child(own)
    }
}

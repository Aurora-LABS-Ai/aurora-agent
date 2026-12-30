//! The page as a picture in the window: everything a person does to it.
pub mod hand;
mod keys;
mod menu;
mod requests;

use crate::engine::{Cursor, Page, PageEvent};
use crate::tab::web::HandAct;
use aurora_theme as theme;
use cef::MouseButtonType;
use gpui_kit::*;
use smallvec::smallvec;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// Chooses files for a page: `(several, folder)` to the chosen paths.
pub type Chooser = Rc<dyn Fn(bool, bool, &mut App) -> Task<Vec<PathBuf>>>;

/// The kit binds Tab to "next control"; inside a page Tab belongs to the page.
pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("tab", NoAction, Some(CONTEXT)), KeyBinding::new("shift-tab", NoAction, Some(CONTEXT))]);
}

const CONTEXT: &str = "BrowserPage";

pub struct Surface {
    pub page: Page,
    /// Whether the tab is the selected one. A tab that is not selected is not
    /// drawn; Chromium is not told, so the page carries on.
    pub shown: bool,
    /// A device's size in layout pixels; the picture is shrunk to fit.
    pub device: Option<(i32, i32)>,
    /// Rounds the picture inside a device's frame.
    pub corner: Option<Pixels>,
    /// A design, not a web page: its menu has nothing of a browser's.
    pub plain: bool,
    /// Where downloads are saved once the person says yes.
    pub downloads: PathBuf,
    pub chooser: Chooser,
    focus: FocusHandle,
    picture: Option<Arc<RenderImage>>,
    drawn: u64,
    /// The space given, and where the picture sits in it with its shrink.
    bounds: Bounds<Pixels>,
    /// The room kept around a page of a chosen size.
    inset: Pixels,
    cursor: Cursor,
    composing: Option<usize>,
    caret: (i32, i32, i32),
    menu: Option<menu::Open>,
    /// When each new picture was handed to GPUI, while someone is measuring.
    pub drawn_at: Option<Vec<std::time::Instant>>,
    _events: Task<()>,
    _paints: Task<()>,
    had_focus: bool,
    /// The agent's pointer, while its turn works on this page.
    hand: Option<hand::Hand>,
    /// Counts the seconds beside it, and takes it away when nothing more came.
    _hand: Task<()>,
}

/// A pointer the agent has not used for this long goes: the end of its turn was
/// not heard, or it is busy elsewhere.
const HAND_STAYS: std::time::Duration = std::time::Duration::from_secs(300); // theme-exempt: a safety limit, not motion
const HAND_TICK: std::time::Duration = std::time::Duration::from_secs(1); // theme-exempt: a clock's second

impl EventEmitter<PageEvent> for Surface {}

impl Focusable for Surface {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Where a page of `page` size goes in `area`: never enlarged, shrunk until
/// both sides fit inside the inset, centred both ways. Also the shrink.
fn fit(area: Bounds<Pixels>, page: Size<Pixels>, inset: Pixels) -> (Bounds<Pixels>, f32) {
    let room = |side: Pixels| (side - inset * 2.).max(px(1.)); // theme-exempt: never a room of nothing
    let shrink = (room(area.size.width) / page.width).min(room(area.size.height) / page.height).min(1.).max(0.01);
    let shown = size(page.width * shrink, page.height * shrink);
    let origin = point(
        area.origin.x + (area.size.width - shown.width) / 2.,
        area.origin.y + (area.size.height - shown.height) / 2.,
    );
    (Bounds::new(origin, shown), shrink)
}

fn prompt(many: bool, folder: bool, cx: &mut App) -> Task<Vec<PathBuf>> {
    let chosen = cx.prompt_for_paths(PathPromptOptions { files: !folder, directories: folder, multiple: many, prompt: None });
    cx.spawn(async move |_| chosen.await.ok().and_then(Result::ok).flatten().unwrap_or_default())
}

impl Surface {
    pub fn new(
        page: Page,
        painted: async_channel::Receiver<()>,
        events: async_channel::Receiver<PageEvent>,
        downloads: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let paints = cx.spawn(async move |this, cx| {
            while painted.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let listen = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update_in(cx, |this, window, cx| this.happened(event, window, cx)).is_err() {
                    break;
                }
            }
        });
        let focus = cx.focus_handle();
        page.attend();
        Self {
            page,
            shown: true,
            device: None,
            corner: None,
            plain: false,
            downloads,
            chooser: Rc::new(prompt),
            focus,
            picture: None,
            drawn: 0,
            bounds: Bounds::default(),
            inset: px(0.), // theme-exempt: set from the theme as soon as it draws
            cursor: Cursor::Arrow,
            composing: None,
            caret: (0, 0, 0),
            menu: None,
            drawn_at: None,
            _events: listen,
            _paints: paints,
            had_focus: false,
            hand: None,
            _hand: Task::ready(()),
        }
    }

    /// The page's own size, in layout pixels.
    fn page_size(&self) -> (f32, f32) {
        self.device.map_or_else(
            || (f32::from(self.bounds.size.width), f32::from(self.bounds.size.height)),
            |(width, height)| (width as f32, height as f32),
        )
    }

    pub fn hand_act(&mut self, act: HandAct, cx: &mut Context<Self>) {
        let now = std::time::Instant::now();
        let fresh = || hand::Hand::new(now);
        match act {
            HandAct::Leave => {
                self.hand = None;
                self._hand = Task::ready(());
            }
            HandAct::Go { to, press, takes, words } => {
                let hand = self.hand.get_or_insert_with(fresh);
                hand.go(to, press, takes, now);
                hand.say(words, hand::Shape::Arrow, now);
            }
            HandAct::Say { words, shape } => self.hand.get_or_insert_with(fresh).say(words, shape, now),
        }
        if self.hand.is_some() {
            self._hand = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(HAND_TICK).await;
                    let gone = this.update(cx, |this, cx| {
                        if now.elapsed() >= HAND_STAYS {
                            this.hand = None;
                        }
                        cx.notify();
                        this.hand.is_none()
                    });
                    if gone.unwrap_or(true) {
                        break;
                    }
                }
            });
        }
        cx.notify();
    }

    /// The pointer's layer, over the picture.
    fn hand_layer(&mut self, window: &mut Window, cx: &App) -> Option<AnyElement> {
        let (page_wide, page_high) = self.page_size();
        // Not laid out yet: the middle of nothing is a corner.
        if page_wide < 1. || page_high < 1. {
            return None;
        }
        let (place, shrink) = self.placed();
        let (origin, room) = (self.bounds.origin, self.bounds.size);
        let picture = self.picture.clone();
        let hand = self.hand.as_mut()?;
        // Asked for before the page had a size: it stands in the middle.
        hand.stand((page_wide * 0.5, page_high * 0.42));
        let (x, y) = hand.at(std::time::Instant::now());
        let light = picture.as_ref().filter(|_| page_wide > 0.).and_then(|picture| {
            // The picture's own pixels, against the page's.
            let size = picture.size(0);
            let (wide, high) = (size.width.0 as u32, size.height.0 as u32);
            let scale = wide as f32 / page_wide;
            hand::light(picture.as_bytes(0)?, wide, high, (x * scale, y * scale))
        });
        let place = move |(x, y): hand::Spot| place.origin - origin + point(px(x * shrink), px(y * shrink));
        Some(hand.element(light, place, room, window, cx))
    }

    fn happened(&mut self, event: PageEvent, window: &mut Window, cx: &mut Context<Self>) {
        match &event {
            PageEvent::Cursor(cursor) => {
                if self.cursor != *cursor {
                    self.cursor = *cursor;
                    cx.notify();
                }
            }
            PageEvent::Caret { x, y, height } => self.caret = (*x, *y, *height),
            PageEvent::ContextMenu(asked) => self.open_menu(asked.clone(), window, cx),
            PageEvent::FileDialog { id, many, folder } => self.choose_files(*id, *many, *folder, cx),
            PageEvent::Download { id, name, url } => self.ask_download(*id, name.clone(), url.clone(), window, cx),
            PageEvent::LeaveFocus { forward } => {
                if *forward {
                    window.focus_next(cx);
                } else {
                    window.focus_prev(cx);
                }
            }
            _ => {}
        }
        cx.emit(event);
    }

    /// Turn the newest painted bytes into a picture GPUI can draw, dropping the
    /// one before it from the atlas.
    fn refresh(&mut self, window: &mut Window) {
        let paints = self.page.paints();
        if paints == self.drawn {
            return;
        }
        let frame = self.page.take_frame();
        if frame.bytes.is_empty() {
            return;
        }
        let Some(buffer) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bytes) else { return; };
        // GPUI reads these bytes as blue, green, red, alpha, which is what CEF gave.
        let next = Arc::new(RenderImage::new(smallvec![image::Frame::new(buffer)]));
        if let Some(old) = self.picture.replace(next) {
            if let Err(error) = window.drop_image(old) {
                eprintln!("browser: the old picture was not dropped: {error}");
            }
        }
        self.drawn = paints;
        if let Some(times) = &mut self.drawn_at {
            times.push(std::time::Instant::now());
        }
    }

    /// Where the picture is in the window, and how much it is shrunk.
    fn placed(&self) -> (Bounds<Pixels>, f32) {
        let Some((width, height)) = self.device else { return (self.bounds, 1.) };
        // A device's screen is given exactly; a size the agent chose sits on
        // the stage with room around it (today's `placeAgentFrame`).
        let inset = if self.corner.is_some() { px(0.) } else { self.inset }; // theme-exempt: no room inside a frame
        fit(self.bounds, size(px(width as f32), px(height as f32)), inset)
    }

    /// A window position as the page's own layout pixels.
    pub fn page_point(&self, at: Point<Pixels>) -> (i32, i32) {
        let (place, shrink) = self.placed();
        let local = at - place.origin;
        ((f32::from(local.x) / shrink) as i32, (f32::from(local.y) / shrink) as i32)
    }

    /// The other way round: a page position in the window.
    pub fn window_point(&self, x: i32, y: i32) -> Point<Pixels> {
        let (place, shrink) = self.placed();
        place.origin + point(px(x as f32 * shrink), px(y as f32 * shrink))
    }

    fn button(button: MouseButton) -> Option<MouseButtonType> {
        match button {
            MouseButton::Left => Some(MouseButtonType::LEFT),
            MouseButton::Middle => Some(MouseButtonType::MIDDLE),
            MouseButton::Right => Some(MouseButtonType::RIGHT),
            _ => None,
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.menu = None;
        let (x, y) = self.page_point(e.position);
        if let Some(button) = Self::button(e.button) {
            self.page.mouse_button(x, y, keys::flags(e.modifiers, None), button, false, e.click_count as i32);
        }
        cx.notify();
    }

    fn mouse_up(&mut self, e: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        let (x, y) = self.page_point(e.position);
        if self.page.dragging() {
            self.page.drop_drag(x, y);
        }
        if let Some(button) = Self::button(e.button) {
            self.page.mouse_button(x, y, keys::flags(e.modifiers, None), button, true, e.click_count as i32);
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, _: &mut Context<Self>) {
        let (x, y) = self.page_point(e.position);
        self.page.mouse_move(x, y, keys::flags(e.modifiers, e.pressed_button));
    }

    fn scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = self.page_point(e.position);
        let by = e.delta.pixel_delta(window.line_height());
        // Ctrl and the wheel is a browser's zoom. A design has none: Chromium
        // keeps it for every other design too, with nothing that shows it.
        let mut held = e.modifiers;
        held.control &= !self.plain;
        self.page.wheel(x, y, f32::from(by.x) as i32, f32::from(by.y) as i32, keys::flags(held, None));
        cx.stop_propagation();
    }
}

impl Render for Surface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        if !self.shown {
            return div().size_full().bg(t.color.rail).into_any_element();
        }
        // Read each frame: GPUI's focus events are silent in a window that is
        // not in front, and Chromium drops text while it thinks it has no keyboard.
        let focused = self.focus.is_focused(window);
        if focused != self.had_focus && self.page.ready() {
            self.had_focus = focused;
            self.page.focus(focused);
        }
        self.refresh(window);
        self.inset = t.space.s4;
        let page = self.page.clone();
        let device = self.device;
        let previous = self.bounds;
        let weak = cx.weak_entity();
        let entity = cx.entity();
        let focus = self.focus.clone();
        let measure = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                let (width, height) = device.unwrap_or((f32::from(bounds.size.width) as i32, f32::from(bounds.size.height) as i32));
                page.resize(width, height, scale);
                if bounds != previous {
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |view, cx| {
                            view.bounds = bounds;
                            cx.notify();
                        });
                    });
                }
                bounds
            },
            // Where typed and composed text goes while the page has the keyboard.
            move |_, bounds, window, cx| window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx),
        )
        .absolute()
        .size_full();
        let (place, _) = self.placed();
        let origin = self.bounds.origin;
        let mut root = div()
            .id("page")
            .debug_selector(|| "page".into())
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(keys::cursor(self.cursor))
            .child(measure)
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up));
        if let Some(picture) = &self.picture {
            let image = img(ImageSource::Render(picture.clone())).rounded(self.corner.unwrap_or(t.radius.lg));
            root = root.child(match self.device {
                None => image.size_full(),
                Some(_) => image.absolute().left(place.origin.x - origin.x).top(place.origin.y - origin.y)
                    .w(place.size.width).h(place.size.height),
            });
        }
        root = root.children(self.hand_layer(window, cx));
        if let Some(menu) = &self.menu {
            root = root.child(menu.element());
        }
        root.into_any_element()
    }
}

#[cfg(test)]
mod tests;

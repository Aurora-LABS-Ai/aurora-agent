//! Mini: one chat in a small window that stays on top of everything
//! (`Documents/aurora-mini-window-designs.html`, 4, "One line until it
//! matters"). One line while Aurora works; it opens by itself for the reply or
//! a question and never takes the keyboard when it does.
//!
//! It knows no engine: whoever opens it hands over the chat's own transcript
//! and prompts, says how the chat stands ([`Now`]), and does what
//! [`MiniEvent`] asks.

mod place;
mod view;

use std::path::PathBuf;
use std::time::Instant;

use aurora_theme as theme;
use aurora_transcript::{PromptAnswer, PromptDock, TranscriptView};
use aurora_ui::{InputEvent, TextareaState};
use gpui_kit::*;

use place::{Rect, Spot};

/// The place, in the window's own folder.
pub const FILE: &str = "mini-window.json";

/// How the chat stands, as far as only its owner can tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub title: SharedString,
    /// A turn runs, or a message is on its way.
    pub working: bool,
    /// What the turn is doing.
    pub doing: Option<SharedString>,
    /// How long it has.
    pub clock: Option<SharedString>,
    /// A message can be sent.
    pub ready: bool,
    /// What went wrong, or why nothing can be sent.
    pub problem: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MiniEvent {
    Send(String),
    /// Back to the whole window.
    Expand,
    Close,
    /// The reply is on screen.
    Read,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Working,
    Asking,
    Rest,
}

/// A change of height under way.
#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    since: Instant,
    long: bool,
}

pub struct Mini {
    transcript: Entity<TranscriptView>,
    prompts: Entity<PromptDock>,
    now: Now,
    stage: Stage,
    /// Counts the stages, so each one's arrival is an animation of its own.
    turn: usize,
    folded: bool,
    /// The message box is open.
    writing: bool,
    /// The running turn was sent from here, and stays open to show it.
    sent_here: bool,
    /// This reply came while the window was open: it arrives.
    arrived: bool,
    words: Entity<TextareaState>,
    scroll: ScrollHandle,
    /// Where the pointer went down on the title or the line.
    held: Option<Point<Pixels>>,
    /// That press became a pull.
    carried: bool,
    keep: Option<PathBuf>,
    spot: Option<Spot>,
    /// The height drawn, and the height the window has now.
    height: f32,
    shown: f32,
    glide: Option<Glide>,
    mover: Option<Task<()>>,
    /// Where it was last put, to tell the person's own moves.
    put: Rect,
    scale: f32,
    dressed: Option<Rgba>,
    in_front: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<MiniEvent> for Mini {}

/// Open it without the keyboard. `keep` is the folder its place is kept in;
/// the first time it stands in the corner of the screen `near` is on. `build`
/// makes the chat's parts in the new window.
pub fn open(
    keep: Option<PathBuf>,
    near: Option<&Window>,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> (Entity<TranscriptView>, Entity<PromptDock>, Now) + 'static,
) -> Task<Result<(AnyWindowHandle, Entity<Mini>)>> {
    let keep = keep.map(|folder| folder.join(FILE));
    let line = theme::get(cx).control.md.height;
    #[cfg(target_os = "windows")]
    let screen = near.and_then(place::Hand::of).map(place::Hand::screen);
    #[cfg(not(target_os = "windows"))]
    let screen: Option<Rect> = near.map(|_| Rect::default());
    let options = WindowOptions {
        kind: WindowKind::PopUp,
        window_bounds: Some(WindowBounds::centered(None, size(theme::MINI_WIDTH, line), cx)),
        // Shown once its height is known, at its place.
        show: false,
        focus: false,
        is_resizable: false,
        is_minimizable: false,
        titlebar: Some(TitlebarOptions { appears_transparent: true, ..Default::default() }),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        let (transcript, prompts, now) = build(window, cx);
        cx.new(|cx| Mini::new(transcript, prompts, now, keep, screen, window, cx))
    })
}

impl Mini {
    #[allow(clippy::too_many_arguments)]
    fn new(
        transcript: Entity<TranscriptView>,
        prompts: Entity<PromptDock>,
        now: Now,
        keep: Option<PathBuf>,
        screen: Option<Rect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        prompts.update(cx, |dock, _| dock.set_compact());
        let words = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .submit_on_enter(true)
                .placeholder("Message Aurora")
        });
        let scale = window.scale_factor();
        let real = |v: Pixels| (f32::from(v) * scale).round() as i32;
        let spot = keep.as_deref().and_then(Spot::read).or_else(|| {
            screen.map(|screen| Spot::first(screen, real(theme::MINI_WIDTH), real(theme::MINI_MARGIN)))
        });
        let subscriptions = vec![
            cx.subscribe_in(&words, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.observe(&transcript, |this, _, cx| this.follow(cx)),
            cx.observe(&prompts, |this, _, cx| this.follow(cx)),
            // Answered: the turn goes on, as one line again.
            cx.subscribe(&prompts, |this, _, _: &PromptAnswer, cx| {
                this.sent_here = false;
                cx.notify();
            }),
            cx.observe_window_bounds(window, |this, window, cx| this.moved(window, cx)),
            cx.observe_window_activation(window, |this, window, _| {
                this.in_front = window.is_window_active();
            }),
        ];
        let mut mini = Self {
            transcript,
            prompts,
            now,
            stage: Stage::Rest,
            turn: 0,
            folded: false,
            writing: false,
            sent_here: false,
            arrived: false,
            words,
            scroll: ScrollHandle::new(),
            held: None,
            carried: false,
            keep,
            spot,
            height: 0.,
            shown: 0.,
            glide: None,
            mover: None,
            put: Rect::default(),
            scale,
            dressed: None,
            in_front: false,
            _subscriptions: subscriptions,
        };
        mini.follow(cx);
        mini.arrived = false;
        mini
    }

    pub fn set_now(&mut self, now: Now, cx: &mut Context<Self>) {
        if self.now != now {
            self.now = now;
            self.follow(cx);
        }
    }

    /// Something is typed that has not been sent: the chat is not woken now.
    pub fn is_writing(&self, cx: &App) -> bool {
        !self.words.read(cx).value().trim().is_empty()
    }

    /// The words in the box, for whoever takes the chat over from here.
    pub fn unsent(&self, cx: &App) -> String {
        self.words.read(cx).value().trim().to_string()
    }

    /// A message was refused: its words go back into the box.
    pub fn give_back(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_writing(cx) {
            self.words.update(cx, |words, cx| words.set_value(text.to_string(), window, cx));
        }
        self.writing = true;
        cx.notify();
    }

    /// Whether the person is in this window now.
    pub fn is_in_front(&self) -> bool {
        self.in_front
    }

    fn stage_now(&self, cx: &App) -> Stage {
        if self.prompts.read(cx).is_waiting() {
            Stage::Asking
        } else if self.now.working || self.transcript.read(cx).is_asking() {
            Stage::Working
        } else {
            Stage::Rest
        }
    }

    /// The chat changed. A new stage decides whether it is open: one line while
    /// Aurora works, open for a question and for the reply.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let stage = self.stage_now(cx);
        if stage != self.stage {
            self.stage = stage;
            self.turn += 1;
            self.folded = stage == Stage::Working && !self.sent_here;
            if stage == Stage::Rest {
                self.sent_here = false;
                self.arrived = true;
                self.writing = self.is_writing(cx);
                self.scroll.set_offset(point(px(0.), px(0.)));
                cx.emit(MiniEvent::Read);
            }
        }
        cx.notify();
    }

    fn fold(&mut self, folded: bool, cx: &mut Context<Self>) {
        self.folded = folded;
        // Folded and opened by hand, the words are simply there.
        self.arrived = false;
        if !folded && self.stage == Stage::Rest {
            cx.emit(MiniEvent::Read);
        }
        cx.notify();
    }

    fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.writing = true;
        let handle = self.words.focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn can_send(&self, cx: &App) -> bool {
        self.stage == Stage::Rest && self.now.ready && self.is_writing(cx)
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_send(cx) {
            return;
        }
        let text = self.unsent(cx);
        self.words.update(cx, |words, cx| words.set_value("", window, cx));
        self.writing = false;
        self.sent_here = true;
        cx.emit(MiniEvent::Send(text));
        cx.notify();
    }

    /// The window's own height was laid out.
    fn measured(&mut self, height: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let height = f32::from(height).ceil();
        if height == self.height {
            return;
        }
        let first = self.height == 0.;
        // A line more in the box is followed quickly, a change of what is shown
        // is a movement.
        let line = f32::from(theme::get(cx).control.md.height);
        let long = (height - self.shown).abs() > line * 1.5;
        self.height = height;
        self.glide = (!first && !theme::get(cx).reduce_motion).then(|| Glide {
            from: self.shown,
            since: Instant::now(),
            long,
        });
        self.go(window, cx);
    }

    /// The height at this moment, and whether it is the last.
    fn step(&mut self) -> (f32, bool) {
        if let Some(glide) = self.glide {
            let length = if glide.long { theme::motion::SWEEP } else { theme::motion::FAST };
            let t = glide.since.elapsed().as_secs_f32() / length.as_secs_f32();
            if t < 1. {
                let t = theme::motion::ENTER.at(t);
                return (glide.from + (self.height - glide.from) * t, false);
            }
        }
        self.glide = None;
        (self.height, true)
    }

    /// Bring the window to its height, a step in every frame. One mover at a
    /// time: a new height only changes where the running one is going.
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mover.is_some() {
            return;
        }
        #[cfg(target_os = "windows")]
        if let Some(hand) = place::Hand::of(window) {
            self.mover = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    let Ok(Some((rect, last))) = this.update_in(cx, |this, window, _| this.next(hand, window))
                    else {
                        break;
                    };
                    // Out here the app is free: the window hears its new size
                    // at once and draws it.
                    hand.put(rect);
                    if last {
                        break;
                    }
                    let (told, frame) = async_channel::bounded::<()>(1);
                    let asked = this.update_in(cx, |_, window, _| {
                        window.on_next_frame(move |_, _| {
                            let _ = told.try_send(());
                        })
                    });
                    if asked.is_err() || frame.recv().await.is_err() {
                        break;
                    }
                }
                // Fails only once the window is gone.
                let _ = this.update_in(cx, |this, window, cx| {
                    this.put = hand.rect();
                    this.mover = None;
                    if this.shown != this.height {
                        this.go(window, cx);
                    }
                });
            }));
            return;
        }
        // A test's window has no place on a screen, only a size.
        let to = size(theme::MINI_WIDTH, px(self.height));
        cx.defer_in(window, move |_, window, _| window.resize(to));
        self.glide = None;
        self.shown = self.height;
    }

    #[cfg(target_os = "windows")]
    fn next(&mut self, hand: place::Hand, window: &Window) -> Option<(Rect, bool)> {
        self.scale = window.scale_factor();
        let (height, last) = self.step();
        self.shown = height;
        let real = |v: f32| (v * self.scale).round() as i32;
        let frame = hand.frame();
        let width = real(f32::from(theme::MINI_WIDTH)) + frame.0;
        let spot = *self
            .spot
            .get_or_insert_with(|| Spot::first(hand.screen(), width, real(f32::from(theme::MINI_MARGIN))));
        let screen = place::Hand::screen_of(spot, width);
        Some((spot.rect(width, real(height) + frame.1, screen), last))
    }

    /// The window is somewhere else: put there by the person, unless this
    /// view is moving it. That is its place from now on.
    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "windows")]
        {
            let Some(hand) = place::Hand::of(window) else { return };
            let rect = hand.rect();
            if self.mover.is_some() || self.height == 0. || rect == self.put {
                return;
            }
            self.put = rect;
            let spot = Spot::of(rect, hand.screen());
            self.spot = Some(spot);
            if let Some(Err(error)) = self.keep.as_deref().map(|file| spot.write(file)) {
                eprintln!("the small window's place was not saved: {error}");
            }
            // Onto a screen of another scale: the same size, in its pixels.
            if self.scale != window.scale_factor() {
                self.go(window, cx);
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = (window, cx);
    }

    /// For tests: folded, the message box open, the height last laid out.
    #[doc(hidden)]
    pub fn standing(&self) -> (bool, bool, f32) {
        (self.folded, self.writing, self.height)
    }
}

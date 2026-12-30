//! The agent's pointer on a page: where it works, for as long as it works.
//!
//! Today's window draws a pointer inside the page for the moment of a click.
//! Here the page is a picture, so the pointer is drawn over it by the window:
//! it stays through a navigation, no page can see or block it, and no
//! screenshot can hold it. It stands on the page for the whole turn, sweeps to
//! what it is about to press, and says beside it what the agent is doing.
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, Instant};

/// A place on the page, in its layout pixels.
pub type Spot = (f32, f32);

const NOWHERE: Spot = (-1.0, -1.0);

/// How long the pointer takes from one place to another. The tool that presses
/// waits this long, so the press lands as the pointer does.
pub fn sweep(from: Spot, to: Spot) -> Duration {
    let far = (to.0 - from.0).hypot(to.1 - from.1);
    if far < 1.0 {
        return Duration::ZERO;
    }
    let ms = Duration::from_millis((240.0 + far * 0.45) as u64); // theme-exempt: longer for a longer way
    ms.clamp(theme::motion::HAND_MIN, theme::motion::HAND_MAX)
}

/// Where it is at `t` (0..1) of the way: a hand swings, it does not slide along
/// a ruler. The way bows downwards, most in the middle.
fn along(from: Spot, to: Spot, t: f32) -> Spot {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let far = dx.hypot(dy);
    if far < 1.0 {
        return to;
    }
    let side = if dx < 0.0 { -1.0 } else { 1.0 };
    let bow = (far * 0.16).min(90.0) * 4.0 * t * (1.0 - t); // theme-exempt: the way's shape in the page's pixels
    (from.0 + dx * t - dy / far * side * bow, from.1 + dy * t + dx / far * side * bow)
}

/// What it looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// On its way, pressing, or resting on something.
    Arrow,
    /// Scrolling: a mouse with its wheel turning.
    Wheel,
    /// Reading or thinking: nothing is being pointed at.
    Dots,
}

pub struct Hand {
    from: Spot,
    to: Spot,
    left: Instant,
    takes: Duration,
    press: bool,
    shape: Shape,
    words: SharedString,
    since: Instant,
    /// The page under it is dark.
    dark: bool,
}

impl Hand {
    /// It has no place yet: [`stand`](Self::stand) or the first [`go`](Self::go)
    /// gives it one, with nothing to sweep from.
    pub fn new(now: Instant) -> Self {
        Self {
            from: NOWHERE,
            to: NOWHERE,
            left: now,
            takes: Duration::ZERO,
            press: false,
            shape: Shape::Dots,
            words: SharedString::default(),
            since: now,
            dark: false,
        }
    }

    pub fn at(&self, now: Instant) -> Spot {
        if self.takes.is_zero() {
            return self.to;
        }
        let t = now.saturating_duration_since(self.left).as_secs_f32() / self.takes.as_secs_f32();
        along(self.from, self.to, theme::motion::STANDARD.at(t))
    }

    pub fn stand(&mut self, at: Spot) {
        if self.to == NOWHERE {
            (self.from, self.to) = (at, at);
        }
    }

    pub fn go(&mut self, to: Spot, press: bool, takes: Duration, now: Instant) {
        self.stand(to);
        self.from = self.at(now);
        (self.to, self.press, self.takes, self.left) = (to, press, takes, now);
        self.shape = Shape::Arrow;
    }

    /// Say what is being done. Anything but a pointer keeps its place.
    pub fn say(&mut self, words: impl Into<SharedString>, shape: Shape, now: Instant) {
        let words = words.into();
        if words != self.words {
            (self.words, self.since) = (words, now);
        }
        self.shape = shape;
    }

    /// How far the press's ring has spread, `None` before it lands and after.
    fn ring(&self, now: Instant) -> Option<f32> {
        let landed = now.checked_duration_since(self.left + self.takes)?;
        let t = landed.as_secs_f32() / theme::motion::HAND_RING.as_secs_f32();
        (self.press && t < 1.0).then_some(t)
    }

    fn moving(&self, now: Instant) -> bool {
        now < self.left + self.takes || self.ring(now).is_some()
    }

    /// "Thinking 12s": how long, once it is long enough to wonder.
    fn label(&self, now: Instant) -> (SharedString, Option<String>) {
        let secs = now.saturating_duration_since(self.since).as_secs();
        let long = self.shape == Shape::Dots && secs >= 3;
        (self.words.clone(), long.then(|| if secs < 60 { format!("{secs}s") } else { format!("{}m {:02}s", secs / 60, secs % 60) }))
    }
}

/// How light a BGRA picture is around a place, 0 to 1.
pub fn light(bytes: &[u8], width: u32, height: u32, at: (f32, f32)) -> Option<f32> {
    if width == 0 || height == 0 || bytes.len() < width as usize * height as usize * 4 {
        return None;
    }
    let (mut sum, mut count) = (0.0, 0.0);
    // Where the label stands: to the right of the pointer, and a little below.
    for row in 0..5 {
        for column in 0..12 {
            let x = (at.0 + column as f32 * 16.0).clamp(0.0, width as f32 - 1.0) as usize; // theme-exempt: samples in the picture's pixels
            let y = (at.1 + row as f32 * 8.0).clamp(0.0, height as f32 - 1.0) as usize; // theme-exempt: samples in the picture's pixels
            let p = (y * width as usize + x) * 4;
            sum += (0.114 * bytes[p] as f32 + 0.587 * bytes[p + 1] as f32 + 0.299 * bytes[p + 2] as f32) / 255.0;
            count += 1.0;
        }
    }
    Some(sum / count)
}

/// The arrow with its tip at the element's corner, on a 24 unit box.
fn arrow(fill: Hsla, edge: Hsla, scale: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let unit = f32::from(bounds.size.width) / 24.0 * scale;
            let at = |x: f32, y: f32| bounds.origin + point(px(x * unit), px(y * unit));
            let outline = |mut path: PathBuilder| {
                path.move_to(at(1.5, 1.5));
                path.line_to(at(8.2, 21.0));
                path.line_to(at(11.4, 12.6));
                path.line_to(at(19.8, 9.2));
                path.close();
                path.build()
            };
            let round = |wide: f32| {
                let mut path = PathBuilder::stroke(px(wide * unit));
                path.style = PathStyle::Stroke(StrokeOptions {
                    line_width: wide * unit,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    miter_limit: 4.,
                });
                path
            };
            // A faint shade, a clear edge, then the arrow itself.
            for (path, color) in [
                (outline(round(6.0)), black().opacity(theme::opacity::HAND_SHADE)),
                (outline(round(3.6)), edge),
                (outline(round(1.2)), fill),
                (outline(PathBuilder::fill()), fill),
            ] {
                match path {
                    Ok(path) => window.paint_path(path, color),
                    Err(error) => eprintln!("browser: could not draw the agent's pointer: {error}"),
                }
            }
        },
    )
    .size(theme::icon::XL)
}

/// The scroll mouse: a pill with a wheel that runs down it.
fn wheel(ink: theme::OnPage, still: bool) -> AnyElement {
    let (wide, tall, dot) = (theme::icon::SM, theme::icon::LG + theme::stroke::HAIRLINE * 4.0, theme::stroke::HAIRLINE * 2.0);
    let body = div().relative().w(wide).h(tall).rounded(wide).bg(ink.fill).border(theme::stroke::HAIRLINE).border_color(ink.quiet);
    let mark = move |t: f32| {
        div()
            .absolute()
            .left((wide - dot) / 2.0 - theme::stroke::HAIRLINE)
            .top(dot * 1.5 + tall * 0.3 * t)
            .w(dot)
            .h(dot * 2.0)
            .rounded(dot)
            .bg(ink.text.opacity(1.0 - t * 0.8))
    };
    if still {
        return body.child(mark(0.0)).into_any_element();
    }
    body.with_animation("agent-wheel", Animation::new(theme::motion::MATRIX / 2).repeat(), move |body, t| body.child(mark(t)))
        .into_any_element()
}

impl Hand {
    /// Everything of it, in a layer over the page. `place` turns a spot on the
    /// page into one in the layer; `room` is the layer's size.
    pub fn element(&mut self, light: Option<f32>, place: impl Fn(Spot) -> Point<Pixels>, room: Size<Pixels>, window: &mut Window, cx: &App) -> AnyElement {
        let now = Instant::now();
        let t = theme::get(cx);
        if t.reduce_motion {
            self.takes = Duration::ZERO;
        }
        // Between the two it keeps what it was, so an edge does not make it blink.
        if let Some(light) = light {
            if light < 0.42 {
                self.dark = true;
            } else if light > 0.55 {
                self.dark = false;
            }
        }
        if self.moving(now) {
            window.request_animation_frame();
        }
        let ink = theme::on_page(self.dark);
        let (accent, space, still) = (t.color.accent, t.space, t.reduce_motion);
        let tip = place(self.at(now));
        let ring = self.ring(now).filter(|_| !still);
        let landed = place(self.to);
        let pressed = ring.map_or(1.0, |t| 1.0 - 0.16 * (1.0 - (t * 4.0).min(1.0)));
        // The arrow stays where it last worked while the agent thinks: the dots
        // that say so stand in the label.
        let mark = match self.shape {
            Shape::Wheel => wheel(ink, still),
            Shape::Arrow | Shape::Dots => arrow(accent, ink.edge, pressed).into_any_element(),
        };
        let dots = (self.shape == Shape::Dots).then(|| {
            let (dot, gap) = (theme::stroke::HAIRLINE * 2.0, theme::stroke::HAIRLINE * 2.0);
            div().flex_none().child(ui::dots("agent-dots", accent, still, dot, gap, t.radius.pill))
        });
        let (words, long) = self.label(now);
        // Under the arrow, so what it points at can be read; on its other side
        // when the page ends there.
        let wide = theme::TOOLTIP_WIDTH;
        let flip = tip.x + space.s3 + wide > room.width && tip.x > room.width / 2.0;
        let low = tip.y + theme::icon::XL * 3.0 > room.height;
        let chip = (!words.is_empty()).then(|| {
            div()
                .debug_selector(|| "agent-label".into())
                .absolute()
                .map(|chip| if flip { chip.right(room.width - tip.x - space.s2) } else { chip.left(tip.x + space.s3) })
                .map(|chip| if low { chip.bottom(room.height - tip.y + space.s1) } else { chip.top(tip.y + theme::icon::XL + space.half) })
                .max_w(wide)
                .flex()
                .items_center()
                .gap(space.s1h)
                .px(space.s2)
                .py(space.half)
                .rounded(t.radius.pill)
                .bg(ink.fill)
                .text_role(Role::Label, cx)
                .text_color(ink.text)
                .shadow(t.shadow.control.clone())
                .children(dots)
                .child(div().min_w_0().truncate().child(words))
                .children(long.map(|long| div().flex_none().text_color(ink.quiet).child(long)))
        });
        div()
            .debug_selector(|| "agent-hand".into())
            .absolute()
            .inset_0()
            .overflow_hidden()
            .children(ring.map(|t| {
                let side = theme::icon::XL * (0.6 + 2.0 * theme::motion::OUT.at(t));
                div()
                    .absolute()
                    .left(landed.x - side / 2.0)
                    .top(landed.y - side / 2.0)
                    .size(side)
                    .rounded(side)
                    .border(theme::stroke::HAIRLINE * 2.0)
                    .border_color(accent.opacity(theme::opacity::HAND_RING * (1.0 - t)))
                    .bg(accent.opacity(theme::opacity::HAND_RING_FILL * (1.0 - t)))
            }))
            .child(div().debug_selector(|| "agent-mark".into()).absolute().left(tip.x).top(tip.y).child(mark))
            .children(chip)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{along, light, sweep, Hand, Shape};
    use std::time::{Duration, Instant};

    #[test]
    fn it_swings_from_where_it_is_and_lands_exactly() {
        assert_eq!(along((0., 0.), (400., 0.), 0.), (0., 0.));
        assert_eq!(along((0., 0.), (400., 0.), 1.), (400., 0.));
        // Both ways along a line it bows downwards.
        assert!(along((0., 0.), (400., 0.), 0.5).1 > 40.);
        assert!(along((400., 0.), (0., 0.), 0.5).1 > 40.);
        assert_eq!(sweep((5., 5.), (5., 5.)), Duration::ZERO);
        assert!(sweep((0., 0.), (50., 0.)) < sweep((0., 0.), (700., 0.)));

        let now = Instant::now();
        let ms = |n| now + Duration::from_millis(n); // theme-exempt: test times
        let mut hand = Hand::new(now);
        hand.stand((100., 100.));
        hand.stand((7., 7.));
        assert_eq!(hand.at(now), (100., 100.), "it has a place already");
        hand.go((300., 100.), true, Duration::from_millis(400), now); // theme-exempt: test times
        assert!(hand.ring(ms(200)).is_none(), "no press before it is there");
        let half = hand.at(ms(200));
        // Sent elsewhere on its way: it turns there from where it is.
        hand.go((300., 500.), true, Duration::from_millis(400), ms(200)); // theme-exempt: test times
        assert_eq!(hand.at(ms(200)), half);
        assert_eq!(hand.at(ms(600)), (300., 500.));
        assert!(hand.ring(ms(650)).is_some() && hand.moving(ms(650)));
        assert!(!hand.moving(ms(2000)));
    }

    #[test]
    fn it_says_how_long_only_while_nothing_is_pointed_at() {
        let now = Instant::now();
        let at = |n| now + Duration::from_secs(n);
        let mut hand = Hand::new(now);
        hand.say("Thinking", Shape::Dots, now);
        assert_eq!(hand.label(at(2)).1, None);
        hand.say("Thinking", Shape::Dots, at(5));
        assert_eq!(hand.label(at(12)).1.as_deref(), Some("12s"));
        assert_eq!(hand.label(at(75)).1.as_deref(), Some("1m 15s"));
        hand.say("Clicking Save", Shape::Arrow, at(80));
        assert_eq!(hand.label(at(90)).1, None);
    }

    #[test]
    fn the_page_under_it_is_read() {
        let page = |shade: u8| vec![shade; 40 * 20 * 4];
        assert!(light(&page(255), 40, 20, (5., 5.)).unwrap() > 0.99);
        assert!(light(&page(0), 40, 20, (39., 19.)).unwrap() < 0.01);
        assert_eq!(light(&page(0), 400, 200, (0., 0.)), None, "a picture shorter than it says");
    }
}

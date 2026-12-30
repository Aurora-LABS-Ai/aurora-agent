//! `--frames`: redraw on every screen refresh and record the time between
//! frames, to measure scrolling. Printed once a second so a killed run still
//! has its numbers.

use std::time::Instant;

use gpui_kit::{Context, Window};

use crate::shell::Shell;

pub struct Frames {
    last: Option<Instant>,
    batch: Vec<f32>,
    since: Instant,
}

impl Frames {
    pub fn new() -> Self {
        Self {
            last: None,
            batch: Vec::new(),
            since: Instant::now(),
        }
    }

    /// Call once per render.
    pub fn tick(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.batch.push((now - last).as_secs_f32() * 1000.);
        }
        if (now - self.since).as_secs() >= 1 {
            println!("{}", summary(&mut self.batch));
            self.batch.clear();
            self.since = now;
        }
        cx.on_next_frame(window, |_, _, cx| cx.notify());
    }
}

fn summary(intervals: &mut [f32]) -> String {
    if intervals.is_empty() {
        return "frames 0".to_string();
    }
    intervals.sort_by(f32::total_cmp);
    let at = |share: f32| intervals[((intervals.len() - 1) as f32 * share) as usize];
    let late = intervals.iter().filter(|ms| **ms > 20.).count();
    format!(
        "frames {} median {:.1} p95 {:.1} max {:.1} over20ms {late}",
        intervals.len(),
        at(0.5),
        at(0.95),
        at(1.),
    )
}

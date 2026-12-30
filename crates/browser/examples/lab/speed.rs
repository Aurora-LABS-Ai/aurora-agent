//! How fast software drawing really is (`--speed`): frames that reach the
//! window, the longest wait between two, and the processor used, while a page
//! scrolls, animates and changes size. Then tab switching, for filming.
use super::cost::processor_seconds;
use super::driver::{sleep, Driver};
use super::{address, win, Shown};
use gpui_kit::*;
use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

const RUN: Duration = Duration::from_secs(6); // theme-exempt: test length

#[derive(Clone, Copy)]
enum Load {
    Still,
    Scroll,
    Animation,
    Resize,
}

async fn measure(d: &mut Driver, name: &str, load: Load, device: Option<(i32, i32)>, win: Option<win::Handle>, cx: &mut AsyncApp) {
    let surface = d.surface.clone();
    cx.update(|cx| surface.update(cx, |s, _| s.drawn_at = Some(Vec::new())));
    let (painted, copied, processor) = (d.page.paints(), d.page.copy_micros(), processor_seconds());
    let middle = cx.update(|cx| surface.read(cx).window_point(200, 200));
    let started = Instant::now();
    let mut step = 0i32;
    while started.elapsed() < RUN {
        match load {
            Load::Still | Load::Animation => {}
            Load::Scroll => {
                let down = if (step / 150) % 2 == 0 { -40. } else { 40. };
                d.send(cx, PlatformInput::Scroll(ScrollEvent {
                    position: middle,
                    delta: ScrollDelta::Pixels(point(px(0.), px(down))),
                    ..Default::default()
                }));
            }
            Load::Resize => {
                let wave = (step % 60 - 30).abs();
                match device {
                    Some((width, height)) => {
                        cx.update(|cx| surface.update(cx, |s, cx| {
                            s.device = Some((width - wave * 8, height));
                            cx.notify();
                        }));
                    }
                    None => {
                        if let Some(win) = win {
                            win.resize(1152 + wave * 10, 1000 + wave * 4);
                        }
                    }
                }
            }
        }
        step += 1;
        sleep(cx, 16).await;
    }
    let seconds = started.elapsed().as_secs_f64();
    let times = cx.update(|cx| surface.update(cx, |s, _| s.drawn_at.take())).unwrap_or_default();
    let mut marks = vec![started];
    marks.extend(times.iter().copied());
    marks.push(Instant::now());
    let longest = marks.windows(2).map(|w| w[1].duration_since(w[0]).as_secs_f64() * 1000.).fold(0., f64::max);
    let painted = d.page.paints() - painted;
    let copy = (d.page.copy_micros() - copied) as f64 / 1000. / painted.max(1) as f64;
    let processor = (processor_seconds() - processor) / seconds * 100.;
    let (width, height, scale) = d.page.size();
    let _ = writeln!(
        d.log,
        "{name:<10} {width}x{height} at {scale}: Chromium painted {:>5.1}/s, window drew {:>5.1}/s, longest wait {longest:>5.0} ms, copy {copy:.1} ms, processor {processor:.0}% of one core",
        painted as f64 / seconds,
        times.len() as f64 / seconds,
    );
}

pub async fn run(d: &mut Driver, stage: Entity<super::looks::Stage>, second: Shown, data: &Path, win: Option<win::Handle>, cx: &mut AsyncApp) {
    let cores = std::thread::available_parallelism().map_or(0, usize::from);
    let _ = writeln!(d.log, "{cores} cores; each run {} s", RUN.as_secs());
    for (size, device) in [("panel", None), ("1440x900", Some((1440, 900)))] {
        let _ = writeln!(d.log, "-- {size} --");
        let surface = d.surface.clone();
        cx.update(|cx| surface.update(cx, |s, cx| {
            s.device = device;
            cx.notify();
        }));
        for (name, page, load) in [
            ("still", "long.html", Load::Still),
            ("scroll", "long.html", Load::Scroll),
            ("animation", "move.html", Load::Animation),
            ("resize", "long.html", Load::Resize),
        ] {
            d.page.navigate(&address(&data.join(page)));
            sleep(cx, 1200).await;
            measure(d, name, load, device, win, cx).await;
        }
        if let Some(win) = win {
            win.resize(1152, 1000);
        }
    }

    // Tab switching, filmed from outside while `film.go` is there.
    d.page.navigate(&address(&data.join("long.html")));
    second.page.navigate(&address(&data.join("move.html")));
    sleep(cx, 1200).await;
    let first = d.surface.clone();
    cx.update(|cx| first.update(cx, |s, cx| {
        s.device = None;
        cx.notify();
    }));
    let _ = std::fs::write(data.join("film.go"), "");
    sleep(cx, 800).await;
    for turn in 0..10 {
        let show = if turn % 2 == 0 { second.surface.clone() } else { first.clone() };
        cx.update(|cx| {
            stage.update(cx, |stage, cx| {
                stage.view = show;
                cx.notify();
            });
        });
        sleep(cx, 400).await;
    }
    let _ = std::fs::remove_file(data.join("film.go"));
    let _ = std::fs::write(data.join("film.done"), "");
    second.page.close();
}

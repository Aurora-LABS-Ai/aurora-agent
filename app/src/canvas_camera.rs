//! Pictures of a canvas for the agent (`canvas_screenshot`): the design is drawn
//! out of sight by the engine of the Browser tab, as the panel draws it, and
//! photographed. It need not be open, and nothing on the screen moves.
//!
//! That engine has only the view it draws, so a long design is taken one view at
//! a time and joined. A taller view is no way out: `100vh` would grow with it.

use std::time::{Duration, Instant};

use aurora_browser::engine::Page;
use aurora_host::async_trait;
use aurora_lib::native::{CanvasCamera, CanvasCapture, CANVAS_MAX_HEIGHT};
use image::{imageops, RgbaImage};
use serde_json::Value;

use crate::canvas_page::{write_script, Sheet, LOOK_EVERY, PATIENCE, SETTLED};

/// The view a design is drawn in: about the panel's height.
const VIEW: i32 = 900;
/// A short design is cut where it ends, but never to a sliver.
const LEAST: f64 = 120.;
/// Everything together: a design that hangs costs the agent no more than this.
const MOST_TIME: Duration = Duration::from_secs(40); // theme-exempt: a wait on the engine, not motion

pub struct Camera;

/// Find what scrolls (a kit's design scrolls inside itself, any other canvas is
/// the page), and say where it starts, how much of it shows and how long it is.
/// What sticks to the view goes back to its place, or it would stand in each one.
const MEASURE: &str = r"(() => {
  const root = document.scrollingElement || document.documentElement;
  const board = [...document.querySelectorAll('k-board')].find((b) => b.offsetParent !== null && b.scrollHeight > b.clientHeight + 1);
  const it = window.__auroraShot = board || root;
  for (const el of it.querySelectorAll('*')) {
    if (getComputedStyle(el).position === 'sticky') {
      el.style.setProperty('position', 'relative', 'important');
      el.style.setProperty('inset', 'auto', 'important');
    }
  }
  // The scroll bar (bar.js) would stand in the joined picture once for each view.
  const plain = document.createElement('style');
  plain.textContent = '[data-aurora-bar] { display: none !important }';
  document.documentElement.append(plain);
  it.scrollTo({ top: 0, left: 0, behavior: 'instant' });
  if (board) return { top: board.getBoundingClientRect().top, view: board.clientHeight, height: board.scrollHeight };
  const long = root.scrollHeight > innerHeight + 1;
  return { top: 0, view: innerHeight, height: long ? root.scrollHeight : document.documentElement.getBoundingClientRect().height };
})()";

/// Go to one view and say where it really is, once it is drawn.
const GO: &str = r"(async () => {
  const it = window.__auroraShot;
  it.scrollTo({ top: TOP, left: 0, behavior: 'instant' });
  const drawn = new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  await Promise.race([drawn, new Promise((done) => setTimeout(done, 300))]);
  await new Promise((done) => setTimeout(done, 80));
  return it.scrollTop;
})()";

/// The names of the designs a canvas switches between.
const NAMES: &str = "[...document.querySelectorAll('k-boards > .k-switch [role=tab]')].map((tab) => tab.textContent)";

fn number(value: &Value, name: &str) -> f64 {
    value[name].as_f64().unwrap_or(0.)
}

/// Where each view of a design goes on the sheet: from which line of the view,
/// and to which line. `top` is how far down the view the scrolled part starts.
fn placed(top: f64, scrolled: f64) -> (u32, i64) {
    if scrolled <= 0. {
        // The first one brings what stands above the scrolled part.
        return (0, 0);
    }
    let from = top.max(0.).round();
    (from as u32, (from + scrolled).round() as i64)
}

async fn shoot(page: &Page) -> Result<CanvasCapture, String> {
    let size = page.evaluate(MEASURE).await?;
    let (top, view, long) = (number(&size, "top"), number(&size, "view"), number(&size, "height"));
    if view < 1. {
        return Err("it reported no size".into());
    }
    let content = (top + long).ceil().max(LEAST);
    let drawn = content.min(f64::from(CANVAS_MAX_HEIGHT));
    let mut sheet: Option<RgbaImage> = None;
    let mut wanted = 0.;
    loop {
        let at = page.evaluate(&GO.replace("TOP", &format!("{wanted}"))).await?.as_f64().unwrap_or(0.);
        let picture = image::load_from_memory(&page.screenshot().await?)
            .map_err(|error| format!("the picture could not be read: {error}"))?
            .into_rgba8();
        let sheet = sheet.get_or_insert_with(|| RgbaImage::new(picture.width(), drawn as u32));
        let (from, to) = placed(top, at);
        let part = imageops::crop_imm(&picture, 0, from, picture.width(), picture.height().saturating_sub(from));
        imageops::replace(sheet, &part.to_image(), 0, to);
        wanted += view;
        // The last view stops where the design does, over the end of the one before.
        if top + wanted >= drawn || at + 1. < wanted - view {
            break;
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    sheet
        .ok_or("nothing was drawn")?
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|error| format!("the picture could not be written: {error}"))?;
    Ok(CanvasCapture {
        png: png.into_inner(),
        content_height: content as u32,
        drawn_height: drawn as u32,
        runtime_error: page.console().into_iter().find(|line| line.contains("Uncaught")),
        height_guessed: false,
    })
}

async fn photograph(source: &str, svg: bool, width: u32) -> Result<Vec<(Option<String>, CanvasCapture)>, String> {
    // Held, so that the page has somewhere to say what it did.
    let (painted, _paints) = async_channel::unbounded();
    let (events, _happened) = async_channel::unbounded();
    let sheet = Sheet::open((width as i32, VIEW), 1., painted, events);
    let page = &sheet.page;
    let started = Instant::now();
    while !page.ready() {
        if started.elapsed() > PATIENCE {
            return Err("the drawing engine did not start in time".into());
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
    page.zoom(1.);
    let write = if svg {
        write_script(&format!("<body style=\"margin:0\">{source}</body>"))
    } else {
        write_script(source)
    };
    page.evaluate(&write).await?;
    page.evaluate(SETTLED).await?;
    let names: Vec<String> = page
        .evaluate(NAMES)
        .await?
        .as_array()
        .map(|names| names.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    if names.is_empty() {
        return Ok(vec![(None, shoot(page).await?)]);
    }
    let mut shots = Vec::new();
    for (at, name) in names.into_iter().enumerate() {
        page.evaluate(&format!("document.querySelectorAll('k-boards > .k-switch [role=tab]')[{at}].click();0")).await?;
        shots.push((Some(name), shoot(page).await?));
    }
    Ok(shots)
}

#[async_trait]
impl CanvasCamera for Camera {
    async fn photograph(
        &self,
        source: &str,
        svg: bool,
        width: u32,
    ) -> Result<Vec<(Option<String>, CanvasCapture)>, String> {
        tokio::time::timeout(MOST_TIME, photograph(source, svg, width))
            .await
            .map_err(|_| format!("it was not drawn within {} seconds", MOST_TIME.as_secs()))?
    }

    fn problems(&self, markdown: &str) -> Vec<String> {
        aurora_canvas::problems(markdown)
    }
}

/// `--canvas-picture <file>`: photograph that design as the agent's tool does,
/// with no window, and write the pictures and what was said beside it. For
/// checks: the camera needs the real drawing engine, which no test has. `width`
/// is `--canvas-width`.
pub fn try_out(file: &str, width: u32) {
    let answer = std::fs::read_to_string(file).map_err(|error| error.to_string()).and_then(|source| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|error| error.to_string())?;
        runtime.block_on(Camera.photograph(&source, file.ends_with(".svg"), width))
    });
    let said = match answer {
        Ok(shots) => shots
            .into_iter()
            .enumerate()
            .map(|(at, (name, shot))| {
                let written = std::fs::write(format!("{file}.{}.png", at + 1), &shot.png);
                format!(
                    "{} {:?}: {} of {} px, error {:?}, {written:?}\n",
                    at + 1,
                    name,
                    shot.drawn_height,
                    shot.content_height,
                    shot.runtime_error
                )
            })
            .collect(),
        Err(error) => format!("FAILED {error}\n"),
    };
    if let Err(error) = std::fs::write(format!("{file}.txt"), said) {
        crate::app_log::warn(&format!("the result of --canvas-picture was not written: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::placed;

    #[test]
    fn the_bar_left_out_of_a_picture_is_the_one_the_page_draws() {
        assert!(super::MEASURE.contains("[data-aurora-bar]"));
        assert!(include_str!("canvas_kit/bar.js").contains("dataset.auroraBar"));
    }

    #[test]
    fn views_are_joined_without_repeating_what_stands_above_them() {
        // A page that scrolls as a whole.
        assert_eq!(placed(0., 0.), (0, 0));
        assert_eq!(placed(0., 900.), (0, 900));
        // Designs under a switch 40 high: it is in the first view only.
        assert_eq!(placed(40., 0.), (0, 0));
        assert_eq!(placed(40., 860.), (40, 900));
    }
}

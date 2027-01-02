//! The open project's code index, in the chat's header: an amber mark while
//! there is none. Pressed, the mark grows into one line in the header: what is
//! so, and the button for it. It shows the work while it is indexed, a tick for
//! a moment, and goes (Alvan's pick 2 of `aurora-index-button-designs.html`,
//! 2027-01-02).
//!
//! A project whose index is there, or that the engine brings up to date by
//! itself, shows nothing: after every edit the light would only nag.
//!
//! The engine reads every source file to answer, so it is asked once for each
//! project, and again only when the answer may have changed.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::details::format::count;

/// The chat and its project are read first.
const LOOK_AFTER: Duration = Duration::from_secs(2); // theme-exempt: a wait, not motion
/// Between two looks at the same project.
const LOOK_GAP: Duration = Duration::from_secs(10); // theme-exempt: a wait, not motion
/// Between two readings of a build.
const POLL: Duration = Duration::from_millis(500); // theme-exempt: a wait, not motion
/// The header's line growing and folding: quick, and never past its width.
const GROW: SpringConfig = SpringConfig::new(784.0, 56.0, 1.0);
/// The progress line going on to the next reading.
const ALONG: SpringConfig = SpringConfig::new(64.0, 16.0, 1.0);

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Probe {
    ready: bool,
    indexable_files: u64,
    over_auto_cap: bool,
    disabled: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    built: bool,
    files: u64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    auto_build: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Job {
    phase: String,
    completed_files: u64,
    total_files: u64,
    error: Option<String>,
}

impl Job {
    fn is_running(&self) -> bool {
        matches!(self.phase.as_str(), "queued" | "indexing" | "saving")
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Build {
    index: Saved,
    settings: Kept,
    job: Option<Job>,
}

/// What can be done for a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Offer {
    files: u64,
    /// There is an index, and it no longer fits the files.
    stale: bool,
}

#[derive(Debug)]
enum Phase {
    /// Nothing to say: nothing is drawn.
    Away,
    Offer(Offer),
    Working { done: u64, total: u64, saving: bool },
    Done(u64),
    Failed(String),
}

/// What a project needs, or nothing. `None` while a build runs is not asked.
fn needs(probe: &Probe, build: &Build) -> Option<Offer> {
    if probe.disabled || probe.ready || probe.indexable_files == 0 {
        return None;
    }
    let stale = build.index.built;
    // The engine reads the changed files itself before it next uses the index.
    if stale && build.settings.auto_build && !probe.over_auto_cap {
        return None;
    }
    Some(Offer { files: probe.indexable_files, stale })
}

fn files(n: u64) -> String {
    format!("{} {}", count(n), if n == 1 { "file" } else { "files" })
}

async fn ask<T: DeserializeOwned>(host: &dyn Host, command: &str, root: &str) -> Result<T, String> {
    let answer: Value = host.call(command, json!({ "workspacePath": root })).await?;
    serde_json::from_value(answer).map_err(|error| format!("{command}: {error}"))
}

pub struct CodeIndex {
    host: Arc<dyn Host>,
    root: Option<String>,
    phase: Phase,
    /// What was found for each project: `None` needs nothing.
    found: HashMap<String, Option<Offer>>,
    /// A turn runs in the open chat; it may index the project.
    turn: bool,
    looked: Option<Instant>,
    /// It is the line, not only the mark.
    open: bool,
    /// The line's words are drawn: also while it folds.
    full: bool,
    /// The line stands still, so a press means the button that is there.
    still: bool,
    /// On its way out.
    leaving: bool,
    /// The width of the line's words as last drawn.
    wide: Pixels,
    /// How wide the header is.
    room: Pixels,
    /// The one thing being asked or followed.
    work: Option<Task<()>>,
    motion: Option<Task<()>>,
    retire: Option<Task<()>>,
}

impl CodeIndex {
    pub fn new(host: Arc<dyn Host>) -> Self {
        Self {
            host,
            root: None,
            phase: Phase::Away,
            found: HashMap::new(),
            turn: false,
            looked: None,
            open: false,
            full: false,
            still: false,
            leaving: false,
            wide: px(0.0),
            room: px(0.0),
            work: None,
            motion: None,
            retire: None,
        }
    }

    /// Whether it takes a place in the header.
    pub fn is_shown(&self) -> bool {
        !matches!(self.phase, Phase::Away)
    }

    /// The open chat's project, and whether its turn runs. Cheap to call on
    /// every change.
    pub fn set_project(&mut self, root: Option<String>, turn: bool, cx: &mut Context<Self>) {
        let ended = std::mem::replace(&mut self.turn, turn) && !turn;
        let root = root.filter(|root| !root.is_empty());
        if self.root == root {
            if ended {
                self.look_again(cx);
            }
            return;
        }
        self.root = root;
        (self.work, self.motion, self.retire) = (None, None, None);
        (self.open, self.full, self.still, self.leaving) = (false, false, false, false);
        self.looked = None;
        let known = self.root.as_ref().map(|root| self.found.get(root).copied());
        self.phase = match known.flatten().flatten() {
            Some(offer) => Phase::Offer(offer),
            None => Phase::Away,
        };
        if known == Some(None) {
            self.look(LOOK_AFTER, cx);
        }
        cx.notify();
    }

    /// What is offered may have been done since, in Settings or by the agent.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        let lately = self.looked.is_some_and(|at| at.elapsed() < LOOK_GAP);
        if matches!(self.phase, Phase::Offer(_)) && !self.leaving && !lately {
            self.look(Duration::ZERO, cx);
        }
    }

    fn look(&mut self, after: Duration, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        self.looked = Some(Instant::now());
        let host = self.host.clone();
        self.work = Some(cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            let seen = async {
                let probe: Probe = ask(&*host, "code_index_probe", &root).await?;
                // The second question reads the saved index: only when needed.
                let build = if probe.disabled || probe.ready || probe.indexable_files == 0 {
                    Build::default()
                } else {
                    ask(&*host, "code_index_build_status", &root).await?
                };
                Ok::<_, String>((probe, build))
            };
            match seen.await {
                Ok((probe, build)) => {
                    let follow = this.update(cx, |this, cx| this.saw(&root, &probe, &build, cx));
                    if matches!(follow, Ok(true)) {
                        Self::follow(this, host, root, cx).await;
                    }
                }
                // No light for it: the agent still finds its way by searching.
                Err(error) => eprintln!("code index: {root} was not looked at: {error}"),
            }
        }));
    }

    /// Take in a look. `true` when a build runs and is to be followed.
    fn saw(&mut self, root: &str, probe: &Probe, build: &Build, cx: &mut Context<Self>) -> bool {
        if let Some(job) = build.job.as_ref().filter(|job| job.is_running()) {
            self.work_on(job);
            cx.notify();
            return true;
        }
        let offer = needs(probe, build);
        self.found.insert(root.to_owned(), offer);
        match offer {
            Some(offer) => {
                self.phase = Phase::Offer(offer);
                cx.notify();
            }
            None => self.leave(cx),
        }
        false
    }

    fn work_on(&mut self, job: &Job) {
        self.phase = Phase::Working {
            done: job.completed_files,
            total: job.total_files,
            saving: job.phase == "saving",
        };
    }

    async fn follow(this: WeakEntity<Self>, host: Arc<dyn Host>, root: String, cx: &mut AsyncApp) {
        loop {
            cx.background_executor().timer(POLL).await;
            let build = ask::<Build>(&*host, "code_index_build_status", &root).await;
            let on = this.update(cx, |this, cx| this.took(&root, build, cx));
            if !matches!(on, Ok(true)) {
                return;
            }
        }
    }

    /// Take in a reading of a build. `true` while it goes on.
    fn took(&mut self, root: &str, build: Result<Build, String>, cx: &mut Context<Self>) -> bool {
        cx.notify();
        let (index, job) = match build {
            Ok(Build { index, job: Some(job), .. }) => (index, job),
            Ok(_) => {
                self.fail("The build is no longer known.".into(), cx);
                return false;
            }
            Err(error) => {
                self.fail(format!("Its progress could not be read: {error}"), cx);
                return false;
            }
        };
        if job.is_running() {
            self.work_on(&job);
            return true;
        }
        match job.phase.as_str() {
            "complete" => {
                self.found.insert(root.to_owned(), None);
                self.phase = Phase::Done(index.files.max(job.total_files));
                self.retire = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(theme::motion::REVEAL).await;
                    // Fails only once the window is gone.
                    this.update(cx, |this, cx| this.leave(cx)).ok();
                }));
            }
            "cancelled" => {
                self.still_soon(cx);
                match self.found.get(root).copied().flatten() {
                    Some(offer) => self.phase = Phase::Offer(offer),
                    // Begun somewhere else, before this project was looked at.
                    None => self.look(Duration::ZERO, cx),
                }
            }
            _ => {
                let why = job.error.filter(|why| !why.trim().is_empty());
                self.fail(why.unwrap_or_else(|| "Indexing stopped before it was done.".into()), cx);
            }
        }
        false
    }

    fn fail(&mut self, why: String, cx: &mut Context<Self>) {
        self.phase = Phase::Failed(why);
        self.still_soon(cx);
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        self.phase = Phase::Working { done: 0, total: 0, saving: false };
        // The button that stops it comes where the pressed one was.
        self.still_soon(cx);
        let host = self.host.clone();
        self.work = Some(cx.spawn(async move |this, cx| {
            match host.call("code_index_start_build", json!({ "workspacePath": root })).await {
                Ok(_) => Self::follow(this, host, root, cx).await,
                Err(error) => {
                    // Fails only once the window is gone.
                    this.update(cx, |this, cx| this.fail(error, cx)).ok();
                }
            }
        }));
        cx.notify();
    }

    /// The reading that follows says how it ended.
    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let host = self.host.clone();
        cx.spawn(async move |_, _| {
            if let Err(error) = host.call("code_index_cancel_build", json!({ "workspacePath": root })).await {
                eprintln!("code index: the build was not stopped: {error}");
            }
        })
        .detach();
    }

    fn press(&mut self, cx: &mut Context<Self>) {
        if !self.still {
            return;
        }
        match self.phase {
            Phase::Offer(_) | Phase::Failed(_) => self.start(cx),
            Phase::Working { .. } => self.stop(cx),
            Phase::Away | Phase::Done(_) => {}
        }
    }

    /// Presses count again once the line stands still: the second press of a
    /// double click must not reach a button that has just come under it.
    fn still_soon(&mut self, cx: &mut Context<Self>) {
        self.still = false;
        self.motion = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(theme::motion::GLIDE).await;
            // Fails only once the window is gone.
            this.update(cx, |this, cx| {
                this.still = this.open;
                this.full = this.open;
                cx.notify();
            })
            .ok();
        }));
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.leaving {
            return;
        }
        self.open = !self.open;
        self.full = true;
        self.still_soon(cx);
        if self.open {
            self.look_again(cx);
        }
        cx.notify();
    }

    /// Fold to nothing, and only then give up the place in the header.
    fn leave(&mut self, cx: &mut Context<Self>) {
        if !self.is_shown() || self.leaving {
            return;
        }
        (self.open, self.still, self.leaving) = (false, false, true);
        self.motion = None;
        self.retire = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(theme::motion::GLIDE).await;
            // Fails only once the window is gone.
            this.update(cx, |this, cx| {
                this.phase = Phase::Away;
                (this.full, this.leaving) = (false, false);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// For the header: tells how wide it is. In a narrow one the line leaves
    /// out the number of files.
    pub fn measure_header(this: &Entity<Self>) -> impl IntoElement {
        let this = this.downgrade();
        canvas(
            move |bounds, _, cx| {
                let wide = bounds.size.width;
                cx.defer(move |cx| {
                    // Fails only once the window is gone.
                    this.update(cx, |this, cx| {
                        if this.room != wide {
                            this.room = wide;
                            cx.notify();
                        }
                    })
                    .ok();
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The state in words: the mark's name, and what the line begins with.
    fn words(&self) -> String {
        match &self.phase {
            Phase::Away => String::new(),
            Phase::Offer(offer) if offer.stale => "Index out of date".into(),
            Phase::Offer(_) => "Not indexed".into(),
            Phase::Working { saving: true, .. } => "Saving the index\u{2026}".into(),
            Phase::Working { total: 0, .. } => "Starting\u{2026}".into(),
            Phase::Working { done, total, .. } => format!("{} of {}", count(*done), count(*total)),
            Phase::Done(n) => format!("{} indexed", files(*n)),
            Phase::Failed(why) => why.clone(),
        }
    }

    fn mark(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let (c, size) = (t.color, t.control.md);
        let icon = |name, tint| ui::icon(name).size(size.icon).text_color(tint).into_any_element();
        let (glyph, name) = match &self.phase {
            Phase::Working { .. } => (
                Spinner::new().small().color(c.accent).into_any_element(),
                "Indexing this project".to_string(),
            ),
            Phase::Done(_) => (icon(ui::Name::Check, c.added), self.words()),
            Phase::Failed(why) => (icon(ui::Name::CodeIndex, c.removed), format!("Indexing failed: {why}")),
            Phase::Away | Phase::Offer(_) => (icon(ui::Name::CodeIndex, c.warning), self.words()),
        };
        div()
            .flex_none()
            .debug_selector(|| "code-index-mark".into())
            .child(
                ui::button("code-index-mark", "", ui::ButtonKind::Ghost, cx)
                    .w(size.height)
                    .px(px(0.0))
                    .accessibility_label(name.clone())
                    // The line says it itself.
                    .when(!self.open, |mark| mark.tooltip(ui::tooltip_lines(&name)))
                    .child(glyph)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle(cx))),
            )
            .into_any_element()
    }

    /// The mark, and beside it what the line says while it is one.
    fn line(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mark = self.mark(cx);
        if !self.full {
            return vec![mark];
        }
        let t = theme::get(cx);
        let (c, space, size) = (t.color, t.space, t.control.sm);
        let roomy = self.room >= theme::PANEL_MIN_WIDTH * 2.0;
        let words = self.words();
        let said = div()
            .id("code-index-words")
            .debug_selector(|| "code-index-words".into())
            .flex_none()
            .text_role(Role::Name, cx)
            .text_color(c.text)
            .map(|said| match &self.phase {
                // The engine's own sentence, as much of it as there is room for.
                Phase::Failed(_) => said
                    .max_w(if roomy { theme::PANEL_MIN_WIDTH } else { theme::TILE_MIN_WIDTH })
                    .truncate()
                    .tooltip(ui::tooltip(words.clone())),
                // Nothing stands after it: it keeps clear of the line's end.
                Phase::Done(_) => said.pr(space.s2),
                _ => said,
            })
            .child(words);
        let mut line = vec![div().flex().flex_none().items_center().child(mark).child(said).into_any_element()];
        if let (Phase::Offer(offer), true) = (&self.phase, roomy) {
            line.push(
                div()
                    .flex_none()
                    .text_role(Role::Name, cx)
                    .text_color(c.text_subtle)
                    .child(files(offer.files))
                    .into_any_element(),
            );
        }
        let (act, look) = match &self.phase {
            Phase::Offer(offer) if offer.stale => ("Update", ui::ButtonKind::Primary),
            Phase::Offer(_) => ("Index", ui::ButtonKind::Primary),
            Phase::Working { .. } => ("Stop", ui::ButtonKind::Secondary),
            Phase::Failed(_) => ("Try again", ui::ButtonKind::Secondary),
            Phase::Away | Phase::Done(_) => return line,
        };
        line.push(
            div()
                .flex_none()
                // At the line's end also while the line changes its width.
                .ml_auto()
                .debug_selector(|| "code-index-act".into())
                .child(
                    ui::button("code-index-act", act, look, cx)
                        .h(size.height)
                        .px(size.pad)
                        .rounded(size.radius)
                        .on_click(cx.listener(|this, _, _, cx| this.press(cx))),
                )
                .into_any_element(),
        );
        line
    }

    /// Keep how wide the line's words are, for the line to grow to.
    fn measure(&self, cx: &mut Context<Self>) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let (this, full, space) = (cx.entity().downgrade(), self.full, theme::get(cx).space);
        move |parts, _, cx| {
            if !full {
                return;
            }
            // Not from the first to the last: the button may stand further out.
            let wide = parts.iter().fold(space.s1 - space.s2, |sum, part| sum + part.size.width + space.s2);
            let this = this.clone();
            cx.defer(move |cx| {
                // Fails only once the window is gone.
                this.update(cx, |this, cx| {
                    if (f32::from(this.wide) - f32::from(wide)).abs() > 0.5 {
                        this.wide = wide;
                        cx.notify();
                    }
                })
                .ok();
            });
        }
    }
}

impl Render for CodeIndex {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_shown() {
            return div().into_any_element();
        }
        let t = theme::get(cx);
        let (c, space, size) = (t.color, t.space, t.control.md);
        let goal = match (self.leaving, self.open) {
            (true, _) => px(0.0),
            (_, true) => self.wide.max(size.height),
            _ => size.height,
        };
        let along = match self.phase {
            Phase::Working { done, total, saving } if self.full => {
                Some(if saving { 1.0 } else { done as f32 / total.max(1) as f32 })
            }
            _ => None,
        };
        let parts = div()
            .absolute()
            .top_0()
            // It grows out of the mark. Once it stands, a longer count moves the
            // words, not the button under the pointer.
            .map(|parts| match self.phase {
                Phase::Working { .. } if self.still => parts.right_0(),
                _ => parts.left_0(),
            })
            .h_full()
            .min_w_full()
            .flex()
            .items_center()
            .gap(space.s2)
            .when(self.full, |parts| parts.pr(space.s1))
            .whitespace_nowrap()
            .on_children_prepainted(self.measure(cx))
            .children(self.line(cx));
        div()
            .debug_selector(|| "code-index".into())
            .relative()
            .flex_none()
            .h(size.height)
            .rounded(size.radius)
            .overflow_hidden()
            .when(self.full, |line| line.bg(c.field))
            .child(parts)
            .children(along.map(|along| {
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .h(space.half)
                    .bg(c.accent)
                    .with_spring("code-index-along", SpringAnimation::new(ALONG).to(along), |bar, along| {
                        bar.w(relative(along.clamp(0.0, 1.0)))
                    })
            }))
            // A press anywhere else folds what only waits for an answer; work
            // that runs stays in view.
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.open && matches!(this.phase, Phase::Offer(_) | Phase::Failed(_)) {
                    this.toggle(cx);
                }
            }))
            .with_spring(
                "code-index-wide",
                SpringAnimation::new(GROW).to(goal).from(px(0.0)).with_epsilon(0.1),
                |line, wide| line.w(wide.max(px(0.0))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{needs, Build, Kept, Offer, Probe, Saved};

    fn build(built: bool, auto_build: bool) -> Build {
        Build { index: Saved { built, files: 0 }, settings: Kept { auto_build }, job: None }
    }

    #[test]
    fn only_a_project_that_needs_the_person_shows_the_light() {
        let open = Probe { indexable_files: 40, ..Probe::default() };
        assert_eq!(needs(&open, &build(false, true)), Some(Offer { files: 40, stale: false }));
        assert_eq!(needs(&open, &build(true, true)), None, "the engine brings it up to date");
        assert_eq!(needs(&open, &build(true, false)), Some(Offer { files: 40, stale: true }));
        let large = Probe { over_auto_cap: true, indexable_files: 30_000, ..Probe::default() };
        assert_eq!(needs(&large, &build(true, true)), Some(Offer { files: 30_000, stale: true }));
        let off = Probe { disabled: true, indexable_files: 40, ..Probe::default() };
        assert_eq!(needs(&off, &build(false, true)), None);
        let ready = Probe { ready: true, indexable_files: 40, ..Probe::default() };
        assert_eq!(needs(&ready, &build(false, true)), None);
        assert_eq!(needs(&Probe::default(), &build(false, true)), None, "no source files");
    }
}

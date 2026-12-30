//! The project's background runs: a chip with how many are still running and a
//! card with each one's state, output, Stop and Dismiss. Rust owns the list.
use aurora_theme::{Role, TextRole};
use super::popup::{popup, HasPopup, Popup};
use aurora_host::Host;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::base::SelectableText;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// How often an open output is read again while its process runs.
const POLL: Duration = Duration::from_secs(1); // theme-exempt: polling a log file, not motion
/// The list is read again every this many polls while the card is open.
const OPEN_EVERY: u32 = 5;
/// And this often while it is closed, so a run that died unnoticed settles.
const CLOSED_EVERY: u32 = 20;
/// The end of a log that is drawn; a server's log grows without bound.
const TAIL: usize = 60_000;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Running,
    Stopped,
    Exited,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub process_id: String,
    /// The chat that started it: a stop is told to that one.
    #[serde(default)]
    pub thread_id: Option<String>,
    pub title: String,
    pub command: String,
    #[serde(default)]
    pub output_file: Option<String>,
    pub status: RunStatus,
    #[serde(default)]
    pub exit_code: Option<i64>,
}

impl Run {
    fn state(&self) -> String {
        match (self.status, self.exit_code) {
            (RunStatus::Running, _) => "Running".into(),
            (RunStatus::Stopped, _) => "Stopped".into(),
            (RunStatus::Exited, Some(0)) => "Finished".into(),
            (RunStatus::Exited, Some(code)) => format!("Failed · {code}"),
            (RunStatus::Exited, None) => "Ended".into(),
        }
    }
    fn failed(&self) -> bool {
        self.status == RunStatus::Exited && self.exit_code.is_some_and(|code| code != 0)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectRuns {
    project_dir: String,
    runs: Vec<Run>,
}

fn tail(text: &str) -> &str {
    let mut from = text.len().saturating_sub(TAIL);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    &text[from..]
}

#[derive(Default)]
struct Log {
    text: Option<String>,
    error: Option<String>,
    scroll: ScrollHandle,
    /// Reads left after the run ended: its closing line lands a moment late.
    last: u8,
    read: Option<Task<()>>,
}

/// What the window has to hear about.
pub enum RunsEvent {
    /// The person stopped a run. Tell the chat that started it.
    Stopped(Run),
}

pub struct BackgroundRuns {
    host: Arc<dyn Host>,
    root: Option<String>,
    project_dir: Option<String>,
    runs: Vec<Run>,
    logs: HashMap<String, Log>,
    stopping: HashMap<String, Task<()>>,
    /// Why a stop did not stop it.
    refused: HashMap<String, String>,
    error: Option<String>,
    popup: Popup,
    scroll: ScrollHandle,
    _listen: Task<()>,
    load: Option<Task<()>>,
    poll: Option<Task<()>>,
    polls: u32,
}

impl EventEmitter<RunsEvent> for BackgroundRuns {}

impl HasPopup for BackgroundRuns {
    fn popup(&mut self) -> &mut Popup {
        &mut self.popup
    }
    fn shown(&mut self, cx: &mut Context<Self>) {
        if self.popup.open() && self.poll.is_some() && self.polls != 0 {
            self.polls = 0;
            self.reload(cx);
        }
    }
}

impl BackgroundRuns {
    pub fn new(host: Arc<dyn Host>, cx: &mut Context<Self>) -> Self {
        let changes = host.events("background-runs-changed");
        let listen = cx.spawn(async move |this, cx| {
            while let Ok(event) = changes.recv().await {
                if this.update(cx, |this, cx| this.changed(event, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            host,
            root: None,
            project_dir: None,
            runs: vec![],
            logs: HashMap::new(),
            stopping: HashMap::new(),
            refused: HashMap::new(),
            error: None,
            popup: Popup::new(cx),
            scroll: ScrollHandle::new(),
            _listen: listen,
            load: None,
            poll: None,
            polls: 0,
        }
    }

    /// The open project, or `None` for Chat, which has no runs.
    pub fn set_project(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        if self.root == root {
            return;
        }
        self.root = root;
        self.project_dir = None;
        self.runs.clear();
        self.logs.clear();
        self.refused.clear();
        self.stopping.clear();
        self.error = None;
        self.popup.close();
        self.load = None;
        self.poll = None;
        self.polls = 0;
        if self.root.is_some() {
            self.reload(cx);
            self.poll = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(POLL).await;
                if this.update(cx, Self::tick).is_err() {
                    break;
                }
            }));
        }
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.polls += 1;
        let every = if self.popup.open() {
            OPEN_EVERY
        } else {
            CLOSED_EVERY
        };
        if self.polls % every == 0 {
            self.reload(cx);
        }
        if !self.popup.open() {
            return;
        }
        let ids: Vec<String> = self.logs.keys().cloned().collect();
        for id in ids {
            let running = self
                .run(&id)
                .is_some_and(|r| r.status == RunStatus::Running);
            let Some(log) = self.logs.get_mut(&id) else {
                continue;
            };
            if running || log.last > 0 {
                if !running {
                    log.last -= 1;
                }
                self.read_log(&id, cx);
            }
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let (host, root) = (self.host.clone(), self.root.clone());
        self.load = Some(cx.spawn(async move |this, cx| {
            let answer = host
                .call("shell_background_runs", json!({ "workspaceRoot": root }))
                .await
                .and_then(|v| serde_json::from_value::<ProjectRuns>(v).map_err(|e| e.to_string()));
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(answer) => {
                        this.project_dir = Some(answer.project_dir);
                        this.runs = answer.runs;
                        this.error = None;
                    }
                    Err(error) => {
                        this.error = Some(format!("Could not read this project's runs: {error}"))
                    }
                }
                cx.notify();
            });
        }));
    }

    fn changed(&mut self, event: Value, cx: &mut Context<Self>) {
        // Another project's list is not ours to show.
        let Ok(answer) = serde_json::from_value::<ProjectRuns>(event) else {
            return;
        };
        if self.project_dir.as_ref() != Some(&answer.project_dir) {
            return;
        }
        self.runs = answer.runs;
        cx.notify();
    }

    fn run(&self, id: &str) -> Option<&Run> {
        self.runs.iter().find(|r| r.process_id == id)
    }

    /// The project's runs, as last told.
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// `(running, total)`; `None` draws no chip.
    pub fn counts(&self) -> Option<(usize, usize)> {
        if self.runs.is_empty() {
            return None;
        }
        Some((
            self.runs
                .iter()
                .filter(|r| r.status == RunStatus::Running)
                .count(),
            self.runs.len(),
        ))
    }

    /// Pin the card open, as a click on the chip does.
    pub fn open_card(&mut self, cx: &mut Context<Self>) {
        self.popup.pin();
        cx.notify();
    }

    /// Show or fold one run's output.
    pub fn toggle_output(&mut self, id: String, cx: &mut Context<Self>) {
        if self.logs.remove(&id).is_none() {
            self.logs.insert(
                id.clone(),
                Log {
                    last: 2,
                    ..Default::default()
                },
            );
            self.read_log(&id, cx);
        }
        cx.notify();
    }

    fn read_log(&mut self, id: &str, cx: &mut Context<Self>) {
        let near = theme::get(cx).space.s5;
        let Some(path) = self.run(id).and_then(|r| r.output_file.clone()) else {
            return;
        };
        let host = self.host.clone();
        let Some(log) = self.logs.get_mut(id) else {
            return;
        };
        let id = id.to_owned();
        log.read = Some(cx.spawn(async move |this, cx| {
            let answer = host
                .call("read_file_content", json!({ "path": path }))
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(log) = this.logs.get_mut(&id) else {
                    return;
                };
                match answer {
                    Ok(value) => {
                        // Colour codes stay: the draw turns them into colour.
                        let text = tail(value.as_str().unwrap_or_default()).replace('\r', "");
                        // Stay at the end unless the reader scrolled away.
                        let max = log.scroll.max_offset().y;
                        let follow = log.text.is_none() || max + log.scroll.offset().y <= near;
                        log.text = Some(text);
                        log.error = None;
                        if follow {
                            log.scroll.scroll_to_bottom();
                        }
                    }
                    Err(error) => log.error = Some(error),
                }
                cx.notify();
            });
        }));
    }

    /// How far an open output is scrolled, and how far it can be.
    pub fn output_position(&self, id: &str) -> Option<(Pixels, Pixels)> {
        let log = self.logs.get(id)?;
        Some((-log.scroll.offset().y, log.scroll.max_offset().y))
    }

    fn stop(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(run) = self.run(&id).cloned() else {
            return;
        };
        let host = self.host.clone();
        self.refused.remove(&id);
        let key = id.clone();
        self.stopping.insert(
            key,
            cx.spawn(async move |this, cx| {
                let answer = host
                    .call(
                        "cancel_command_stream",
                        json!({ "requestId": id, "reason": "user" }),
                    )
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.stopping.remove(&id);
                    // "Already ended" is what the click asked for; a kill that
                    // failed is not, and the row keeps saying Running.
                    match answer {
                        Ok(outcome) if outcome["stopped"] == true => {
                            if let Some(row) = this.runs.iter_mut().find(|r| r.process_id == id) {
                                if row.status == RunStatus::Running {
                                    row.status = RunStatus::Stopped;
                                }
                            }
                            cx.emit(RunsEvent::Stopped(run));
                        }
                        Ok(outcome) => {
                            let why = outcome["error"]
                                .as_str()
                                .map(str::trim)
                                .filter(|e| !e.is_empty())
                                .unwrap_or("The process is still running.");
                            this.refused.insert(id.clone(), why.to_owned());
                        }
                        Err(error) => {
                            this.refused.insert(id.clone(), error);
                        }
                    }
                    cx.notify();
                });
            }),
        );
        cx.notify();
    }

    fn dismiss(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.runs.retain(|r| !ids.contains(&r.process_id));
        for id in &ids {
            self.logs.remove(id);
            self.refused.remove(id);
        }
        cx.notify();
        let (host, root) = (self.host.clone(), self.root.clone());
        cx.spawn(async move |this, cx| {
            for id in ids {
                let answer = host
                    .call(
                        "shell_background_run_dismiss",
                        json!({ "workspaceRoot": root, "processId": id }),
                    )
                    .await;
                if let Err(error) = answer {
                    // Put back what is still on disk, and say why.
                    let _ = this.update(cx, |this, cx| {
                        this.reload(cx);
                        this.error = Some(format!("Could not dismiss the run: {error}"));
                        cx.notify();
                    });
                    return;
                }
            }
        })
        .detach();
    }

    fn row(&self, i: usize, run: &Run, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let running = run.status == RunStatus::Running;
        let refused = self.refused.get(&run.process_id);
        let slot = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(theme::icon::MD);
        let mark = if running {
            slot.child(Spinner::new().xsmall().color(c.accent))
        } else if run.failed() {
            slot.text_color(c.removed)
                .child(ui::icon(ui::Name::Close).size(theme::icon::MD))
        } else if run.exit_code == Some(0) {
            slot.text_color(c.added)
                .child(ui::icon(ui::Name::Check).size(theme::icon::MD))
        } else {
            slot.text_color(c.text_subtle)
                .child(ui::icon(ui::Name::Stop).size(theme::icon::MD))
        };
        let id = run.process_id.clone();
        let head = div()
            .id(("run", i))
            .debug_selector(move || format!("run-{i}"))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(t.space.s2)
            .cursor_pointer()
            .tooltip(ui::tooltip(run.command.clone()))
            .child(mark)
            .child(div().flex_1().min_w_0().truncate().child(run.title.clone()))
            .child(
                div()
                    .flex_none()
                    .text_color(if refused.is_some() || run.failed() {
                        c.removed
                    } else {
                        c.text_muted
                    })
                    .child(if refused.is_some() {
                        "Could not stop".to_owned()
                    } else {
                        run.state()
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_output(id.clone(), cx)));
        let id = run.process_id.clone();
        let act = if running {
            let tip = match refused {
                Some(why) => format!("Try again — {why}"),
                None => format!("Stop {}", run.title),
            };
            ui::icon_button(("stop-run", i), ui::Name::Stop, tip, t.control.xs, cx)
                .disabled(self.stopping.contains_key(&run.process_id))
                .on_click(cx.listener(move |this, _, _, cx| this.stop(id.clone(), cx)))
        } else {
            ui::icon_button(
                ("dismiss-run", i),
                ui::Name::Close,
                format!("Dismiss {}", run.title),
                t.control.xs,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.dismiss(vec![id.clone()], cx)))
        };
        let mut row = div()
            .flex()
            .flex_col()
            .flex_none()
            .px(t.space.s3)
            .py(t.space.s1)
            .gap(t.space.s1)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s2)
                    .child(head)
                    .child(
                        div()
                            .debug_selector(move || format!("run-act-{i}"))
                            .child(act),
                    ),
            );
        if let Some(log) = self.logs.get(&run.process_id) {
            let note = |words: String| {
                div()
                    .text_color(c.text_muted)
                    .child(words)
                    .into_any_element()
            };
            row = row.child(match (&run.output_file, &log.error, &log.text) {
                (None, ..) => note("This process is not recording output to a file.".into()),
                (_, Some(error), _) => note(format!("Could not read the output: {error}")),
                (_, _, None) => note("Reading output…".into()),
                (_, _, Some(text)) if text.is_empty() => note("No output yet.".into()),
                (_, _, Some(text)) => crate::fit(("run-log-bar", i), div()
                    .id(("run-log", i))
                    .debug_selector(move || format!("run-log-{i}"))
                    .max_h(theme::BLOCK_MAX_HEIGHT / 2.)
                    .overflow_y_scroll()
                    .track_scroll(&log.scroll)
                    .p(t.space.s2)
                    .rounded(t.radius.md)
                    .bg(c.field)
                    .text_role(Role::Code, cx)
                    .child({
                        // The command's own colours, its control codes taken out.
                        let (plain, styled) = aurora_transcript::ansi::parse(text.trim_end());
                        SelectableText::new(("run-log-text", i), plain)
                            .highlights(aurora_transcript::ansi::highlights(styled, cx))
                    }), &log.scroll)
                    .into_any_element(),
            });
        }
        row.into_any_element()
    }

    fn card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let (running, total) = self.counts().unwrap_or_default();
        let runs = self.runs.clone();
        let rows: Vec<_> = runs
            .iter()
            .enumerate()
            .map(|(i, run)| self.row(i, run, cx))
            .collect();
        let finished: Vec<String> = runs
            .iter()
            .filter(|r| r.status != RunStatus::Running)
            .map(|r| r.process_id.clone())
            .collect();
        let t = theme::get(cx);
        let mut head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.s2)
            .px(t.space.s3)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_role(Role::Strong, cx)
                    .child("Background processes"),
            )
            .child(
                div()
                    .text_color(c.text_muted)
                    .child(format!("{running}/{total}")),
            );
        if !finished.is_empty() {
            head = head.child(
                ui::icon_button(
                    "runs-clear",
                    ui::Name::Close,
                    "Clear finished processes",
                    t.control.xs,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.dismiss(finished.clone(), cx))),
            );
        }
        let mut card = div()
            .flex()
            .flex_col()
            .min_h_0()
            .py(t.space.s2)
            .gap(t.space.s1)
            .text_role(Role::Name, cx)
            .child(head);
        if let Some(error) = &self.error {
            card = card.child(
                div()
                    .px(t.space.s3)
                    .child(ui::inline_error(error.clone(), cx)),
            );
        }
        card.child(crate::fit(
            "run-rows-bar",
            div()
                .id("run-rows")
                .flex()
                .flex_col()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .children(rows),
            &self.scroll,
        ))
        .into_any_element()
    }
}

impl Render for BackgroundRuns {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((running, total)) = self.counts() else {
            return div().into_any_element();
        };
        let t = theme::get(cx);
        let glyph = if running > 0 {
            Spinner::new()
                .xsmall()
                .color(t.color.accent)
                .into_any_element()
        } else {
            ui::icon(ui::Name::ProcessList)
                .size(theme::icon::MD)
                .into_any_element()
        };
        // As high as the line it stands in, and as quiet.
        let chip = ui::button("runs-chip", "", ui::ButtonKind::Ghost, cx)
            .h(t.control.sm.height)
            .px(t.space.s1h)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s1h)
                    .text_role(Role::Quiet, cx)
                    .child(glyph)
                    .child(format!("{running}/{total}")),
            );
        popup(self, "runs-popup", chip, "Background processes", Self::card, true, false, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{tail, TAIL};

    #[test]
    fn a_log_keeps_its_words_and_loses_its_codes() {
        assert_eq!(aurora_transcript::ansi::parse("\x1b[32mready\x1b[0m in 80ms\n").0, "ready in 80ms\n");
        let long = format!("{}end", "é".repeat(TAIL));
        assert!(tail(&long).ends_with("end") && tail(&long).len() <= TAIL);
    }
}

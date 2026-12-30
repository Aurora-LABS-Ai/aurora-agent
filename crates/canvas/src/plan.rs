//! The project's plan as the Canvas tab shows it (today's `PlanCanvas.tsx`).

use std::sync::Arc;

use aurora_host::Host;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{body, Shared};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    pub title: String,
    pub status: String,
    pub run_id: Option<String>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
struct Part {
    step_id: Option<String>,
    content: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub id: String,
    pub title: String,
    pub path: String,
    pub overview: String,
    pub steps: Vec<Step>,
    sections: Vec<Part>,
}

impl Step {
    /// A step left in progress only runs while its chat does.
    pub fn state(&self, running: &[String]) -> &'static str {
        match self.status.as_str() {
            "done" => "Done",
            "failed" => "Failed",
            "skipped" => "Skipped",
            "in_progress" if self.run_id.as_ref().is_some_and(|r| running.contains(r)) => "Running",
            "in_progress" => "Paused",
            _ => "Not started",
        }
    }
}

/// What the person may set by hand, for a step the agent left wrong.
fn actions(state: &str) -> &'static [(&'static str, &'static str)] {
    match state {
        "Not started" => &[("Skip", "skipped")],
        "Paused" => &[("Mark done", "done"), ("Reset to not started", "pending")],
        "Running" => &[],
        _ => &[("Reopen", "pending")],
    }
}

pub struct PlanPanel {
    host: Arc<dyn Host>,
    root: Option<String>,
    pub(crate) plan: Option<Plan>,
    error: Option<String>,
    saving: bool,
    /// The step whose detail is open.
    open: Option<String>,
    _watch: Subscription,
}

impl PlanPanel {
    pub fn new(host: Arc<dyn Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.default_global::<Shared>();
        let watch = cx.observe_global_in::<Shared>(window, |this, window, cx| {
            if cx.global::<Shared>().project != this.root {
                this.plan = None;
                this.load(window, cx);
            }
            cx.notify();
        });
        let changes = host.events("agent_plan_changed");
        cx.spawn_in(window, async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update_in(cx, |this, w, cx| this.load(w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut this = Self {
            host,
            root: None,
            plan: None,
            error: None,
            saving: false,
            open: None,
            _watch: watch,
        };
        this.load(window, cx);
        this
    }

    pub(crate) fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.root = cx.global::<Shared>().project.clone();
        let Some(root) = self.root.clone() else {
            self.plan = None;
            self.error = None;
            cx.notify();
            return;
        };
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = host
                .call("plan_get_active", json!({ "workspaceRoot": root }))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.root.as_deref() == Some(root.as_str()) {
                    this.take(answer, cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, answer: Result<Value, String>, cx: &mut Context<Self>) {
        let read = answer.and_then(|value| {
            serde_json::from_value::<Option<Plan>>(value)
                .map_err(|e| format!("The plan could not be read: {e}"))
        });
        match read {
            Ok(plan) => {
                // What is running opens itself.
                let running = &cx.global::<Shared>().running;
                if let Some(step) = plan
                    .iter()
                    .flat_map(|p| &p.steps)
                    .find(|s| s.state(running) == "Running")
                {
                    self.open = Some(step.id.clone());
                }
                self.plan = plan;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub(crate) fn set_step(
        &mut self,
        step: String,
        status: &'static str,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(plan)) = (self.root.clone(), self.plan.as_ref()) else {
            return;
        };
        let request = json!({ "request": {
            "workspaceRoot": root, "planId": plan.id, "stepId": step, "status": status, "note": Value::Null,
        } });
        let host = self.host.clone();
        self.saving = true;
        cx.spawn(async move |this, cx| {
            let answer = host.call("plan_set_step_status", request).await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                this.take(answer, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn step(
        &self,
        at: usize,
        step: &Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let running = &cx.global::<Shared>().running;
        let state = step.state(running);
        let open = self.open.as_deref() == Some(step.id.as_str());
        let detail = self
            .plan
            .iter()
            .flat_map(|p| &p.sections)
            .find(|s| s.step_id.as_deref() == Some(step.id.as_str()))
            .map(|s| s.content.clone())
            .filter(|c| !c.trim().is_empty());
        let saving = self.saving;
        let buttons: Vec<AnyElement> = actions(state)
            .iter()
            .map(|&(words, status)| {
                let id = step.id.clone();
                let button = ui::button(
                    SharedString::from(format!("step-{status}-{id}")),
                    words,
                    ui::ButtonKind::Secondary,
                    cx,
                );
                ui::Disableable::disabled(button, saving)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_step(id.clone(), status, cx)
                    }))
                    .into_any_element()
            })
            .collect();
        let width = body::room(window, cx);
        let text = detail.map(|d| {
            body::markdown_parts(&format!("plan:{}", step.id), &d, width, window, cx)
        });
        let t = theme::get(cx);
        let (mark, colour) = match state {
            "Done" => (ui::Name::Check, t.color.added),
            "Failed" => (ui::Name::Close, t.color.removed),
            "Running" => (ui::Name::Play, t.color.accent),
            "Paused" => (ui::Name::Pause, t.color.warning),
            _ => (ui::Name::ChevronRight, t.color.text_subtle),
        };
        let id = step.id.clone();
        let selector = format!("plan-step-{at}");
        div()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(t.color.border_subtle)
            .child(
                div()
                    .id(("plan-step", at))
                    .debug_selector(move || selector.clone())
                    .flex()
                    .items_center()
                    .gap(t.space.s2)
                    .py(t.space.s2)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.color.hover))
                    .child(
                        div()
                            .flex_none()
                            .text_color(colour)
                            .child(ui::icon(mark).size(theme::icon::SM)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_role(Role::Name, cx)
                            .child(format!("{}. {}", at + 1, step.title)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_subtle)
                            .child(state),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open = (this.open.as_deref() != Some(id.as_str())).then(|| id.clone());
                        cx.notify();
                    })),
            )
            .when(state == "Paused", |d| {
                d.child(
                    div()
                        .text_role(Role::Help, cx)
                        .text_color(t.color.text_muted)
                        .child("Marked in progress, but no run is working on it now. Send a message to pick it back up."),
                )
            })
            .children(
                step.note
                    .clone()
                    .filter(|_| state != "Paused")
                    .map(|note| {
                        div()
                            .text_role(Role::Help, cx)
                            .text_color(t.color.text_muted)
                            .child(note)
                    }),
            )
            .when(open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space.s2)
                        .pb(t.space.s2)
                        .map(|d| match text {
                            Some(parts) => d.children(parts),
                            None => d.child(
                                div()
                                    .text_role(Role::Help, cx)
                                    .text_color(t.color.text_subtle)
                                    .child("This step has no written detail."),
                            ),
                        })
                        .child(div().flex().flex_wrap().gap(t.space.s2).children(buttons)),
                )
            })
    }
}

impl Render for PlanPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self
            .error
            .clone()
            .map(|e| ui::inline_error(e, cx).into_any_element());
        let Some(plan) = self.plan.clone() else {
            return div().children(error).into_any_element();
        };
        let steps: Vec<AnyElement> = plan
            .steps
            .iter()
            .enumerate()
            .map(|(at, step)| self.step(at, step, window, cx).into_any_element())
            .collect();
        let width = body::room(window, cx);
        let overview = (!plan.overview.trim().is_empty())
            .then(|| body::markdown_parts("plan-overview", &plan.overview, width, window, cx));
        let done = plan.steps.iter().filter(|s| s.status == "done").count();
        let total = plan.steps.len();
        let share = done as f32 / total.max(1) as f32;
        let meter = ui::progress("plan-done", "Steps completed", share, cx);
        let t = theme::get(cx);
        div()
            .id("plan")
            .debug_selector(|| "plan".into())
            .size_full()
            .p(t.space.s4)
            .flex()
            .flex_col()
            .gap(t.space.s3)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap(t.space.s2)
                    .child(
                        div()
                            .min_w_0()
                            .text_role(Role::Strong, cx)
                            .child(plan.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_subtle)
                            .child(format!("{done} of {total} done")),
                    ),
            )
            .child(div().flex_none().child(meter))
            .children(error)
            .children(overview.map(|o| div().flex_none().children(o)))
            .child(div().flex_none().flex().flex_col().children(steps))
            .child(
                div()
                    .flex_none()
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_subtle)
                    .truncate()
                    .child(plan.path.clone()),
            )
            .overflow_y_scrollbar()
            .into_any_element()
    }
}

//! One real request to one model, and what came back (`ModelTestButton.tsx`).
//! The engine builds the request (`provider_test_pick`); this only shows it.
//!
//! The button is a plug, then a tick or an alert. Its answer floats under it
//! while the pointer or the keyboard is on the button. With an answer showing,
//! a click puts it away without sending anything; the next one tests again.

use std::sync::Arc;

use aurora_models::{Model, Models};
use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::parts;

struct Test {
    /// The row as it was tested: a change to it drops the answer.
    of: String,
    /// `None` while the request is out.
    answer: Option<Result<Value, String>>,
}

/// What a report says, line by line.
pub(crate) fn lines(report: &Value) -> Vec<String> {
    let text = |key: &str| report[key].as_str().filter(|s| !s.is_empty());
    let mut out = Vec::new();
    let route: Vec<&str> = [text("wireShape"), text("url")].into_iter().flatten().collect();
    if !route.is_empty() {
        out.push(route.join(" · "));
    }
    let took = report["latencyMs"].as_u64().unwrap_or(0);
    if report["ok"] != true {
        let why = text("error").unwrap_or("No reason was given.");
        out.push(format!("Failed after {took} ms: {why}"));
        return out;
    }
    if let Some(reply) = text("snippet") {
        out.push(reply.to_string());
    }
    let mut facts = vec![format!("{took} ms")];
    if let (Some(i), Some(o)) = (report["inputTokens"].as_u64(), report["outputTokens"].as_u64()) {
        facts.push(format!("{i} in / {o} out"));
    }
    if report["reasoningRequested"] == true {
        facts.push(if report["reasoningReceived"] == true {
            "reasoning received".into()
        } else {
            "reasoning missing".into()
        });
    }
    out.push(facts.join(" · "));
    if let Some(warning) = text("warning") {
        out.push(warning.to_string());
    }
    out
}

/// The test button of one model row, and its answer.
pub(crate) struct ModelTest {
    models: Arc<Models>,
    /// The model row's id.
    row: String,
    test: Option<Test>,
    hovered: bool,
    /// The answer was put away; it stays away until the control is left.
    dismissed: bool,
    focus: FocusHandle,
}

impl ModelTest {
    pub(crate) fn new(models: Arc<Models>, row: String, cx: &mut Context<Self>) -> Self {
        Self {
            models,
            row,
            test: None,
            hovered: false,
            dismissed: false,
            focus: cx.focus_handle(),
        }
    }

    fn model(&self) -> Option<Model> {
        self.models.read(|s| {
            s.providers
                .iter()
                .flat_map(|p| s.models_of(&p.id))
                .find(|m| m.id == self.row)
                .cloned()
        })
    }

    /// The answer, unless the row changed since it was asked.
    fn test_of(&self, model: &Model) -> Option<&Test> {
        self.test.as_ref().filter(|t| t.of == model.updated_at)
    }

    fn press(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model() else { return };
        match self.test_of(&model) {
            Some(test) if test.answer.is_none() => return,
            Some(_) if !self.dismissed => {
                self.dismissed = true;
                return cx.notify();
            }
            _ => {}
        }
        self.dismissed = false;
        let of = model.updated_at.clone();
        self.test = Some(Test { of: of.clone(), answer: None });
        cx.notify();
        let host = self.models.host();
        let selection = model.selection();
        cx.spawn(async move |this, cx| {
            let answer = host
                .call("provider_test_pick", json!({ "selection": selection }))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(test) = this.test.as_mut().filter(|t| t.of == of) {
                    test.answer = Some(answer);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn hover(&mut self, on: bool, cx: &mut Context<Self>) {
        self.hovered = on;
        // Leaving forgets a put-away answer: coming back shows it again.
        if !on {
            self.dismissed = false;
        }
        cx.notify();
    }

    fn said(test: &Test) -> Vec<String> {
        match &test.answer {
            None => vec!["Sending a test message…".to_string()],
            Some(Ok(report)) => lines(report),
            Some(Err(reason)) => vec![format!("Failed: {reason}")],
        }
    }
}

impl Render for ModelTest {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(model) = self.model() else {
            return div().into_any_element();
        };
        let watched = self.hovered || self.focus.contains_focused(window, cx);
        let test = self.test_of(&model);
        let busy = test.is_some_and(|t| t.answer.is_none());
        let failed = test.is_some_and(|t| match &t.answer {
            Some(Ok(report)) => report["ok"] != true,
            Some(Err(_)) => true,
            None => false,
        });
        let icon = match test {
            Some(Test { answer: Some(_), .. }) if failed => ui::Name::Alert,
            Some(Test { answer: Some(_), .. }) => ui::Name::Check,
            _ => ui::Name::Plug,
        };
        let showing = (watched || busy) && !self.dismissed && test.is_some();
        let tip = match () {
            () if busy => "Testing…",
            // The answer is on screen: a tip over it would only cover it.
            () if showing => "",
            () if test.is_some() => "Test model again",
            () => "Test model: sends one real, paid request",
        };
        let said = showing.then(|| test.map(Self::said)).flatten();
        let t = theme::get(cx);
        let (space, size, color) = (t.space, t.control.md, t.color);
        let name = SharedString::from(format!("test-{}", self.row));
        let layer = SharedString::from(format!("model-test:{}", self.row));
        let button = ui::icon_button(name, icon, tip, size, cx)
            .disabled(busy)
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                // A pointer's click puts the pointer on the control, whether or
                // not it was seen arriving.
                if matches!(event, ClickEvent::Mouse(_)) {
                    this.hovered = true;
                }
                this.press(cx);
            }));
        let close = cx.entity().downgrade();
        let panel = said.map(|said| {
            let card = ui::floating(layer.clone(), move |_, cx| {
                // Fails only once the row is gone.
                let _ = close.update(cx, |this, cx| {
                    this.dismissed = true;
                    cx.notify();
                });
            })
            .child(
                div()
                    .debug_selector(|| "test-result".into())
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap(space.s1)
                    .w(theme::MENU_WIDTH * 1.6)
                    .p(space.s3)
                    .rounded(t.radius.md)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(color.border_strong)
                    .bg(color.popover)
                    .shadow(t.shadow.menu.clone())
                    .children(said.into_iter().map(|line| parts::muted(line, cx))),
            );
            div().absolute().top_full().right_0().child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .snap_to_window()
                        .child(card),
                )
                .with_priority(1),
            )
        });
        div()
            .id(SharedString::from(format!("test-hold-{}", self.row)))
            .debug_selector(|| "model-test".into())
            .relative()
            .track_focus(&self.focus)
            .on_hover(cx.listener(|this, on: &bool, _, cx| this.hover(*on, cx)))
            .child(ui::floating_part(layer, button))
            .when_some(panel, |this, panel| this.child(panel))
            .into_any_element()
    }
}

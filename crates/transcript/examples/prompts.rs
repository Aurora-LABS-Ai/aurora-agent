//! The approval bar and the question card with made-up data, to look at.
//!
//! `cargo run --example prompts -- [--state approval|risky|long|sent|error|questions|answered|folded|many] [--light]`
//!
//! `AURORA_SHOT=1` opens it without taking the keyboard.

use std::sync::Arc;

use aurora_chat_model::{
    Item, Prompt, PromptEvent, Question, QuestionOption, ToolCall, ToolStatus, Transcript,
};
use aurora_theme as theme;
use aurora_transcript::{PromptDock, TranscriptView};
use gpui_kit::*;
use serde_json::json;

fn approval(state: &str) -> (&'static str, &'static str, serde_json::Value) {
    match state {
        "approval" => (
            "file_write",
            "Write",
            json!({"path": "src/settings/notifications.rs", "content": "pub struct Sound;\n"}),
        ),
        "long" => (
            "delete_path",
            "Delete",
            json!({"path": "src/apps/agent/components/conversation/work-log/very-long-folder-name/another-one/that-keeps-going/and-going/until-it-cannot-fit.tsx", "recursive": true}),
        ),
        _ => (
            "shell_execute",
            "Run",
            json!({"command": "pnpm run build && pnpm test -- --reporter=verbose", "timeout": 600}),
        ),
    }
}

fn option(id: &str, label: &str) -> QuestionOption {
    QuestionOption {
        id: id.into(),
        label: label.into(),
    }
}

fn questions(many: bool) -> Vec<Question> {
    let mut questions = vec![
        Question {
            id: "q1".into(),
            prompt: "Where should the saved searches live?".into(),
            options: vec![
                option("a", "In the project folder, so they travel with the code"),
                option("b", "In Aurora's own data folder"),
                option("c", "Both, with the project folder winning when the two disagree. This option is long on purpose, to see that it wraps under itself and the box stays on the first line."),
            ],
            allow_multiple: false,
        },
        Question {
            id: "q2".into(),
            prompt: "Which platforms matter now?".into(),
            options: vec![option("w", "Windows"), option("l", "Linux")],
            allow_multiple: true,
        },
    ];
    if many {
        for number in 3..7 {
            questions.push(Question {
                id: format!("q{number}"),
                prompt: format!("Question number {number}: keep the old files?"),
                options: vec![option("y", "Keep them"), option("n", "Remove them")],
                allow_multiple: false,
            });
        }
    }
    questions
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let state = args
        .iter()
        .position(|a| a == "--state")
        .and_then(|at| args.get(at + 1))
        .cloned()
        .unwrap_or_else(|| "questions".into());
    let light = args.iter().any(|a| a == "--light");
    gpui_kit::application()
        .with_assets(aurora_ui::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let appearance = if light {
                theme::Appearance::Light
            } else {
                theme::Appearance::Dark
            };
            theme::init(cx, appearance);
            let quiet = std::env::var_os("AURORA_SHOT").is_some();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT),
                    cx,
                )),
                focus: !quiet,
                ..Default::default()
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Page::new(&state, window, cx))
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the window did not open: {error:#}");
                }
            })
            .detach();
            if !quiet {
                cx.activate(true);
            }
        });
}

struct Page {
    transcript: Entity<TranscriptView>,
    dock: Entity<PromptDock>,
}

impl Page {
    fn new(state: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let asking = matches!(state, "questions" | "answered" | "folded" | "many");
        let (tool, label, input) = approval(state);
        let mut items = vec![Item::User {
            id: "u".into(),
            text: "Add saved searches, and tell me before you change anything.".into(),
            started_at: Some(1),
            ended_at: Some(2),
            pictures: Vec::new(),
        }];
        if !asking {
            items.push(Item::Tool {
                id: "call".into(),
                name: label.into(),
                summary: String::new(),
                status: ToolStatus::Running,
                call: Arc::new(ToolCall {
                    tool: tool.into(),
                    args: input.to_string().into(),
                    args_complete: true,
                    ..ToolCall::default()
                }),
            });
        }
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        transcript.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: "prompts".into(),
                    title: "Prompts".into(),
                    items,
                },
                cx,
            )
        });
        let dock = cx.new(|cx| PromptDock::new(window, cx));
        let followed = transcript.clone();
        dock.update(cx, |dock, cx| {
            dock.follow(followed);
            dock.offer_always(true);
            dock.set_chat(Some("prompts"), cx);
            let prompt = if asking {
                Prompt::Questions {
                    turn_id: "t".into(),
                    tool_use_id: "call".into(),
                    title: "Before I start".into(),
                    questions: questions(state == "many"),
                }
            } else {
                Prompt::Approval {
                    turn_id: "t".into(),
                    tool_use_id: "call".into(),
                    tool: label.into(),
                    summary: String::new(),
                    input: serde_json::to_string_pretty(&input).unwrap_or_default(),
                }
            };
            let event = PromptEvent::Open {
                chat_id: "prompts".into(),
                prompt,
            };
            dock.apply(&event, cx);
            match state {
                "answered" => dock.fill_for_picture(
                    &[(0, "b"), (1, "w"), (1, "l")],
                    (0, "But make it easy to move them later. A second line of this note, to see the box grow."),
                    false,
                    window,
                    cx,
                ),
                "folded" => dock.fill_for_picture(&[(1, "w")], (0, ""), true, window, cx),
                "sent" => dock.press_for_picture(cx),
                "error" => dock.failed("call", "that approval is no longer waiting", cx),
                _ => {}
            }
        });
        Self { transcript, dock }
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.color.conversation)
            .child(div().flex_1().min_h_0().child(self.transcript.clone()))
            .child(div().flex_none().p(t.space.s3).child(self.dock.clone()))
    }
}

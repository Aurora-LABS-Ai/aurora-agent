//! Mini on made-up events: a turn works for two seconds, asks (`--ask`,
//! `--approve`), and replies. What is written or answered in it starts the next
//! one, so all of it can be clicked.
//!
//! `cargo run --example mini -- [--ask] [--approve] [--long] [--light] [--still] [--rest]`

use std::time::{Duration, Instant};

use aurora_chat_model::{
    ChatEvent, Item, Prompt, PromptEvent, Question, QuestionOption, Transcript,
};
use aurora_mini::{Mini, MiniEvent, Now};
use aurora_theme as theme;
use aurora_transcript::{PromptAnswer, PromptDock, TranscriptView};
use gpui_kit::*;

const CHAT: &str = "made-up";
const REPLY: &str = "The export button works again.\n\nThe `Exports` folder had been deleted, so every save failed without a word. It now makes the folder itself, and tells you if it can't save.";
const LONG: &str = "## What changed\n\nEvery export is written to a folder of its own now, named after the day.\n\n- **Names** are kept when they are free\n- A second file of the same name gets a number\n- Nothing is ever written over\n\n```rust\nfn folder(day: Date) -> PathBuf { root().join(day.to_string()) }\n```\n\n| File | Lines |\n|---|---|\n| src/export/folder.rs | 118 |\n| src/export/name.rs | 64 |\n\nThe twelve tests of the export pass, and I opened three of the files it wrote to look at them.";

fn has(flag: &str) -> bool {
    std::env::args().any(|a| a == flag)
}

fn started(id: usize) -> Vec<ChatEvent> {
    let user = Item::User {
        id: format!("u{id}"),
        text: "The export button does nothing. Can you find out why and repair it?".into(),
        started_at: Some(1),
        ended_at: None,
        pictures: Vec::new(),
    };
    vec![
        ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: format!("t{id}"), started_at: 1 },
        ChatEvent::ItemUpsert { chat_id: CHAT.into(), item: user },
    ]
}

fn prompt() -> Option<Prompt> {
    let (turn_id, tool_use_id) = ("t".to_string(), "p".to_string());
    if has("--approve") {
        return Some(Prompt::Approval {
            turn_id,
            tool_use_id,
            tool: "Run".into(),
            summary: String::new(),
            input: r#"{"command": "Remove-Item -Recurse C:\\music\\exports\\old and everything that is in it"}"#.into(),
        });
    }
    has("--ask").then(|| Prompt::Questions {
        turn_id,
        tool_use_id,
        title: "Export".into(),
        questions: vec![Question {
            id: "q".into(),
            prompt: "Which format should exports use?".into(),
            options: ["WAV, 24-bit", "MP3, 320"]
                .map(|label| QuestionOption { id: label.into(), label: label.into() })
                .into(),
            allow_multiple: false,
        }],
    })
}

struct Script {
    transcript: Entity<TranscriptView>,
    prompts: Entity<PromptDock>,
    mini: Entity<Mini>,
    working: Option<Instant>,
    turn: usize,
}

impl Script {
    fn tell(&self, events: Vec<ChatEvent>, cx: &mut Context<Self>) {
        self.transcript.update(cx, |view, cx| {
            for event in events {
                view.apply(&event, cx);
            }
        });
    }

    fn now(&self, doing: &str, cx: &mut Context<Self>) {
        let clock = self.working.map(|at| format!("{}s", 72 + at.elapsed().as_secs()).into());
        let now = Now {
            title: "Export button".into(),
            working: self.working.is_some(),
            doing: Some(doing.to_string().into()),
            clock,
            ready: true,
            problem: None,
        };
        self.mini.update(cx, |mini, cx| mini.set_now(now, cx));
    }

    fn work(&mut self, asks: bool, cx: &mut Context<Self>) {
        self.turn += 1;
        self.working = Some(Instant::now());
        self.tell(started(self.turn), cx);
        self.now("Reading export.rs", cx);
        cx.spawn(async move |this, cx| {
            let pause = |ms| Duration::from_millis(ms); // theme-exempt: the made-up turn
            cx.background_executor().timer(pause(1000)).await;
            let _ = this.update(cx, |this, cx| this.now("Editing export.rs", cx));
            cx.background_executor().timer(pause(1000)).await;
            let _ = this.update(cx, |this, cx| match prompt().filter(|_| asks) {
                Some(prompt) => {
                    let open = PromptEvent::Open { chat_id: CHAT.into(), prompt };
                    this.prompts.update(cx, |dock, cx| dock.apply(&open, cx));
                }
                None => this.reply(cx),
            });
        })
        .detach();
    }

    fn reply(&mut self, cx: &mut Context<Self>) {
        let markdown = if has("--long") { LONG } else { REPLY }.to_string();
        let (chat_id, turn_id) = (CHAT.to_string(), format!("t{}", self.turn));
        let item = Item::Assistant { id: format!("a{}", self.turn), markdown };
        self.tell(
            vec![
                ChatEvent::ItemUpsert { chat_id: chat_id.clone(), item },
                ChatEvent::TurnFinished { chat_id, turn_id },
            ],
            cx,
        );
        self.working = None;
        self.now("", cx);
    }
}

fn main() {
    gpui_kit::application().with_assets(aurora_ui::Assets).run(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, if has("--light") { theme::Appearance::Light } else { theme::Appearance::Dark });
        // Said either way: a server's Windows has its animations off.
        let mut settings = theme::get(cx).settings.clone();
        settings.reduce_motion =
            if has("--still") { theme::ReduceMotion::On } else { theme::ReduceMotion::Off };
        settings.mode = if has("--light") { theme::Mode::Light } else { theme::Mode::Dark };
        theme::apply(cx, &settings);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let parts = std::rc::Rc::new(std::cell::RefCell::new(None));
        let made = parts.clone();
        let opened = aurora_mini::open(None, None, cx, move |window, cx| {
            let transcript = cx.new(|cx| TranscriptView::new(window, cx));
            transcript.update(cx, |view, cx| {
                let empty = Transcript { chat_id: CHAT.into(), title: String::new(), items: Vec::new() };
                view.show(empty, cx);
            });
            let prompts = cx.new(|cx| PromptDock::new(window, cx));
            prompts.update(cx, |dock, cx| {
                dock.follow(transcript.clone());
                dock.set_chat(Some(CHAT), cx);
            });
            *made.borrow_mut() = Some((transcript.clone(), prompts.clone()));
            let now = Now { title: "Export button".into(), working: !has("--rest"), ready: true, ..Now::default() };
            (transcript, prompts, now)
        });
        cx.spawn(async move |cx| {
            let (window, mini) = match opened.await {
                Ok(opened) => opened,
                Err(error) => return eprintln!("the window did not open: {error:#}"),
            };
            let (transcript, prompts) = parts.borrow_mut().take().expect("made with the window");
            let script = cx.update(|cx| {
                cx.new(|cx| {
                    cx.subscribe(&mini, move |this: &mut Script, _, event: &MiniEvent, cx| match event {
                        MiniEvent::Send(text) => {
                            let text = text.clone();
                            this.transcript.update(cx, |view, cx| view.ask(CHAT, text, Vec::new(), Vec::new(), cx));
                            this.work(false, cx);
                        }
                        MiniEvent::Expand | MiniEvent::Close => {
                            let _ = window.update(cx, |_, window, _| window.remove_window());
                        }
                        MiniEvent::Read => {}
                    })
                    .detach();
                    cx.subscribe(&prompts, |this: &mut Script, _, _: &PromptAnswer, cx| {
                        let closed = PromptEvent::Closed { chat_id: CHAT.into(), tool_use_id: "p".into() };
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_millis(60)).await; // theme-exempt: the made-up engine
                            let _ = this.update(cx, |this, cx| {
                                this.prompts.update(cx, |dock, cx| dock.apply(&closed, cx));
                                this.now("Setting the format", cx);
                            });
                            cx.background_executor().timer(Duration::from_millis(1500)).await; // theme-exempt: the made-up turn
                            let _ = this.update(cx, |this, cx| this.reply(cx));
                        })
                        .detach();
                        this.now("Setting the format", cx);
                    })
                    .detach();
                    let mut script = Script { transcript, prompts, mini, working: None, turn: 0 };
                    if !has("--rest") {
                        script.work(true, cx);
                    }
                    script
                })
            });
            // The script lives as long as the program.
            std::mem::forget(script);
        })
        .detach();
    });
}

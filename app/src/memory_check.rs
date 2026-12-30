//! `--memory-check`: made-up data only, no engine. One chat receives a few
//! hundred turns with long outputs, streamed as the engine would, then the
//! window switches among twenty chats many times. The process's memory is
//! printed as it goes; it must level off. One step per frame, then it quits.

use std::sync::Arc;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use gpui_kit::{Context, Window};

use crate::shell::Shell;

const TURNS: usize = 300;
const CHATS: usize = 20;
const TURNS_PER_SMALL_CHAT: usize = 30;
const ROUNDS: usize = 15;
const LONG: &str = "memory-long";

#[derive(Default)]
pub struct MemoryCheck {
    /// Items of the long chat, as they would be read back from disk.
    long: Vec<Item>,
    turn: usize,
    switch: usize,
}

impl MemoryCheck {
    /// Do the next step on the next frame.
    pub fn schedule(window: &mut Window, cx: &mut Context<Shell>) {
        cx.on_next_frame(window, |shell, window, cx| shell.memory_step(window, cx));
    }
}

impl Shell {
    fn memory_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut check) = self.memory_check.take() else {
            return;
        };
        if check.turn == 0 && check.switch == 0 {
            report("start");
            self.show_made_up(LONG, Vec::new(), cx);
        }
        if check.turn < TURNS {
            self.stream_turn(&mut check, cx);
            if check.turn % 25 == 0 {
                report(&format!("long chat, {} turns", check.turn));
            }
        } else if check.switch < ROUNDS * CHATS {
            let ix = check.switch % CHATS;
            let (id, items) = if ix == 0 {
                (LONG.to_string(), check.long.clone())
            } else {
                let id = format!("memory-{ix}");
                let items = (0..TURNS_PER_SMALL_CHAT).flat_map(|t| turn_items(&id, t)).collect();
                (id, items)
            };
            self.show_made_up(&id, items, cx);
            check.switch += 1;
            if check.switch % CHATS == 0 {
                report(&format!("round {} of {ROUNDS}, {CHATS} chats", check.switch / CHATS));
            }
        } else {
            report("end");
            cx.quit();
            return;
        }
        self.memory_check = Some(check);
        cx.notify();
        MemoryCheck::schedule(window, cx);
    }

    fn show_made_up(&mut self, chat_id: &str, items: Vec<Item>, cx: &mut Context<Self>) {
        self.selected = Some(chat_id.to_string());
        self.title = format!("Memory check: {chat_id}").into();
        let transcript = Transcript {
            chat_id: chat_id.to_string(),
            title: self.title.to_string(),
            items,
        };
        self.transcript
            .update(cx, |view, cx| view.show(transcript, cx));
    }

    /// One turn of the long chat, delivered as live events.
    fn stream_turn(&mut self, check: &mut MemoryCheck, cx: &mut Context<Self>) {
        let turn = check.turn;
        let turn_id = format!("turn-{turn}");
        let items = turn_items(LONG, turn);
        check.long.extend(items.iter().cloned());
        check.turn += 1;
        let chat_id = LONG.to_string();
        self.transcript.update(cx, |view, cx| {
            view.apply(
                &ChatEvent::TurnStarted {
                    chat_id: chat_id.clone(),
                    turn_id: turn_id.clone(),
                    started_at: 0,
                },
                cx,
            );
            for item in items {
                // Words arrive in pieces.
                if let Item::Assistant { id, markdown } = &item {
                    let empty = Item::Assistant {
                        id: id.clone(),
                        markdown: String::new(),
                    };
                    view.apply(&ChatEvent::ItemUpsert { chat_id: chat_id.clone(), item: empty }, cx);
                    for piece in markdown.as_bytes().chunks(200) {
                        view.apply(
                            &ChatEvent::TextDelta {
                                chat_id: chat_id.clone(),
                                item_id: id.clone(),
                                text: String::from_utf8_lossy(piece).into_owned(),
                            },
                            cx,
                        );
                    }
                } else {
                    view.apply(&ChatEvent::ItemUpsert { chat_id: chat_id.clone(), item }, cx);
                }
            }
            view.apply(&ChatEvent::TurnFinished { chat_id, turn_id }, cx);
        });
    }
}

/// A question, a thought, a command with about 20 KB of output and a reply
/// with a table and code.
fn turn_items(chat: &str, turn: usize) -> Vec<Item> {
    let line = format!("{chat} turn {turn}: compiling crate and checking the results, all fine\n");
    let output: Arc<str> = line.repeat(20 * 1024 / line.len()).into();
    let code: String = (0..30)
        .map(|n| format!("    let value_{n} = compute({turn}, {n}); // {chat}\n"))
        .collect();
    let markdown = format!(
        "## Step {turn}\n\nThe check passed. Details for **{chat}**:\n\n\
         | File | Result |\n|---|---|\n| `a.rs` | ok |\n| `b.rs` | ok |\n\n\
         ```rust\nfn step_{turn}() {{\n{code}}}\n```\n"
    );
    vec![
        Item::User {
            id: format!("{chat}-u{turn}"),
            text: format!("Please run step {turn} and tell me what changed."),
            started_at: None,
            ended_at: None,
            pictures: Vec::new(),
        },
        Item::Thinking {
            id: format!("{chat}-k{turn}"),
            text: line.repeat(20),
            started_at: None,
            duration_ms: Some(1200),
        },
        Item::Tool {
            id: format!("{chat}-t{turn}"),
            name: "Run".into(),
            summary: format!("cargo test step_{turn}"),
            status: ToolStatus::Done,
            call: Arc::new(ToolCall {
                tool: "shell_execute".into(),
                args: format!("{{\"command\":\"cargo test step_{turn}\"}}").into(),
                args_complete: true,
                result: Some(output),
                ..Default::default()
            }),
        },
        Item::Assistant {
            id: format!("{chat}-a{turn}"),
            markdown,
        },
    ]
}

/// Print the process's private and working-set memory.
#[cfg(target_os = "windows")]
fn report(step: &str) {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the struct is the size stated in `cb`; the handle is this process.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::addr_of_mut!(counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    };
    if ok == 0 {
        println!("memory {step}: could not be read");
        return;
    }
    println!(
        "memory {step}: private {} MB, working set {} MB",
        counters.PrivateUsage / (1024 * 1024),
        counters.WorkingSetSize / (1024 * 1024),
    );
}

#[cfg(not(target_os = "windows"))]
fn report(step: &str) {
    println!("memory {step}: not measured on this system");
}

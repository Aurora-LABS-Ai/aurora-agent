//! The open chat's items and how engine events change them. No drawing.

use std::sync::Arc;

use aurora_chat_model::{
    push_tail, ChatEvent, EventKind, Item, Picture, ToolStatus, Transcript, LIVE_OUTPUT_MAX,
};

#[derive(Default)]
pub(crate) struct Chat {
    pub id: String,
    pub items: Vec<Item>,
    /// A turn is running in this chat.
    pub running: bool,
    pub failure: Option<String>,
    /// Where the running turn.s items start: a call is only looked for there.
    turn_from: usize,
    /// Just shown, with no turn heard of yet.
    opened: bool,
    /// The person's message is shown and the engine has not answered yet.
    asking: Option<Asking>,
    /// A turn has started and its first item is still to come.
    opening: bool,
    /// The message that has just opened a turn.
    opener: Option<Opener>,
}

/// The row of a message on its way to the engine, until it gives its own id.
pub(crate) const SENDING: &str = "sending";

/// What to put back if the message is refused.
struct Asking {
    failure: Option<String>,
}

/// A message that opened a turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Opener {
    pub id: String,
    /// It was shown before the engine had it, as [`SENDING`].
    pub was_shown: bool,
}

pub(crate) fn id_of(item: &Item) -> &str {
    match item {
        Item::User { id, .. }
        | Item::Assistant { id, .. }
        | Item::Thinking { id, .. }
        | Item::Tool { id, .. }
        | Item::Event { id, .. }
        | Item::Request { id, .. } => id,
    }
}

/// The title of the note a failed reply leaves.
pub(crate) const FAILED_TITLE: &str = "The reply failed";

/// What sets a repeated call id apart from the turn that used it first. A
/// provider may give the same ids again; a row is its turn and its call id.
const REPEAT: char = '\u{1f}';

/// The id the engine knows: what goes back to it from a row.
pub(crate) fn call_id(id: &str) -> &str {
    id.split(REPEAT).next().unwrap_or(id)
}

/// Give a tool item an id no row before it has.
fn distinct(item: &mut Item, before: &[Item]) {
    if let Item::Tool { id, .. } = item {
        let used = before
            .iter()
            .filter(|other| matches!(other, Item::Tool { id: seen, .. } if call_id(seen) == id))
            .count();
        if used > 0 {
            *id = format!("{id}{REPEAT}{used}");
        }
    }
}

fn append(text: &Arc<str>, more: &str) -> Arc<str> {
    let mut joined = String::with_capacity(text.len() + more.len());
    joined.push_str(text);
    joined.push_str(more);
    joined.into()
}

impl Chat {
    pub fn show(&mut self, transcript: Transcript) {
        self.id = transcript.chat_id;
        self.items = Vec::with_capacity(transcript.items.len());
        self.turn_from = 0;
        self.opened = true;
        for mut item in transcript.items {
            distinct(&mut item, &self.items);
            if matches!(item, Item::User { .. }) {
                self.turn_from = self.items.len();
            }
            self.items.push(item);
        }
        self.running = false;
        self.failure = None;
        self.asking = None;
        self.opening = false;
        self.opener = None;
    }

    /// The person sent this: it is in the chat from now on. `false` while a
    /// reply runs or another message is still on its way.
    pub fn ask(&mut self, text: String, pictures: Vec<Picture>, now: i64) -> bool {
        if self.running || self.asking.is_some() {
            return false;
        }
        let failure = self.failure.take();
        if let Some(error) = &failure {
            self.keep_failure(error.clone());
        }
        self.asking = Some(Asking { failure });
        self.items.push(Item::User {
            id: SENDING.into(),
            text,
            started_at: Some(now),
            ended_at: None,
            pictures,
        });
        true
    }

    /// The turn the message `id` opened never said that it ended (Aurora was
    /// closed in the middle of it). It is over: the next message opens a turn of
    /// its own instead of being filed as one more line in this one.
    pub fn close_turn_of(&mut self, id: &str) {
        let Some(from) = self.items.iter().position(|item| id_of(item) == id) else {
            return;
        };
        // After everything that was said in it.
        let last = self.items[from..]
            .iter()
            .filter_map(|item| match item {
                Item::User { started_at, .. } => *started_at,
                _ => None,
            })
            .max();
        if let Item::User { started_at, ended_at, .. } = &mut self.items[from] {
            if ended_at.is_none() {
                *ended_at = last.or(*started_at).map(|at| at + 1).or(Some(1));
            }
        }
    }

    /// It was not sent: the chat is as it was. `false` when nothing was on its
    /// way.
    pub fn unask(&mut self) -> bool {
        let Some(asking) = self.asking.take() else {
            return false;
        };
        self.items.retain(|item| id_of(item) != SENDING);
        let kept = matches!(self.items.last(), Some(Item::Event { title, .. }) if title == FAILED_TITLE);
        if asking.failure.is_some() && kept {
            self.items.pop();
            self.failure = asking.failure;
        }
        true
    }

    /// The person's message waits for the engine.
    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    /// The message that opened a turn with the last event, once.
    pub fn take_opener(&mut self) -> Option<Opener> {
        self.opener.take()
    }

    /// The error of a reply stays in the chat, under the reply that failed.
    fn keep_failure(&mut self, error: String) {
        let id = format!("failed{REPEAT}{}", self.items.len());
        let title = FAILED_TITLE.to_string();
        self.items.push(Item::Event { id, kind: EventKind::Notice, title, text: error.into() });
    }

    /// The first item of a turn just started. The person's own message, shown
    /// since they sent it, becomes the engine's in its place.
    fn open_with(&mut self, item: &Item) -> bool {
        // A message the chat holds already is only told its end.
        if !std::mem::take(&mut self.opening) || self.items.iter().any(|old| id_of(old) == id_of(item)) {
            return false;
        }
        let Item::User { id, .. } = item else {
            return false;
        };
        let shown = self
            .asking
            .is_some()
            .then(|| self.items.iter_mut().find(|old| id_of(old) == SENDING))
            .flatten();
        self.opener = Some(Opener { id: id.clone(), was_shown: shown.is_some() });
        let Some(old) = shown else {
            return false;
        };
        *old = item.clone();
        self.asking = None;
        true
    }

    /// The item an event means. While a turn runs, a tool item of an earlier
    /// turn is never it, whatever its call id.
    fn item(&mut self, id: &str) -> Option<&mut Item> {
        let from = if self.running { self.turn_from } else { 0 };
        // Events are about the newest items, so search from the end.
        self.items
            .iter_mut()
            .enumerate()
            .rev()
            .find(|(at, item)| match item {
                Item::Tool { id: row, .. } => *at >= from && call_id(row) == id,
                other => id_of(other) == id,
            })
            .map(|(_, item)| item)
    }

    /// Whether, after the message `id` and before the next one, something
    /// other than the person started a reply. A background ending or a report
    /// that follows a finished reply did; one that arrives inside a running
    /// turn follows a tool result.
    pub fn woken_since(&self, id: &str) -> bool {
        let Some(from) = self.items.iter().position(|item| id_of(item) == id) else {
            return false;
        };
        let mut last_was_reply = false;
        for item in &self.items[from + 1..] {
            match item {
                Item::User { started_at, ended_at, .. }
                    if started_at.is_some() && ended_at.is_some() =>
                {
                    return false
                }
                Item::Event { kind: EventKind::BackgroundEnded | EventKind::AgentReport, .. }
                    if last_was_reply =>
                {
                    return true
                }
                Item::Request { .. } => {}
                other => last_was_reply = matches!(other, Item::Assistant { .. }),
            }
        }
        false
    }

    /// The chat was opened in the middle of a turn: its rows are still that
    /// turn's, and it began at the last message.
    pub fn joined(&mut self, running: bool) {
        self.running = running;
        if running {
            self.opened = false;
            self.turn_from = self
                .items
                .iter()
                .rposition(|item| matches!(item, Item::User { .. }))
                .unwrap_or(0);
            // Read back from disk, a call with no answer yet says it failed.
            // In a turn under way it is waiting (for an approval, an answer,
            // or its own end) and looks it.
            let from = self.turn_from.min(self.items.len());
            for item in &mut self.items[from..] {
                if let Item::Tool { status, call, .. } = item {
                    if *status == ToolStatus::Failed && call.result.is_none() && call.error.is_none() {
                        *status = ToolStatus::Running;
                    }
                }
            }
        }
    }

    /// Whether a note in the chat says this background run was stopped.
    pub fn was_stopped(&self, process_id: &str) -> bool {
        self.items.iter().any(|item| {
            matches!(item, Item::Event { kind: EventKind::BackgroundEnded, title, text, .. }
                if title.starts_with("Stopped") && text.contains(process_id))
        })
    }

    /// Take one event. `false` when it changed nothing here.
    pub fn apply(&mut self, event: &ChatEvent) -> bool {
        let chat = match event {
            ChatEvent::TurnStarted { chat_id, .. }
            | ChatEvent::ItemUpsert { chat_id, .. }
            | ChatEvent::TextDelta { chat_id, .. }
            | ChatEvent::ArgsDelta { chat_id, .. }
            | ChatEvent::OutputDelta { chat_id, .. }
            | ChatEvent::TurnFinished { chat_id, .. }
            | ChatEvent::TurnFailed { chat_id, .. } => chat_id,
        };
        if *chat != self.id {
            return false;
        }
        if let ChatEvent::ItemUpsert { item, .. } = event {
            if self.open_with(item) {
                return true;
            }
        }
        match event {
            ChatEvent::TurnStarted { .. } => {
                self.running = true;
                // A failed reply stays in the chat when the next one starts:
                // the engine says the turn started before it gives the new
                // message, so the error goes at the end, under the failed one.
                if let Some(error) = self.failure.take() {
                    self.keep_failure(error);
                }
                self.opening = true;
                // Joining a turn already under way, its rows are here: it
                // began at the last message.
                let under_way = std::mem::take(&mut self.opened) && self.items.iter().any(|item| {
                    matches!(item, Item::Tool { status: ToolStatus::Running, .. })
                });
                self.turn_from = match under_way {
                    true => self
                        .items
                        .iter()
                        .rposition(|item| matches!(item, Item::User { .. }))
                        .unwrap_or(0),
                    false => self.items.len(),
                };
            }
            ChatEvent::ItemUpsert { item, .. } => match self.item(id_of(item)) {
                // The row keeps its own id; the event carries the call's.
                Some(old) => {
                    let row = id_of(old).to_string();
                    *old = item.clone();
                    if let Item::Tool { id, .. } = old {
                        *id = row;
                    }
                }
                None => {
                    let mut item = item.clone();
                    distinct(&mut item, &self.items);
                    self.items.push(item);
                }
            },
            ChatEvent::TextDelta { item_id, text, .. } => match self.item(item_id) {
                Some(Item::Assistant { markdown, .. }) => markdown.push_str(text),
                Some(Item::Thinking { text: thought, .. }) => thought.push_str(text),
                _ => return false,
            },
            ChatEvent::ArgsDelta { item_id, text, .. } => match self.item(item_id) {
                Some(Item::Tool { call, .. }) => {
                    let call = Arc::make_mut(call);
                    call.args = append(&call.args, text);
                }
                _ => return false,
            },
            ChatEvent::OutputDelta { item_id, text, .. } => match self.item(item_id) {
                Some(Item::Tool { call, .. }) => {
                    let call = Arc::make_mut(call);
                    // Live output only: the end of it, so a long command
                    // cannot grow without limit. The result has the whole.
                    let mut output = String::with_capacity(
                        (call.output.len() + text.len()).min(LIVE_OUTPUT_MAX),
                    );
                    output.push_str(&call.output);
                    push_tail(&mut output, text);
                    call.output = output.into();
                }
                _ => return false,
            },
            ChatEvent::TurnFinished { .. } => self.running = false,
            ChatEvent::TurnFailed { error, .. } => {
                self.running = false;
                self.failure = Some(error.clone());
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aurora_chat_model::ToolCall;

    /// 50 MB of output, in the pieces the engine sends.
    #[test]
    fn a_command_that_prints_for_long_keeps_only_the_end() {
        let mut chat = Chat::default();
        chat.id = "c".into();
        chat.items = vec![Item::Tool {
            id: "k".into(),
            name: "Run".into(),
            summary: "build".into(),
            status: ToolStatus::Running,
            call: Default::default(),
        }];
        let piece = format!("{}é\n", "x".repeat(32 * 1024 - 3));
        let started = std::time::Instant::now();
        for _ in 0..1600 {
            assert!(chat.apply(&ChatEvent::OutputDelta {
                chat_id: "c".into(),
                item_id: "k".into(),
                text: piece.clone(),
            }));
        }
        println!("50 MB of output took {:?}", started.elapsed());
        let Item::Tool { call, .. } = &chat.items[0] else {
            panic!("not a tool")
        };
        println!("kept {} bytes", call.output.len());
        assert!(call.output.len() <= aurora_chat_model::LIVE_OUTPUT_MAX);
        assert!(call.output.ends_with("é\n"));
    }

    fn call(id: &str, args: &str) -> Item {
        Item::Tool {
            id: id.into(),
            name: "Read".into(),
            summary: String::new(),
            status: ToolStatus::Running,
            call: Arc::new(ToolCall {
                tool: "file_read".into(),
                args: args.into(),
                ..ToolCall::default()
            }),
        }
    }

    fn user(id: &str) -> Item {
        Item::User {
            id: id.into(),
            text: "go".into(),
            started_at: None,
            ended_at: None,
            pictures: Vec::new(),
        }
    }

    fn rows(chat: &Chat) -> Vec<String> {
        chat.items
            .iter()
            .filter_map(|item| match item {
                Item::Tool { call, .. } => Some(call.args.to_string()),
                _ => None,
            })
            .collect()
    }

    fn turn(chat: &mut Chat, n: u32) {
        let chat_id = String::new;
        chat.apply(&ChatEvent::TurnStarted { chat_id: chat_id(), turn_id: n.to_string(), started_at: 1 });
        chat.apply(&ChatEvent::ItemUpsert { chat_id: chat_id(), item: user(&format!("u{n}")) });
        for id in ["c1", "c2"] {
            chat.apply(&ChatEvent::ItemUpsert { chat_id: chat_id(), item: call(id, "") });
            chat.apply(&ChatEvent::ArgsDelta { chat_id: chat_id(), item_id: id.into(), text: format!("{n}{id}") });
        }
        chat.apply(&ChatEvent::TurnFinished { chat_id: chat_id(), turn_id: n.to_string() });
    }

    #[test]
    fn two_turns_with_the_same_call_ids_keep_every_row() {
        let mut chat = Chat::default();
        turn(&mut chat, 1);
        turn(&mut chat, 2);
        assert_eq!(rows(&chat), ["1c1", "1c2", "2c1", "2c2"]);
        let ids: Vec<&str> = chat.items.iter().map(id_of).collect();
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "{ids:?}");
    }

    #[test]
    fn a_call_waiting_for_approval_does_not_look_failed_on_return() {
        let failed = |id: &str, result: Option<&str>| Item::Tool {
            id: id.into(),
            name: "Run".into(),
            summary: String::new(),
            status: ToolStatus::Failed,
            call: Arc::new(ToolCall { result: result.map(Into::into), ..ToolCall::default() }),
        };
        let mut chat = Chat::default();
        chat.show(Transcript {
            chat_id: String::new(),
            title: String::new(),
            items: vec![failed("old", None), user("u"), failed("done", Some("no")), failed("waits", None)],
        });
        chat.joined(true);
        let states: Vec<ToolStatus> = chat
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Tool { status, .. } => Some(status.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(states, [ToolStatus::Failed, ToolStatus::Failed, ToolStatus::Running]);
    }

    #[test]
    fn a_failed_replys_error_stays_under_it_when_the_next_message_goes() {
        let mut chat = Chat::default();
        chat.apply(&ChatEvent::ItemUpsert { chat_id: String::new(), item: user("u1") });
        chat.apply(&ChatEvent::TurnFailed { chat_id: String::new(), turn_id: "t".into(), error: "no answer".into() });
        // The engine's own order: the turn, then the message.
        chat.apply(&ChatEvent::TurnStarted { chat_id: String::new(), turn_id: "n".into(), started_at: 2 });
        chat.apply(&ChatEvent::ItemUpsert { chat_id: String::new(), item: user("u2") });
        assert!(matches!(&chat.items[1], Item::Event { text, .. } if &**text == "no answer"));
        assert_eq!(id_of(&chat.items[2]), "u2");
        assert_eq!(chat.failure, None);
    }

    #[test]
    fn a_reply_a_background_job_started_has_no_retry() {
        let reply = |id: &str| Item::Assistant { id: id.into(), markdown: "done".into() };
        let ending = Item::Event {
            id: "e".into(),
            kind: EventKind::BackgroundEnded,
            title: "build".into(),
            text: "".into(),
        };
        let mut chat = Chat::default();
        chat.items = vec![user("u1"), call("c1", "a"), ending.clone(), reply("r1")];
        assert!(!chat.woken_since("u1"), "it arrived inside the turn");
        chat.items = vec![user("u1"), reply("r1"), ending, reply("r2")];
        assert!(chat.woken_since("u1"));
    }

    #[test]
    fn a_reopened_chat_tells_repeated_ids_apart() {
        let mut chat = Chat::default();
        chat.show(Transcript {
            chat_id: String::new(),
            title: String::new(),
            items: vec![user("u1"), call("c1", "a"), user("u2"), call("c1", "b")],
        });
        assert_eq!(rows(&chat), ["a", "b"]);
        assert_ne!(id_of(&chat.items[1]), id_of(&chat.items[3]));
        assert_eq!(call_id(id_of(&chat.items[3])), "c1");
    }
}

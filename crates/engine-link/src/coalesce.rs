//! Join text pieces that arrive faster than the window can draw, without
//! holding back the first one. The same for a reply's words, a call's
//! arguments and a command's output.

use std::mem::{discriminant, Discriminant};
use std::time::{Duration, Instant};

use aurora_chat_model::ChatEvent;

/// One screen refresh at 60 a second.
pub const WINDOW: Duration = Duration::from_millis(16);

/// What two pieces must share to be joined, and the piece's text.
fn piece(event: &mut ChatEvent) -> Option<((Discriminant<ChatEvent>, &str, &str), &mut String)> {
    let kind = discriminant(event);
    match event {
        ChatEvent::TextDelta { chat_id, item_id, text }
        | ChatEvent::ArgsDelta { chat_id, item_id, text }
        | ChatEvent::OutputDelta { chat_id, item_id, text } => Some(((kind, chat_id, item_id), text)),
        _ => None,
    }
}

#[derive(Default)]
pub struct Coalescer {
    waiting: Option<ChatEvent>,
    /// When text last went out.
    sent: Option<Instant>,
}

impl Coalescer {
    /// Take one event; returns what to send now, in order.
    pub fn push(&mut self, mut event: ChatEvent, now: Instant) -> Vec<ChatEvent> {
        let mut out = Vec::new();
        if piece(&mut event).is_none() {
            out.extend(self.flush(now));
            out.push(event);
            return out;
        }
        if let (Some(held), Some((key, text))) = (self.waiting.as_mut(), piece(&mut event)) {
            if let Some((held_key, held_text)) = piece(held) {
                if held_key == key {
                    held_text.push_str(text);
                    if self.due().is_some_and(|due| now >= due) {
                        out.extend(self.flush(now));
                    }
                    return out;
                }
            }
        }
        out.extend(self.flush(now));
        if self.sent.is_none_or(|sent| now.duration_since(sent) >= WINDOW) {
            self.sent = Some(now);
            out.push(event);
        } else {
            self.waiting = Some(event);
        }
        out
    }

    /// When the held text must go out, if any is held.
    pub fn due(&self) -> Option<Instant> {
        self.waiting.as_ref()?;
        self.sent.map(|sent| sent + WINDOW)
    }

    pub fn flush(&mut self, now: Instant) -> Option<ChatEvent> {
        let event = self.waiting.take()?;
        self.sent = Some(now);
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta(item: &str, text: &str) -> ChatEvent {
        ChatEvent::TextDelta { chat_id: "c".into(), item_id: item.into(), text: text.into() }
    }

    #[test]
    fn the_first_piece_goes_at_once_and_quick_ones_are_joined() {
        let (mut c, t) = (Coalescer::default(), Instant::now());
        assert_eq!(c.push(delta("a", "1"), t), vec![delta("a", "1")]);
        assert!(c.push(delta("a", "2"), t + Duration::from_millis(3)).is_empty());
        assert!(c.push(delta("a", "3"), t + Duration::from_millis(6)).is_empty());
        assert_eq!(c.due(), Some(t + WINDOW));
        assert_eq!(c.flush(t + WINDOW), Some(delta("a", "23")));
        assert_eq!(c.due(), None);
    }

    #[test]
    fn held_text_goes_before_anything_else_and_order_is_kept() {
        let (mut c, t) = (Coalescer::default(), Instant::now());
        c.push(delta("a", "1"), t);
        c.push(delta("a", "2"), t);
        assert_eq!(c.push(delta("b", "x"), t), vec![delta("a", "2")]);
        let end = ChatEvent::TurnFinished { chat_id: "c".into(), turn_id: "t".into() };
        assert_eq!(c.push(end.clone(), t), vec![delta("b", "x"), end]);
    }

    #[test]
    fn a_piece_after_a_pause_is_not_held() {
        let (mut c, t) = (Coalescer::default(), Instant::now());
        c.push(delta("a", "1"), t);
        assert_eq!(c.push(delta("a", "2"), t + WINDOW), vec![delta("a", "2")]);
    }

    #[test]
    fn a_calls_arguments_and_its_output_are_not_mixed() {
        let (mut c, t) = (Coalescer::default(), Instant::now());
        let args = ChatEvent::ArgsDelta { chat_id: "c".into(), item_id: "k".into(), text: "a".into() };
        let printed = ChatEvent::OutputDelta { chat_id: "c".into(), item_id: "k".into(), text: "o".into() };
        c.push(args.clone(), t);
        c.push(args.clone(), t);
        assert_eq!(c.push(printed, t), vec![args]);
    }
}

//! Which model a message is sent with. The button in the message box is the only
//! answer to "which model": sending reads it back from the button, and nothing
//! may be sent before the open chat's saved model has been read. A chat that
//! has sent a message keeps that model.

/// What the open chat has saved, as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatPick {
    /// `None` until the chat's saved model and Plan mode have been read.
    saved: Option<Saved>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Saved {
    model: Option<String>,
    plan: Option<bool>,
}

impl ChatPick {
    /// Another chat is opening: nothing is known about it yet.
    pub fn forget(&mut self) {
        self.saved = None;
    }

    /// The engine answered for the open chat.
    pub fn read(&mut self, model: Option<String>, plan: Option<bool>) {
        self.saved = Some(Saved { model, plan });
    }

    pub fn is_known(&self) -> bool {
        self.saved.is_some()
    }

    /// What to put on the button: the chat's own model and Plan mode. `asked`
    /// is `--model`, which stands in for a chat that has no model of its own.
    pub fn show(&self, asked: Option<&str>) -> (Option<String>, Option<bool>) {
        let saved = self.saved.clone().unwrap_or_default();
        (saved.model.or_else(|| asked.map(str::to_string)), saved.plan)
    }

    /// A message went through with `sent`; `button` is what the button says
    /// now. Returns the model to put on the button so that the chat keeps it,
    /// or `None` when there is nothing to change (or the person has picked
    /// another one meanwhile).
    pub fn sent(&mut self, sent: &str, button: &str) -> Option<String> {
        if button != sent {
            return None;
        }
        let saved = self.saved.get_or_insert_default();
        if saved.model.as_deref() == Some(sent) {
            return None;
        }
        saved.model = Some(sent.to_string());
        Some(sent.to_string())
    }
}

/// What a message is sent with: exactly the button's words, never the engine's
/// own default. `None`: the model is not known yet, so nothing is sent.
pub fn to_send(button: String) -> Option<String> {
    Some(button).filter(|model| !model.is_empty())
}

/// Whether Send is on.
pub struct Ready {
    pub connected: bool,
    /// False while a model asked for with `--model` has not been found.
    pub asked_found: bool,
    pub pick_known: bool,
    pub sending: bool,
    pub chat_open: bool,
    /// The button names a model that may be sent with.
    pub model_ok: bool,
}

impl Ready {
    pub fn can_send(&self) -> bool {
        self.connected
            && self.asked_found
            && self.pick_known
            && !self.sending
            && self.chat_open
            && self.model_ok
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use aurora_models::sample::{self, Db};
    use aurora_models::Models;
    use serde_json::json;

    use super::*;

    /// The made-up host answers at once, so one poll is enough.
    fn now<T>(future: impl Future<Output = T>) -> T {
        let mut context = Context::from_waker(Waker::noop());
        match pin!(future).poll(&mut context) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("the made-up host did not answer at once"),
        }
    }

    /// Two models; `acme:one` is the selected one.
    fn models() -> std::sync::Arc<Models> {
        let mut db = Db::default();
        db.providers = vec![sample::provider("acme", "Acme", "sk-test", true)];
        db.models = vec![sample::model("acme", "one", 0), sample::model("acme", "two", 1)];
        db.settings.insert("selectedModel".into(), json!("acme:one"));
        let (host, _db) = sample::host(db);
        let models = Models::new(host);
        now(models.load()).expect("made-up providers load");
        models
    }

    /// What the button says for this pick, as the model picker works it out.
    fn button(models: &Models, pick: &ChatPick) -> String {
        let (pinned, _) = pick.show(None);
        models.read(|s| s.chat_model(pinned.as_deref(), false))
    }

    fn ready() -> Ready {
        Ready {
            connected: true,
            asked_found: true,
            pick_known: true,
            sending: false,
            chat_open: true,
            model_ok: true,
        }
    }

    #[test]
    fn send_is_off_while_the_button_names_no_usable_model() {
        assert!(!Ready { model_ok: false, ..ready() }.can_send());
    }

    #[test]
    fn send_is_off_until_the_chats_model_is_read() {
        let mut pick = ChatPick::default();
        assert!(!pick.is_known());
        assert!(!Ready { pick_known: pick.is_known(), ..ready() }.can_send());
        pick.read(None, None);
        assert!(Ready { pick_known: pick.is_known(), ..ready() }.can_send());
        pick.forget();
        assert!(!pick.is_known(), "the next chat starts unknown");
    }

    #[test]
    fn nothing_is_sent_without_a_model_on_the_button() {
        assert_eq!(to_send(String::new()), None);
        assert_eq!(to_send("acme:one".into()).as_deref(), Some("acme:one"));
    }

    #[test]
    fn what_is_sent_is_what_the_button_says() {
        let models = models();
        let mut pick = ChatPick::default();
        pick.read(Some("acme:two".into()), None);
        // The chat's own model, not the selected one.
        assert_eq!(to_send(button(&models, &pick)).as_deref(), Some("acme:two"));
    }

    #[test]
    fn a_sent_chat_keeps_its_model() {
        let models = models();
        let mut pick = ChatPick::default();
        pick.read(None, Some(true));
        let sent = to_send(button(&models, &pick)).expect("a model");
        assert_eq!(sent, "acme:one");

        assert_eq!(pick.sent(&sent, &button(&models, &pick)).as_deref(), Some("acme:one"));
        now(models.set_selected_model("acme:two")).expect("selected");
        assert_eq!(button(&models, &pick), "acme:one", "it no longer follows the selected model");
        assert_eq!(pick.show(None).1, Some(true), "the mode is kept");
        assert_eq!(pick.sent(&sent, "acme:one"), None, "nothing left to change");
    }

    #[test]
    fn a_model_picked_while_sending_is_not_undone() {
        let mut pick = ChatPick::default();
        pick.read(None, None);
        assert_eq!(pick.sent("acme:one", "acme:two"), None);
        assert_eq!(pick.show(None).0, None);
    }

    #[test]
    fn the_command_line_model_stands_in_only_for_a_chat_without_one() {
        let mut pick = ChatPick::default();
        pick.read(None, None);
        assert_eq!(pick.show(Some("acme:two")).0.as_deref(), Some("acme:two"));
        pick.read(Some("acme:one".into()), None);
        assert_eq!(pick.show(Some("acme:two")).0.as_deref(), Some("acme:one"));
    }
}

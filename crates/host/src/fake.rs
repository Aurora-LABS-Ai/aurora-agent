//! A [`Host`] with no engine: it answers from a table, sends the events it is
//! told to, and remembers what was called.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use serde_json::Value;

use crate::Host;

/// One call a test can look back at.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub command: String,
    pub args: Value,
}

type Answer = Arc<dyn Fn(&Value) -> Result<Value, String> + Send + Sync>;

#[derive(Default)]
struct State {
    answers: HashMap<String, Answer>,
    calls: Vec<Call>,
    listeners: HashMap<String, Vec<async_channel::Sender<Value>>>,
}

#[derive(Default)]
pub struct FakeHost {
    state: Mutex<State>,
}

impl FakeHost {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panicking test leaves the table whole.
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Always answer `command` with `value`.
    pub fn answer(&self, command: &str, value: Value) -> &Self {
        self.answer_with(command, move |_| Ok(value.clone()))
    }

    /// Always fail `command` with `error`.
    pub fn fail(&self, command: &str, error: &str) -> &Self {
        let error = error.to_string();
        self.answer_with(command, move |_| Err(error.clone()))
    }

    /// Answer `command` from its arguments.
    pub fn answer_with(
        &self,
        command: &str,
        answer: impl Fn(&Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> &Self {
        self.state().answers.insert(command.to_string(), Arc::new(answer));
        self
    }

    /// Send an event to everyone listening for `name`.
    pub fn emit(&self, name: &str, payload: Value) {
        if let Some(listeners) = self.state().listeners.get_mut(name) {
            listeners.retain(|listener| listener.try_send(payload.clone()).is_ok());
        }
    }

    /// Every call so far, oldest first.
    pub fn calls(&self) -> Vec<Call> {
        self.state().calls.clone()
    }
}

#[async_trait]
impl Host for FakeHost {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        let answer = {
            let mut state = self.state();
            state.calls.push(Call { command: command.to_string(), args: args.clone() });
            state.answers.get(command).cloned()
        };
        match answer {
            // Run outside the lock: an answer may emit an event.
            Some(answer) => answer(&args),
            None => Err(format!("unknown command `{command}`")),
        }
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        let (send, receive) = async_channel::unbounded();
        self.state().listeners.entry(name.to_string()).or_default().push(send);
        receive
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        let waker = std::task::Waker::noop();
        let mut context = std::task::Context::from_waker(waker);
        let mut future = std::pin::pin!(future);
        loop {
            if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut context) {
                return out;
            }
        }
    }

    #[test]
    fn answers_from_the_table_and_remembers_the_call() {
        let host = FakeHost::new();
        host.answer("get_app_settings", json!({"theme": "dark"})).fail("boom", "disk is full");
        assert_eq!(run(host.call("get_app_settings", json!({}))), Ok(json!({"theme": "dark"})));
        assert_eq!(run(host.call("boom", json!({"a": 1}))), Err("disk is full".to_string()));
        assert_eq!(run(host.call("nope", json!({}))), Err("unknown command `nope`".to_string()));
        assert_eq!(host.calls()[1], Call { command: "boom".into(), args: json!({"a": 1}) });
    }

    #[test]
    fn events_reach_whoever_listens_for_that_name() {
        let host = FakeHost::new();
        let listening = host.events("usage-updated");
        host.emit("other", json!(1));
        host.emit("usage-updated", json!(2));
        assert_eq!(listening.try_recv(), Ok(json!(2)));
        assert!(listening.try_recv().is_err());
    }
}

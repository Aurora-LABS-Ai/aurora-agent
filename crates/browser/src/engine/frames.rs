//! Frames from another site (sign-in boxes, payment fields). Chromium runs each
//! in a process of its own, where the page's DevTools calls do not reach.
//! Attached, each gets a "session" of its own on the same in-process channel.
use super::shared::{Reply, Shared};
use cef::*;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

/// Frames a page may have attached at once; an advertising page has dozens.
const MOST: usize = 40;

/// One attached frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub session: String,
    /// The frame's id, which is also how its parent knows it.
    pub target: String,
    /// The session of the frame holding it; `None` when the page itself does.
    pub parent: Option<String>,
}

/// Ask to be told of every frame that needs a session. Frames are not held
/// until their scripts are in: held, one in Chromium's off-screen mode never
/// loaded again, so a frame's first script can run before ours.
pub(super) fn auto_attach() -> Value {
    json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true })
}

impl Shared {
    /// Send one method to an attached frame. UI thread only; see `send_call`
    /// for why the number is taken here.
    pub(super) fn send_in(&self, host: &BrowserHost, session: &str, method: &str, params: &Value, reply: Option<Reply>) -> i32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(reply) = reply {
            self.pending.lock().unwrap().insert(id, reply);
        }
        let message = json!({ "id": id, "sessionId": session, "method": method, "params": params }).to_string();
        if host.send_dev_tools_message(Some(message.as_bytes())) == 0 {
            self.answer(id, Err("the DevTools message was not accepted".into()));
        }
        id
    }

    /// A raw message. `true` when it belonged to a frame and is dealt with.
    pub(super) fn frame_message(&self, host: Option<BrowserHost>, message: &[u8]) -> bool {
        // Cheap look first: the page's own traffic is most of it, and its
        // pictures and bodies are large.
        if !message.windows(11).any(|w| w == b"\"sessionId\"") {
            return false;
        }
        let Ok(value) = serde_json::from_slice::<Value>(message) else { return false; };
        let session = value["sessionId"].as_str();
        let method = value["method"].as_str().unwrap_or_default();
        if method == "Target.attachedToTarget" {
            self.attached(host, session, &value["params"]);
            return true;
        }
        if method == "Target.detachedFromTarget" {
            let gone = value["params"]["sessionId"].as_str().unwrap_or_default().to_owned();
            self.frames.lock().unwrap().retain(|f| f.session != gone && f.parent.as_deref() != Some(gone.as_str()));
            return true;
        }
        if session.is_none() {
            return false;
        }
        if let Some(id) = value["id"].as_i64() {
            let result = if value["error"].is_null() { Ok(value["result"].clone()) } else { Err(value["error"].to_string()) };
            self.answer(id as i32, result);
        }
        true
    }

    fn attached(&self, host: Option<BrowserHost>, parent: Option<&str>, params: &Value) {
        let (Some(host), Some(session)) = (host, params["sessionId"].as_str()) else { return; };
        let info = &params["targetInfo"];
        if info["type"] != "iframe" {
            return;
        }
        {
            let mut frames = self.frames.lock().unwrap();
            if frames.len() < MOST {
                frames.push(Frame {
                    session: session.to_owned(),
                    target: info["targetId"].as_str().unwrap_or_default().to_owned(),
                    parent: parent.map(str::to_owned),
                });
            }
        }
        self.send_in(&host, session, "Page.enable", &json!({}), None);
        self.send_in(&host, session, "Page.addScriptToEvaluateOnNewDocument", &json!({ "source": super::NO_ASKS }), None);
        self.send_in(&host, session, "Target.setAutoAttach", &auto_attach(), None);
    }
}

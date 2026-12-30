//! What a page asked the network for, from DevTools' `Network.*` events.
//! Only the address, method, status, size and time are kept: no header and no
//! body is stored here, so no cookie or token is either.
use serde_json::Value;
use std::time::Instant;

const KEPT: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: String,
    pub method: String,
    pub url: String,
    /// Document, Script, XHR, Fetch, Image…
    pub kind: String,
    pub status: Option<u16>,
    /// Why it never got an answer.
    pub failed: Option<String>,
    pub bytes: u64,
    started: f64,
    pub millis: Option<u64>,
}

impl Request {
    pub fn is_failure(&self) -> bool {
        self.failed.is_some() || self.status.is_some_and(|s| s >= 400)
    }

    pub fn is_done(&self) -> bool {
        self.millis.is_some()
    }
}

#[derive(Default)]
pub struct Traffic {
    requests: Vec<Request>,
    changed: Option<Instant>,
}

fn words(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

impl Traffic {
    pub fn apply(&mut self, event: &str, params: &Value) {
        let id = words(&params["requestId"]);
        let time = params["timestamp"].as_f64().unwrap_or(0.);
        match event {
            "Network.requestWillBeSent" => {
                // A new page: what the last one asked for is history.
                if params["type"] == "Document" && params["loaderId"] == params["requestId"] && params["redirectResponse"].is_null() {
                    self.requests.clear();
                }
                self.requests.retain(|r| r.id != id);
                if self.requests.len() >= KEPT {
                    self.requests.remove(0);
                }
                let url = words(&params["request"]["url"]);
                self.requests.push(Request {
                    id,
                    method: words(&params["request"]["method"]),
                    // A data: address is the whole file; its kind is enough.
                    url: if url.starts_with("data:") { "data:…".into() } else { url },
                    kind: words(&params["type"]),
                    status: None,
                    failed: None,
                    bytes: 0,
                    started: time,
                    millis: None,
                });
            }
            "Network.responseReceived" => {
                if let Some(request) = self.find(&id) {
                    request.status = params["response"]["status"].as_u64().map(|s| s as u16);
                }
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                let failed = (event == "Network.loadingFailed").then(|| words(&params["errorText"]));
                let bytes = params["encodedDataLength"].as_f64().unwrap_or(0.) as u64;
                if let Some(request) = self.find(&id) {
                    request.failed = failed;
                    request.bytes = bytes;
                    request.millis = Some(((time - request.started).max(0.) * 1000.) as u64);
                }
            }
            _ => return,
        }
        self.changed = Some(Instant::now());
    }

    fn find(&mut self, id: &str) -> Option<&mut Request> {
        self.requests.iter_mut().find(|r| r.id == id)
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.clone()
    }

    /// How long nothing has been in flight; `None` while something is.
    pub fn quiet_for(&self) -> Option<std::time::Duration> {
        // A stream that never ends is not something to wait for.
        let waiting = self.requests.iter().any(|r| !r.is_done() && r.kind != "EventSource" && r.kind != "WebSocket");
        (!waiting).then(|| self.changed.map_or(std::time::Duration::MAX, |at| at.elapsed()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn requests_are_followed_to_their_end_and_a_new_page_starts_over() {
        let mut traffic = Traffic::default();
        let sent = |id: &str, kind: &str, url: &str| json!({ "requestId": id, "loaderId": if kind == "Document" { id } else { "d" }, "type": kind, "timestamp": 1.0, "request": { "method": "GET", "url": url } });
        traffic.apply("Network.requestWillBeSent", &sent("d", "Document", "https://a.example/"));
        traffic.apply("Network.requestWillBeSent", &sent("x", "Fetch", "https://a.example/api"));
        assert!(traffic.quiet_for().is_none());
        traffic.apply("Network.responseReceived", &json!({ "requestId": "x", "response": { "status": 500 } }));
        traffic.apply("Network.loadingFinished", &json!({ "requestId": "x", "timestamp": 1.25, "encodedDataLength": 42 }));
        traffic.apply("Network.loadingFailed", &json!({ "requestId": "d", "timestamp": 1.5, "errorText": "net::ERR" }));
        let all = traffic.requests();
        assert_eq!((all[1].status, all[1].bytes, all[1].millis, all[1].is_failure()), (Some(500), 42, Some(250), true));
        assert!(all[0].is_failure() && traffic.quiet_for().is_some());
        traffic.apply("Network.requestWillBeSent", &sent("e", "Document", "https://b.example/"));
        assert_eq!(traffic.requests().len(), 1);
    }
}

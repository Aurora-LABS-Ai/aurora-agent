//! Frames from another site, nested both ways: listed, read, clicked and
//! filled through `browser_do`, with their passwords still hidden.
use super::agents::Run;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;

/// Two names for this PC are two sites, so each frame gets its own process.
pub(super) fn serve() -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        // A thread for each: Chromium opens spare connections that say nothing,
        // and one of those would hold up everything behind it.
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut request = [0; 4096];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let page = match request.split_whitespace().nth(1).unwrap_or("/") {
                    "/inner" => include_str!("../../pages/frames-inner.html"),
                    "/deep" => include_str!("../../pages/frames-deep.html"),
                    _ => include_str!("../../pages/frames-outer.html"),
                };
                let body = page.replace("PORT", &port.to_string());
                let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(answer.as_bytes());
            });
        }
    });
    Ok(port)
}

pub(super) async fn steps(run: &mut Run) {
    let port = match serve() {
        Ok(port) => port,
        Err(error) => {
            run.check("local server", &error.to_string(), &["never"], &[]);
            return;
        }
    };
    let _ = run.call("a", "browser_navigate", json!({ "url": format!("http://127.0.0.1:{port}/") })).await;
    let _ = run.call("a", "browser_wait_for", json!({ "text": "Outer page" })).await;
    let listed = run.call("a", "browser_do", json!({ "action": "list", "role": "button" })).await;
    run.check("buttons in other sites' frames", &listed, &["Pay now", "Deeper", "localhost"], &["ERROR"]);
    let answer = run.call("a", "browser_do", json!({ "action": "click", "role": "button", "name": "Pay now" })).await;
    run.check("click in another site's frame", &answer, &["Pay now"], &["ERROR"]);
    let answer = run.call("a", "browser_do", json!({ "action": "click", "role": "button", "name": "Deeper" })).await;
    run.check("click two frames down", &answer, &["Deeper"], &["ERROR"]);
    let answer = run.call("a", "browser_do", json!({ "action": "fill", "role": "textbox", "name": "Card name", "value": "made up" })).await;
    run.check("fill in another site's frame", &answer, &["fill"], &["ERROR"]);
    let read = run.call("a", "browser_do", json!({ "action": "read" })).await;
    run.check("the frames read back what happened", &read, &["Outer page", "Paid", "Deep clicked", "named made up", "passkeys refused true", "echo [hidden]"], &["frame-s3cret", "ERROR"]);
    let listed = run.call("a", "browser_do", json!({ "action": "list" })).await;
    run.check("no password in the list", &listed, &["Card name"], &["frame-s3cret", "ERROR"]);
}

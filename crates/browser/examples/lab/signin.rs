//! Does a sign-in outlast the program? (`--signin`, run twice with
//! `AURORA_BROWSER_PROFILE` set.) A server of our own on this PC sets a session
//! cookie; the next run is asked whether it still sends it.
use crate::engine::Page;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

const SETTLE: Duration = Duration::from_millis(1_500); // theme-exempt: test pacing

/// Serve `/in` (sets the cookie), `/data` (a made-up answer holding secrets)
/// and `/` (says which cookie came with it).
pub fn serve() -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let cookie = request.lines().find_map(|l| l.strip_prefix("Cookie: ")).unwrap_or("none");
            let set = if request.starts_with("GET /in ") { "Set-Cookie: sid=made-up; HttpOnly; Path=/\r\n" } else { "" };
            let body = if request.starts_with("GET /data ") {
                r#"{"user":"ann","password":"hunter2","access_token":"made-up-token-value"}"#.to_owned()
            } else {
                format!("<meta charset=utf-8><body>{cookie}")
            };
            let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{set}Cache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    Ok(port)
}

async fn visit(page: &Page, address: &str) -> String {
    page.navigate(address);
    tokio::time::sleep(SETTLE).await;
    let answer = page.evaluate("document.body.innerText").await.unwrap_or_else(|e| json!(e));
    answer.as_str().unwrap_or_default().to_owned()
}

pub async fn run() -> String {
    let port = match serve() {
        Ok(port) => port,
        Err(error) => return format!("FAIL no local server: {error}"),
    };
    let (bell, _painted) = async_channel::bounded(1);
    let (tell, _events) = async_channel::bounded(64);
    let page = Page::open("about:blank", 800, 600, 1.0, bell, tell, Vec::new());
    tokio::time::sleep(SETTLE).await;
    let before = visit(&page, &format!("http://127.0.0.1:{port}/")).await;
    visit(&page, &format!("http://127.0.0.1:{port}/in")).await;
    let after = visit(&page, &format!("http://127.0.0.1:{port}/")).await;
    page.close();
    tokio::time::sleep(SETTLE).await;
    format!("cookie at start: {before}\ncookie after signing in: {after}\n")
}

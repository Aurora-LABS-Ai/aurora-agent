//! `--raise <kind>`: one thing a page can do to raise a window, once per start,
//! so a window that does appear has one cause. The watcher in `headless.rs`
//! ends the program if it does. Recorded: did the page still answer, and what
//! the agent would be told.
use crate::engine::{input, Page};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

const SETTLE: Duration = Duration::from_millis(2_000); // theme-exempt: test pacing
const PATIENCE: Duration = Duration::from_secs(8); // theme-exempt: how long a page may take to answer

const MAIN: &str = include_str!("../../pages/raise.html");

/// Two names for this PC are two sites, so the frame gets its own process.
fn serve() -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let path = request.split_whitespace().nth(1).unwrap_or("/");
            let (status, extra, body) = match path {
                "/auth" => ("401 Unauthorized", "WWW-Authenticate: Basic realm=\"made up\"\r\n", "locked".to_owned()),
                "/printer" => ("200 OK", "", "<script>window.print(); document.title='printed'</script>".to_owned()),
                "/frames" => ("200 OK", "", format!("<meta charset=utf-8><iframe src=\"http://localhost:{port}/printer\"></iframe>")),
                _ => ("200 OK", "", MAIN.to_owned()),
            };
            let answer = format!("HTTP/1.1 {status}\r\nContent-Type: text/html\r\n{extra}Cache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    Ok(port)
}

/// What the page is made to do. `userGesture` is set, as for a real click.
fn script(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "alert" => "alert('made up'); 1",
        "confirm" => "String(confirm('made up?'))",
        "prompt" => "String(prompt('made up name'))",
        "beforeunload" => "window.onbeforeunload = (e) => { e.preventDefault(); e.returnValue = 'stay'; }; setTimeout(() => location.href = '/', 300); 1",
        "print" => "window.print(); 1",
        // Harmless: what `print` is now, without calling it.
        "printsrc" => "const f = document.createElement('iframe'); document.body.append(f); String(window.print) + ' | fresh frame: ' + String(f.contentWindow.print) + ' | render hook ran: ' + window.__aurora_frame + '/' + f.contentWindow.__aurora_frame",
        "blankprint" => "const f = document.createElement('iframe'); document.body.append(f); f.contentWindow.print(); 1",
        "file" => "document.getElementById('file').click(); 1",
        "color" => "document.getElementById('color').click(); 1",
        "picker" => "window.showSaveFilePicker().then(() => 'chosen', (e) => e.name); 1",
        "download" => "document.getElementById('save').click(); 1",
        "permission" => "Notification.requestPermission().then((r) => document.getElementById('out').textContent = r); 1",
        "camera" => "navigator.mediaDevices.getUserMedia({ video: true }).then(() => 'on', (e) => document.getElementById('out').textContent = e.name); 1",
        "device" => "navigator.usb.requestDevice({ filters: [] }).then(() => 'chosen', (e) => document.getElementById('out').textContent = e.name); 1",
        "protocol" => "document.getElementById('proto').click(); 1",
        "protocolscript" => "location.href = 'aurora-made-up-scheme:hello'; 1",
        "passkey" => "navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32), timeout: 30000, userVerification: 'required' } }).then(() => 'signed', (e) => document.getElementById('out').textContent = e.name); 1",
        // Done outside the page's script.
        "ctrlp" | "auth" | "frameprint" | "isoprint" | "passkeylocal" => "1",
        _ => return None,
    })
}

async fn ask(page: &Page, expression: &str) -> String {
    let call = page.devtools("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true, "userGesture": true }));
    match tokio::time::timeout(PATIENCE, call).await {
        Err(_) => "no answer".into(),
        Ok(Err(error)) => format!("error {error}"),
        Ok(Ok(answer)) => match &answer["result"]["value"] {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        },
    }
}

async fn isolated(page: &Page, expression: &str) -> String {
    let tree = match page.devtools("Page.getFrameTree", json!({})).await {
        Ok(tree) => tree,
        Err(error) => return format!("error {error}"),
    };
    let world = page.devtools("Page.createIsolatedWorld", json!({ "frameId": tree["frameTree"]["frame"]["id"] })).await;
    let Ok(world) = world else { return format!("error {world:?}") };
    let call = page.devtools("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true, "userGesture": true, "contextId": world["executionContextId"] }));
    match tokio::time::timeout(PATIENCE, call).await {
        Err(_) => "no answer".into(),
        Ok(answer) => answer.map_or_else(|e| e, |a| a["result"]["value"].to_string()),
    }
}

pub async fn run(kind: &str) -> String {
    let Some(script) = script(kind) else {
        return format!("FAIL unknown kind {kind}");
    };
    let port = match serve() {
        Ok(port) => port,
        Err(error) => return format!("FAIL no local server: {error}"),
    };
    let home = format!("http://127.0.0.1:{port}/");
    let (bell, _painted) = async_channel::bounded(1);
    let (tell, _events) = async_channel::bounded(64);
    let page = Page::open("about:blank", 800, 600, 1.0, bell, tell, Vec::new());
    tokio::time::sleep(SETTLE).await;
    page.navigate(&home);
    tokio::time::sleep(SETTLE).await;
    let did = ask(&page, script).await;
    match kind {
        "ctrlp" => {
            let held = input::Modifiers { control: true, ..Default::default() };
            page.focus(true);
            input::down("p", held).into_iter().for_each(|key| page.key(key));
            input::up("p", held).into_iter().for_each(|key| page.key(key));
        }
        "auth" => page.navigate(&format!("{home}auth")),
        "frameprint" => page.navigate(&format!("{home}frames")),
        _ => {}
    }
    // Chromium's own `print`, from a script world our replacement is not in:
    // only Chromium's setting stands between this and a dialog.
    let mut did = did;
    // Passkeys work only on a name, not an IP address.
    if kind == "passkeylocal" {
        page.navigate(&format!("http://localhost:{port}/"));
        tokio::time::sleep(SETTLE).await;
        // Called only once all three are seen to be the replacements: a real
        // passkey window belongs to Windows, where the watcher could not
        // close it.
        let guarded = "(async () => { \
            const real = [navigator.credentials.get, CredentialsContainer.prototype.get, CredentialsContainer.prototype.create]; \
            if (!real.every((f) => String(f).includes('passkey-refused'))) return 'NOT CALLED: not replaced'; \
            const key = { challenge: new Uint8Array(32), rp: { name: 'made up' }, user: { id: new Uint8Array(8), name: 'made up', displayName: 'made up' }, pubKeyCredParams: [{ type: 'public-key', alg: -7 }] }; \
            const tried = (call) => call.then(() => 'answered', (e) => 'refused ' + e.name); \
            return await tried(navigator.credentials.get({ publicKey: key })) + ', ' + await tried(navigator.credentials.create({ publicKey: key })); \
        })()";
        let call = page.devtools("Runtime.evaluate", json!({ "expression": guarded, "returnByValue": true, "awaitPromise": true, "userGesture": true }));
        did = match tokio::time::timeout(PATIENCE, call).await {
            Ok(Ok(answer)) => answer["result"]["value"].to_string(),
            other => format!("{other:?}"),
        };
    }
    if kind == "isoprint" {
        did = isolated(&page, "String(window.print) + ' -> ' + String(window.print())").await;
    }
    tokio::time::sleep(SETTLE * 2).await;
    let alive = ask(&page, "1 + 1").await;
    let shown = ask(&page, "(document.getElementById('out') || {}).textContent || document.title").await;
    let told = page.notices();
    let console = page.console();
    page.close();
    tokio::time::sleep(SETTLE).await;
    let verdict = if alive == "2" { "PASS" } else { "FAIL" };
    format!("{verdict} {kind}: script answered {did}; page after {alive}; page shows \"{shown}\"\ntold: {told:?}\nconsole: {console:?}\n")
}

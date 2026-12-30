//! Deterministic PTY recording. No child processes, engine, network or real project.
use aurora_host::FakeHost;
use std::sync::{Arc,atomic::{AtomicU32,Ordering}};
use serde_json::{json,Value};

pub const LOG:&str=concat!(
    "\x1b[1;36mPS\x1b[0m D:\\demo\\orbit> cargo test\r\n",
    "   \x1b[32mCompiling\x1b[0m orbit v0.4.0\r\n",
    "   Building   8%\r\x1b[2K   Building  74%\r\x1b[2K   \x1b[32mFinished\x1b[0m in 1.42s\r\n\r\n",
    "running 4 tests\r\n",
    "test layout::narrow ... \x1b[32mok\x1b[0m\r\n",
    "test input::paste ... \x1b[32mok\x1b[0m\r\n",
    "test text::wide ... \x1b[32mok\x1b[0m\r\n",
    "test text::combining ... \x1b[32mok\x1b[0m\r\n\r\n",
    "test result: \x1b[1;32mok\x1b[0m. 4 passed; 0 failed\r\n\r\n",
    "\x1b[1;36mPS\x1b[0m D:\\demo\\orbit> orbit preview\r\n",
    "\x1b[33mPreview\x1b[0m   東京 · Cafe\u{301}\r\n",
    "\x1b[94mhttps://example.test/orbit\x1b[0m\r\n\r\n",
    "\x1b[1;36mPS\x1b[0m D:\\demo\\orbit> "
);
pub const FULL:&str=concat!("\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l\x1b[7m Orbit   /   tasks                   \x1b[0m",
    "\x1b[3;2H\x1b[32mReady\x1b[0m   Web server\x1b[4;2H\x1b[32mReady\x1b[0m   File watcher",
    "\x1b[5;2H\x1b[33mIdle\x1b[0m    Indexer\x1b[8;2H\x1b[36mq\x1b[0m  Return to the shell");

pub fn host()->Arc<FakeHost>{
    let host=Arc::new(FakeHost::new());
    let next=AtomicU32::new(1);
    host.answer("shell_profiles_get",json!({"profiles":[
        {"id":"pwsh","label":"PowerShell","exe":"pwsh","enabled":true,"health":{"state":"ok"}},
        {"id":"bash","label":"Bash","exe":"bash","enabled":true,"health":{"state":"ok"}}]}))
        .answer_with("terminal_pty_open_events",move |_| Ok(json!({"id":next.fetch_add(1,Ordering::Relaxed),"exe":"demo"})))
        .answer("terminal_pty_resize",Value::Null).answer("terminal_pty_kill",Value::Null)
        .answer("terminal_pty_running",json!([{"name":"orbit"}]));
    let weak=Arc::downgrade(&host);
    host.answer_with("terminal_pty_attach_events",move |a|{
        let id=&a["id"];
        if let Some(h)=weak.upgrade(){h.emit(&format!("terminal-pty-{id}"),json!({"kind":"data","data":if id==1{LOG}else{FULL}}));}
        Ok(Value::Null)
    });
    let weak=Arc::downgrade(&host);
    host.answer_with("terminal_pty_write",move |a|{
        if let Some(h)=weak.upgrade(){
            let text=match a["data"].as_str().unwrap_or_default(){"q"=>"\x1b[?1049l\x1b[?25h$ ","\r"=>"\r\n$ ","\x7f"=>"\x08 \x08",other=>other};
            h.emit(&format!("terminal-pty-{}",a["id"]),json!({"kind":"data","data":text}));
        }
        Ok(Value::Null)
    });
    host
}

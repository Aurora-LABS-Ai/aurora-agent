#[path="../examples/support/mod.rs"] mod support;
use aurora_panels::terminal::Terminal;
use aurora_theme as theme;
use gpui_kit::{TestAppContext, Modifiers, MouseButton, point, size, ScrollEvent, ScrollDelta, px};
use serde_json::json;

#[gpui_kit::test]
fn input_selection_resize_and_agent_events(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);
    cx.update(|cx|theme::init(cx,theme::Appearance::Dark));
    let host=support::host();
    let (term,cx)=cx.add_window_view(|_,cx| Terminal::new(host.clone(),None,cx));
    cx.simulate_resize(size(theme::COLUMN_WIDTH,theme::WINDOW_MIN_HEIGHT));
    cx.run_until_parked();
    assert_eq!(cx.update(|_,cx|term.read(cx).active_id()),Some(1));
    assert!(cx.update(|_,cx|term.read(cx).with_screen(|s|s.vt().contents().contains("東京")).unwrap()));
    let area=cx.debug_bounds("vt").unwrap();
    cx.simulate_click(area.center(),Modifiers::default());
    cx.simulate_input("hi");
    cx.simulate_keystrokes("ctrl-c");
    let writes=||host.calls().iter().filter(|c|c.command=="terminal_pty_write").map(|c|c.args["data"].as_str().unwrap().to_owned()).collect::<String>();
    assert_eq!(writes(),"hi\x03");
    let p=area.origin+point(px(2.),px(2.));
    let q=p+point(theme::ICON_RAIL_WIDTH,px(0.));
    cx.simulate_mouse_down(p,MouseButton::Left,Modifiers::default());
    cx.simulate_mouse_move(q,MouseButton::Left,Modifiers::default());
    cx.simulate_mouse_up(q,MouseButton::Left,Modifiers::default());
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(writes(),"hi\x03");
    cx.simulate_keystrokes("ctrl-v");
    assert!(writes().starts_with("hi\x03PS"));
    let dims=cx.update(|_,cx|term.read(cx).dimensions());
    cx.simulate_keystrokes("ctrl-=");
    cx.run_until_parked();
    assert!(cx.update(|_,cx|term.read(cx).dimensions().1)<dims.1);
    cx.simulate_keystrokes("ctrl-0");
    cx.run_until_parked();
    assert_eq!(dims,cx.update(|_,cx|term.read(cx).dimensions()));
    cx.simulate_resize(size(theme::WINDOW_WIDTH,theme::WINDOW_HEIGHT));cx.run_until_parked();
    assert_ne!(dims,cx.update(|_,cx|term.read(cx).dimensions()));
    assert!(host.calls().iter().any(|c|c.command=="terminal_pty_resize"));
    host.emit("terminal-pty-1",json!({"kind":"data","data":"line\r\n".repeat(400)}));cx.run_until_parked();
    let at=cx.debug_bounds("vt").unwrap().center();
    cx.simulate_mouse_move(at,None,Modifiers::default());
    cx.simulate_event(ScrollEvent{position:at,delta:ScrollDelta::Lines(point(0.,4.)),..Default::default()});
    cx.run_until_parked();
    let (history,offset)=cx.update(|_,cx|term.read(cx).with_screen(|s|(s.vt().scrollback_len(),s.vt().scrollback())).unwrap());
    assert!(offset>0,"wheel did not scroll: {offset} of {history}");
    host.emit("terminal-pty-1",json!({"kind":"data","data":"more\r\n"}));cx.run_until_parked();
    assert_eq!(cx.update(|_,cx|term.read(cx).with_screen(|s|s.missed())),Some(1));
    host.emit("terminal-opened",json!({"id":9,"title":"Orbit","shell":"bash"}));cx.run_until_parked();
    assert_eq!(cx.update(|_,cx|term.read(cx).active_id()),Some(9));
    assert!(cx.update(|_,cx|term.read(cx).with_screen(|s|s.vt().alternate_screen()).unwrap()));
    host.emit("terminal-pty-9",json!({"kind":"exit","code":1}));cx.run_until_parked();
    cx.update(|window,cx|term.update(cx,|t,cx|t.request_close(2,window,cx)));
    assert_eq!(cx.update(|_,cx|term.read(cx).count()),1);
    assert!(!host.calls().iter().any(|c|c.command=="terminal_pty_open" || c.command=="terminal_pty_attach"));
}

#[gpui_kit::test]
fn release_streams_and_large_replays(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);
    cx.update(|cx|theme::init(cx,theme::Appearance::Dark));
    let host=support::host();
    let (term,cx)=cx.add_window_view(|_,cx| Terminal::new(host.clone(),None,cx));
    cx.run_until_parked();
    for key in 1..=64 {
        let id=cx.update(|_,cx|term.read(cx).active_id().unwrap());
        host.emit(&format!("terminal-pty-{id}"),json!({"kind":"data","data":format!("\x1b[?1049l{}","row\r\n".repeat(12000))}));
        host.emit(&format!("terminal-pty-{id}"),json!({"kind":"exit","code":0}));
        cx.run_until_parked();
        assert_eq!(cx.update(|_,cx|term.read(cx).with_screen(|s|s.vt().scrollback_len())),Some(10000));
        cx.update(|window,cx|term.update(cx,|t,cx|t.request_close(key,window,cx)));
        cx.run_until_parked();
        cx.update(|_,cx|term.update(cx,|t,cx| {
            assert_eq!(t.count(),0);assert!(t.with_screen(|_|()).is_none());
            t.suspend();t.resume(cx);t.create("pwsh","test",cx);
        }));cx.run_until_parked();
    }
    cx.update(|_,cx|term.update(cx,|t,_|t.suspend()));
    host.emit("terminal-opened",json!({"id":400,"title":"after hide","shell":"bash"}));cx.run_until_parked();
    assert_eq!(cx.update(|_,cx|term.read(cx).count()),1);
}

#[gpui_kit::test]
fn fifty_mib_through_the_host(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);
    cx.update(|cx|theme::init(cx,theme::Appearance::Dark));
    let host=support::host();
    let (term,cx)=cx.add_window_view(|_,cx| Terminal::new(host.clone(),None,cx));
    cx.simulate_resize(size(theme::COLUMN_WIDTH,theme::WINDOW_MIN_HEIGHT));
    cx.run_until_parked();
    let at=cx.debug_bounds("vt").unwrap().center();
    cx.simulate_click(at,Modifiers::default());
    let mut chunk="\x1b[32mPASS\x1b[0m synthetic output 12345678901234567890\r\n".repeat(180);
    chunk.truncate(8192);
    assert_eq!(chunk.len(),8192);
    let start=std::time::Instant::now();
    for _ in 0..50 {
        for _ in 0..128 {host.emit("terminal-pty-1",json!({"kind":"data","data":chunk}));}
        cx.simulate_input("x");
        cx.run_until_parked();
        assert_eq!(cx.update(|_,cx|term.read(cx).with_screen(|s|s.vt().scrollback_len())),Some(10000));
    }
    let elapsed=start.elapsed();
    assert_eq!(host.calls().iter().filter(|c|c.command=="terminal_pty_write" && c.args["data"]=="x").count(),50);
    println!("50 MiB over FakeHost, 50 input probes, {elapsed:?}, {:.2} MiB/s",50./elapsed.as_secs_f64());
}

/// Input methods, the emoji panel and other keyboards hand over characters,
/// not keys; and the console's opening codes are not yet a prompt.
#[gpui_kit::test]
fn characters_reach_the_shell_and_codes_alone_are_not_a_prompt(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);
    cx.update(|cx|theme::init(cx,theme::Appearance::Dark));
    let host=std::sync::Arc::new(aurora_host::FakeHost::new());
    host.answer("shell_profiles_get",json!({"profiles":[]}))
        .answer("terminal_pty_open_events",json!({"id":1,"exe":"C:\\pwsh.exe"}))
        .answer("terminal_pty_attach_events",serde_json::Value::Null)
        .answer("terminal_pty_resize",serde_json::Value::Null)
        .answer("terminal_pty_write",serde_json::Value::Null);
    let source=host.clone();
    let (term,cx)=cx.add_window_view(move |_,cx| Terminal::new(source,None,cx));
    cx.simulate_resize(size(theme::WINDOW_WIDTH,theme::WINDOW_HEIGHT));
    cx.run_until_parked();
    let area=cx.debug_bounds("vt").unwrap();
    cx.simulate_click(area.center(),Modifiers::default());
    cx.simulate_input("বাংলা 😀");
    cx.simulate_keystrokes("a space enter");
    cx.run_until_parked();
    let writes=host.calls().iter().filter(|c|c.command=="terminal_pty_write").map(|c|c.args["data"].as_str().unwrap().to_owned()).collect::<String>();
    assert_eq!(writes,"বাংলা 😀a \r");
    host.emit("terminal-pty-1",json!({"kind":"data","data":"\x1b[?25l\x1b[2J\x1b[H"}));
    cx.run_until_parked();
    host.emit("terminal-pty-1",json!({"kind":"exit","code":1}));
    cx.run_until_parked();
    let note=cx.update(|_,cx|term.read(cx).exit_note()).unwrap();
    assert!(note.starts_with("PowerShell exited immediately"),"{note}");
}

//! `--web-cycles N`: with the caret blinking in the message box, open and close
//! the web panel N times, making a new WebView2 each time. This is the run that
//! crashed when the page was made while the app was borrowed.

use aurora_theme as theme;
use gpui_kit::{AppContext as _, Context, Window};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WA_ACTIVE, WM_ACTIVATE, WM_SETFOCUS};

use crate::{native_view::Parent, shell::Shell, web_panel::WebPanel};

pub fn run(cycles: u32, window: &mut Window, cx: &mut Context<Shell>) {
    let parent = Parent::of(window);
    cx.spawn_in(window, async move |this, cx| {
        let wait = theme::motion::SLOW * 4;
        // A window that never takes the keyboard has no blinking caret. Telling
        // our own window it is active starts it without touching the keyboard.
        if let Some(parent) = parent {
            // SAFETY: posting to our own window; the handle is only a number.
            unsafe {
                PostMessageW(parent.hwnd(), WM_ACTIVATE, WA_ACTIVE as usize, 0);
                PostMessageW(parent.hwnd(), WM_SETFOCUS, 0, 0);
            }
        }
        cx.background_executor().timer(wait).await;
        for cycle in 1..=cycles {
            // The caret must already be blinking when the page is made: focus
            // first, let it be drawn, and only then make the page.
            let focused = this.update_in(cx, |shell, window, cx| {
                shell.composer.update(cx, |composer, cx| composer.focus(window, cx));
                cx.notify();
            });
            if focused.is_err() {
                return;
            }
            cx.background_executor().timer(wait).await;
            let opened = this.update_in(cx, |shell, window, cx| {
                let web = cx.new(|cx| WebPanel::new(false, window, cx));
                shell.web = Some(web);
                shell.web_shown = true;
                cx.notify();
            });
            if opened.is_err() {
                return;
            }
            loop {
                cx.background_executor().timer(theme::motion::SLOW).await;
                let Ok(state) = this.read_with(cx, |shell, cx| {
                    let web = shell.web.as_ref().map(|web| web.read(cx));
                    web.map(|web| (web.settled(), web.failure().map(str::to_string)))
                }) else {
                    return;
                };
                match state {
                    Some((false, _)) => {}
                    Some((true, None)) => break,
                    Some((true, Some(why))) => {
                        println!("web cycle {cycle} failed: {why}");
                        std::process::exit(1);
                    }
                    None => return,
                }
            }
            cx.background_executor().timer(wait).await;
            let closed = this.update(cx, |shell, cx| {
                if let Some(web) = shell.web.take() {
                    web.update(cx, |web, cx| web.release(cx));
                }
                shell.web_shown = false;
                cx.notify();
            });
            if closed.is_err() {
                return;
            }
        }
        println!("{cycles} web cycles passed");
        let _ = cx.update(|_, cx| cx.quit());
    })
    .detach();
}

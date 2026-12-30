//! The browser tab, walked through its states (`--tab`): typed addresses,
//! suggestions, back and forward, devices, the agent's sign, a failed page.
use super::driver::{sleep, Driver};
use super::{address, win};
use crate::tab::devices::Device;
use crate::tab::{BrowserTab, TabEvent};
use gpui_kit::*;
use serde_json::json;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

async fn hold(data: &Path, name: &str, cx: &mut AsyncApp) {
    sleep(cx, 900).await;
    let _ = std::fs::write(data.join("state.txt"), name);
    sleep(cx, 1500).await;
}

async fn typed(d: &Driver, tab: &Entity<BrowserTab>, words: &str, cx: &mut AsyncApp) {
    let _ = cx.update_window(d.window, |_, window, cx| tab.update(cx, |tab, cx| tab.focus_address(window, cx)));
    sleep(cx, 200).await;
    for letter in words.chars() {
        let mut stroke = Keystroke { key: letter.to_string(), ..Default::default() };
        stroke.key_char = Some(letter.to_string());
        d.stroke(cx, stroke).await;
    }
    sleep(cx, 300).await;
}

pub async fn run(d: &mut Driver, tab: Entity<BrowserTab>, data: &Path, win: Option<win::Handle>, cx: &mut AsyncApp) {
    if let Some(win) = win {
        win.resize(1200, 1300);
    }
    let shots = Rc::new(RefCell::new(0usize));
    let seen = shots.clone();
    let _listen = cx.update(|cx| {
        cx.subscribe(&tab, move |_, event: &TabEvent, _| {
            if let TabEvent::Screenshot(png) = event {
                *seen.borrow_mut() = png.len();
            }
        })
    });
    let read = |cx: &mut AsyncApp| cx.update(|cx| (tab.read(cx).url().to_owned(), tab.read(cx).at_start()));
    sleep(cx, 800).await;
    let at_start = read(cx).1;
    d.check("start page", at_start, at_start);
    hold(data, "tab-start", cx).await;

    typed(d, &tab, "long", cx).await;
    hold(data, "tab-suggest", cx).await;
    d.key(cx, "down").await;
    d.key(cx, "enter").await;
    d.expect(cx, "suggestion chosen with the arrows", "document.title === 'Long page'", "location.href").await;

    let counter = address(&data.join("counter.html"));
    typed_open(d, &tab, &counter, cx).await;
    d.expect(cx, "typed address", "location.href.endsWith('counter.html')", "location.href").await;
    let _ = cx.update_window(d.window, |_, window, cx| tab.update(cx, |tab, cx| tab.go_back(window, cx)));
    d.expect(cx, "back", "document.title === 'Long page'", "document.title").await;
    let _ = cx.update_window(d.window, |_, window, cx| tab.update(cx, |tab, cx| tab.go_forward(window, cx)));
    d.expect(cx, "forward", "location.href.endsWith('counter.html')", "location.href").await;
    let recent = cx.update(|cx| tab.read(cx).history.0.clone());
    d.check("history", recent.first().is_some_and(|u| u.ends_with("counter.html")), format!("{} kept", recent.len()));

    typed_open(d, &tab, &address(&data.join("input.html")), cx).await;
    sleep(cx, 800).await;
    for id in ["iphone", "android", "tablet"] {
        let device = Device::by_id(id);
        cx.update(|cx| tab.update(cx, |tab, cx| tab.show_as(device, cx)));
        sleep(cx, 1200).await;
        let (width, _) = device.map(Device::page_size).unwrap_or_default();
        d.expect(cx, &format!("shown as {id}"), &format!("innerWidth === {width}"), "[innerWidth, innerHeight, devicePixelRatio, navigator.maxTouchPoints]").await;
        hold(data, &format!("tab-{id}"), cx).await;
    }
    // A click still lands where it looks, inside the shrunk device.
    cx.update(|cx| tab.update(cx, |tab, cx| tab.show_as(Device::by_id("iphone"), cx)));
    sleep(cx, 1200).await;
    d.click(cx, "two").await;
    d.expect(cx, "click inside a device", "document.activeElement.id === 'two'", "document.activeElement.id").await;
    cx.update(|cx| tab.update(cx, |tab, cx| tab.show_as(None, cx)));
    d.expect(cx, "back to the panel's size", "innerWidth !== 440 && !navigator.userAgent.includes('iPhone')", "innerWidth").await;

    cx.update(|cx| tab.update(cx, |tab, cx| tab.agent("browser_click", true, cx)));
    let words = cx.update(|cx| tab.update(cx, |tab, _| tab.driving_label()));
    d.check("agent sign up", words == Some("Clicking"), format!("{words:?}"));
    hold(data, "tab-driving", cx).await;
    cx.update(|cx| tab.update(cx, |tab, cx| tab.agent("browser_click", false, cx)));
    sleep(cx, 1000).await;
    let words = cx.update(|cx| tab.update(cx, |tab, _| tab.driving_label()));
    d.check("agent sign down", words.is_none(), format!("{words:?}"));

    let _ = cx.update_window(d.window, |_, window, cx| tab.update(cx, |tab, cx| tab.open_find(window, cx)));
    sleep(cx, 300).await;
    for letter in ["q", "u", "i"] {
        let mut stroke = Keystroke { key: letter.into(), ..Default::default() };
        stroke.key_char = Some(letter.into());
        d.stroke(cx, stroke).await;
    }
    hold(data, "tab-find", cx).await;
    let before = d.value("devicePixelRatio").await;
    cx.update(|cx| tab.update(cx, |tab, cx| tab.zoom_step(true, cx)));
    sleep(cx, 700).await;
    let after = d.value("devicePixelRatio").await;
    d.check("zoom", after.as_f64() > before.as_f64(), format!("{before} to {after}"));
    cx.update(|cx| tab.update(cx, |tab, cx| tab.take_screenshot(cx)));
    sleep(cx, 1500).await;
    d.check("screenshot handed to the window", *shots.borrow() > 1000, format!("{} bytes", shots.borrow()));

    typed_open(d, &tab, "http://127.0.0.1:59999/nothing", cx).await;
    sleep(cx, 4000).await;
    hold(data, "tab-failed", cx).await;
    let still = d.value("1").await == json!(1);
    d.check("the browser still answers after a failed page", still, still);
    let _ = std::fs::write(data.join("state.txt"), "done");
}

async fn typed_open(d: &Driver, tab: &Entity<BrowserTab>, url: &str, cx: &mut AsyncApp) {
    let _ = cx.update_window(d.window, |_, window, cx| tab.update(cx, |tab, cx| tab.open(url, window, cx)));
    sleep(cx, 600).await;
}

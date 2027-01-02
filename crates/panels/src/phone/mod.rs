//! The Phone tab: the virtual Android phones on this PC. The engine runs them;
//! this shows what it says and sends it the person's presses, touches and keys.
//!
//! The live picture comes from the window, which asks the engine for it
//! ([`Hooks::watch`]); `picture` draws it.

mod layout;
#[cfg(test)]
mod layout_tests;
mod picture;
mod screen;
mod view;

use aurora_host::Host;
use aurora_ui as ui;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{any::Any, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc, time::Instant};

pub use layout::{place, Placed};

/// Ask for `serial`'s screen at most `width` × `height` pixels: each frame
/// (width and height as u32, then a JPEG) is put in `frames`, the newest taking
/// the place of one not yet read. Dropping what is returned ends the stream.
pub type Watch =
    dyn Fn(&str, u32, u32, async_channel::Sender<Vec<u8>>) -> Result<Box<dyn Any>, String>;

/// What the window does for this tab.
pub struct Hooks {
    /// The live picture; `None` where there is no way to carry it.
    pub watch: Option<Box<Watch>>,
    /// The folder the device pictures are in.
    pub skins: Option<PathBuf>,
    /// A screenshot for the message being written: the phone's name and a PNG
    /// in base64.
    pub screenshot: Box<dyn Fn(&str, String, &mut Window, &mut App)>,
    /// Settings, at Phone control.
    pub open_settings: Box<dyn Fn(&mut Window, &mut App)>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Avd {
    name: String,
    display_name: String,
    kind: String,
    #[serde(default)]
    target: Option<String>,
    runnable: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Running {
    serial: String,
    avd_name: String,
    fast: bool,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Starting {
    avd: String,
    stage: String,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Missing {
    id: String,
    title: String,
    fix: String,
}

#[derive(Clone, Deserialize)]
pub(crate) struct PanelState {
    #[serde(default)]
    missing: Vec<Missing>,
    #[serde(default)]
    phones: Vec<Avd>,
    #[serde(default)]
    running: Vec<Running>,
    #[serde(default)]
    starting: Vec<Starting>,
    #[serde(default)]
    current: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Boot {
    Quick,
    Cold,
    Wipe,
}

impl Boot {
    fn word(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Cold => "cold",
            Self::Wipe => "wipe",
        }
    }
}

/// A start asked for here, before the engine lists it.
#[derive(Clone, Copy)]
struct Asked {
    boot: Boot,
    restart: bool,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) enum Stream {
    #[default]
    Live,
    Reconnecting,
    Ended(Option<String>),
}

pub struct Phone {
    host: Arc<dyn Host>,
    hooks: Rc<Hooks>,
    state: Option<PanelState>,
    load_error: Option<String>,
    serial: Option<String>,
    asked: HashMap<String, Asked>,
    /// When each start was first seen, for the seconds.
    since: HashMap<String, Instant>,
    /// Agent tools using the phone right now.
    agent: usize,
    capturing: bool,
    stopping: bool,
    /// The page shown while no phone is running.
    none_scroll: ScrollHandle,
    stream: Stream,
    picture: Option<picture::Picture>,
    watching: Option<String>,
    /// The stream; dropping it is `phone_panel_unwatch`.
    live: Option<Box<dyn Any>>,
    reader: Option<Task<()>>,
    asked_size: Option<(u32, u32)>,
    sizing: Option<((u32, u32), Task<()>)>,
    skin: Option<picture::Skin>,
    /// Why there is no live picture, said where the picture would be.
    unavailable: Option<String>,
    screen: screen::Screen,
    _listen: Vec<Task<()>>,
    ticking: Option<Task<()>>,
    read: Option<Task<()>>,
    /// The tab has left the panel: nothing is watched again.
    left: bool,
}

/// A finger must never stay down on the phone when the tab goes away.
impl Drop for Phone {
    fn drop(&mut self) {
        self.lift("cancel");
    }
}

/// The engine's own words, without the quoting a JSON string carries.
fn words(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

impl Phone {
    pub fn new(
        host: Arc<dyn Host>,
        hooks: Rc<Hooks>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut listen = Vec::new();
        for name in [
            "aurora:phone-changed",
            "aurora:phone-start-progress",
            "aurora:phone-agent-activity",
            "aurora:phone-agent-touch",
            "aurora:phone-stream-state",
        ] {
            let events = host.events(name);
            listen.push(cx.spawn_in(window, async move |this, cx| {
                while let Ok(event) = events.recv().await {
                    let heard = this.update_in(cx, |this, _, cx| this.heard(name, &event, cx));
                    if heard.is_err() {
                        break;
                    }
                }
            }));
        }
        let screen = screen::Screen::new(host.clone(), window, cx);
        let mut this = Self {
            host,
            hooks,
            state: None,
            load_error: None,
            serial: None,
            asked: HashMap::new(),
            since: HashMap::new(),
            agent: 0,
            capturing: false,
            stopping: false,
            none_scroll: ScrollHandle::new(),
            stream: Stream::Live,
            picture: None,
            watching: None,
            live: None,
            reader: None,
            asked_size: None,
            sizing: None,
            skin: None,
            unavailable: None,
            screen,
            _listen: listen,
            ticking: None,
            read: None,
            left: false,
        };
        cx.on_release(|this, cx| this.unwatch(cx)).detach();
        this.read_skin(cx);
        this.load(cx);
        this
    }

    fn heard(&mut self, name: &str, event: &Value, cx: &mut Context<Self>) {
        match name {
            "aurora:phone-agent-activity" => {
                if event["active"].as_bool().unwrap_or_default() {
                    self.agent += 1;
                } else {
                    self.agent = self.agent.saturating_sub(1);
                }
            }
            "aurora:phone-agent-touch" => {
                if event["serial"].as_str() == self.serial.as_deref() {
                    if let (Some(x), Some(y)) = (event["x"].as_f64(), event["y"].as_f64()) {
                        self.screen
                            .ripple(x as f32, y as f32, words(&event["label"]), cx);
                    }
                }
            }
            "aurora:phone-stream-state" => {
                let other = self
                    .serial
                    .as_deref()
                    .is_some_and(|s| event["serial"].as_str() != Some(s));
                if other {
                    return;
                }
                self.stream = match event["state"].as_str() {
                    Some("reconnecting") => Stream::Reconnecting,
                    Some("ended") => Stream::Ended(words(&event["message"])),
                    _ => Stream::Live,
                };
                if matches!(self.stream, Stream::Ended(_)) {
                    self.load(cx);
                }
            }
            _ => self.load(cx),
        }
        cx.notify();
    }

    pub(crate) fn load(&mut self, cx: &mut Context<Self>) {
        let host = self.host.clone();
        self.read = Some(cx.spawn(async move |this, cx| {
            let answer = host.call("phone_panel_state", json!({})).await;
            let _ = this.update(cx, |this, cx| this.loaded(answer, cx));
        }));
    }

    fn loaded(&mut self, answer: Result<Value, String>, cx: &mut Context<Self>) {
        match answer.and_then(|v| {
            serde_json::from_value::<PanelState>(v).map_err(|e| e.to_string())
        }) {
            Ok(state) => {
                let kept = self
                    .serial
                    .clone()
                    .filter(|s| state.running.iter().any(|p| &p.serial == s));
                self.serial = kept.or_else(|| state.current.clone());
                self.state = Some(state);
                self.load_error = None;
            }
            Err(e) => self.load_error = Some(e),
        }
        self.follow(cx);
        cx.notify();
    }

    /// The phone on screen. One being restarted is still "running" while it
    /// shuts down; it is shown as starting instead.
    pub(crate) fn shown(&self) -> Option<&Running> {
        let serial = self.serial.as_deref()?;
        let state = self.state.as_ref()?;
        state
            .running
            .iter()
            .find(|p| p.serial == serial && !self.asked.contains_key(&p.avd_name))
    }

    /// The tab leaves the panel: the stream ends now. The window can keep a
    /// view it drew for a frame or two after the panel let go of it, so the
    /// end is not left to the view being dropped.
    pub(crate) fn leave(&mut self, cx: &mut App) {
        self.left = true;
        self.watching = None;
        self.unwatch(cx);
    }

    /// Watch whichever phone is on screen, and count the seconds of any start.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.left {
            return;
        }
        let serial = self.shown().map(|p| p.serial.clone());
        if serial != self.watching {
            // The stream is asked for again when the tab next draws, at the
            // size it draws at.
            self.unwatch(cx);
            self.watching = serial;
            self.stream = Stream::Live;
            self.unavailable = None;
        }
        let starting = self.starting();
        self.since.retain(|name, _| starting.contains_key(name));
        for name in starting.keys() {
            self.since.entry(name.clone()).or_insert_with(Instant::now);
        }
        if starting.is_empty() {
            self.ticking = None;
        } else if self.ticking.is_none() {
            self.ticking = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(screen::SECOND).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }));
        }
    }

    /// The size of the frame on screen.
    pub fn frame_size(&self) -> Option<(u32, u32)> {
        self.picture.as_ref().map(|p| (p.width, p.height))
    }

    /// Starting phones: the engine's list (it knows the agent's starts too),
    /// with what was just clicked here. `None` until the engine has it.
    pub(crate) fn starting(&self) -> HashMap<String, Option<String>> {
        let mut all: HashMap<String, Option<String>> =
            self.asked.keys().map(|k| (k.clone(), None)).collect();
        for s in self.state.iter().flat_map(|s| &s.starting) {
            all.insert(s.avd.clone(), Some(s.stage.clone()));
        }
        all
    }

    pub(crate) fn starting_words(&self, avd: &str, stage: Option<&str>) -> String {
        let asked = self.asked.get(avd);
        let what = if stage == Some("booting") {
            "Android is starting"
        } else if stage.is_none() && asked.is_some_and(|a| a.restart) {
            "Stopping the phone"
        } else if asked.is_some_and(|a| a.boot == Boot::Wipe) {
            "Wiping and starting the phone"
        } else {
            "Starting the phone"
        };
        let seconds = self.since.get(avd).map_or(0, |t| t.elapsed().as_secs());
        if seconds >= 3 {
            format!("{what}… {seconds} s")
        } else {
            format!("{what}…")
        }
    }

    fn fail(window: &mut Window, cx: &mut App, words: String) {
        ui::toast(window, cx, ui::Tone::Danger, words);
    }

    /// A start, or a restart of the running phone `serial`.
    pub(crate) fn begin(
        &mut self,
        avd: String,
        serial: Option<String>,
        boot: Boot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.asked.contains_key(&avd) {
            return;
        }
        self.asked.insert(
            avd.clone(),
            Asked {
                boot,
                restart: serial.is_some(),
            },
        );
        self.follow(cx);
        cx.notify();
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = match &serial {
                Some(serial) => {
                    host.call(
                        "phone_panel_restart",
                        json!({"serial": serial, "boot": boot.word()}),
                    )
                    .await
                }
                None => {
                    host.call("phone_panel_start", json!({"avd": avd, "boot": boot.word()}))
                        .await
                }
            };
            // The list is read before the "starting" mark goes, so the row never
            // flips back to Start for a moment in between.
            let state = host.call("phone_panel_state", json!({})).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.asked.remove(&avd);
                match answer {
                    Ok(phone) => this.serial = words(&phone["serial"]).or(this.serial.take()),
                    // A start the person cancelled is not a failure.
                    Err(e) if e.starts_with("Stopped starting") => {
                        ui::toast(window, cx, ui::Tone::Neutral, e)
                    }
                    Err(e) => Self::fail(window, cx, e),
                }
                this.loaded(state, cx);
            });
        })
        .detach();
    }

    /// Wiping erases the phone, so it is always asked about first.
    pub(crate) fn ask_wipe(
        &mut self,
        name: String,
        avd: String,
        serial: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: format!("Wipe {name}?").into(),
                message: "Every app, account and file on this virtual phone is erased, and it starts as new. This cannot be undone.".into(),
                action: "Wipe and start".into(),
                destructive: true,
            },
            move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.begin(avd.clone(), serial.clone(), Boot::Wipe, window, cx)
                });
            },
        );
    }

    /// One call whose only news is that it failed.
    pub(crate) fn tell(
        &mut self,
        command: &'static str,
        args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = host.call(command, args).await {
                let _ = this.update_in(cx, |_, window, cx| Self::fail(window, cx, e));
            }
        })
        .detach();
    }

    pub(crate) fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(serial) = self.shown().map(|p| p.serial.clone()) else {
            return;
        };
        if self.stopping {
            return;
        }
        self.stopping = true;
        cx.notify();
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = host
                .call("phone_panel_stop", json!({"serial": serial}))
                .await;
            let state = host.call("phone_panel_state", json!({})).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.stopping = false;
                match answer {
                    Ok(_) => this.serial = None,
                    Err(e) => Self::fail(window, cx, e),
                }
                this.loaded(state, cx);
            });
        })
        .detach();
    }

    /// A button of the phone itself.
    pub(crate) fn press(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let args = json!({"serial": self.serial, "name": name});
        self.tell("phone_panel_button", args, window, cx);
    }

    pub(crate) fn screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(phone) = self.shown().cloned() else {
            return;
        };
        if self.capturing {
            return;
        }
        self.capturing = true;
        cx.notify();
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = host
                .call("phone_panel_screenshot", json!({"serial": phone.serial}))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.capturing = false;
                match answer.map(|v| words(&v)) {
                    Ok(Some(png)) => {
                        (this.hooks.screenshot)(&format!("{}.png", phone.avd_name), png, window, cx);
                        ui::toast(window, cx, ui::Tone::Success, "Screenshot added to your message");
                    }
                    Ok(None) => Self::fail(window, cx, "The phone sent no picture.".into()),
                    Err(e) => Self::fail(window, cx, e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask the engine for the picture again after it gave up.
    pub(crate) fn retry(&mut self, cx: &mut Context<Self>) {
        self.unwatch(cx);
        self.watching = None;
        self.follow(cx);
        cx.notify();
    }
}

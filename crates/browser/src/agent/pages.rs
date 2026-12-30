//! The engine's `browser_*` tools on this browser: one page for each
//! conversation, so several agents browse at once, drawn or not.
use crate::engine::{Page, PageEvent};
use crate::tab::devices::Device;
use async_trait::async_trait;
use aurora_lib::native::{BrowserPages, BrowserResult, DeviceSpec, ToolExecutor, BROWSER_INIT_SCRIPT};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A page nobody is looking at, in layout pixels.
const UNSEEN: (i32, i32, f32) = (1280, 800, 1.0);
/// How long a page is given to take the panel's size back.
const RESTORE: Duration = Duration::from_secs(2); // theme-exempt: a wait on Chromium, not motion
const RESTORE_LOOK: Duration = Duration::from_millis(25); // theme-exempt: how often it is asked

/// The page's password-field and readable-cookie values. Short ones are left:
/// blanking every "1" would ruin the answer and hide nothing.
const SECRETS: &str = "[...Array.from(document.querySelectorAll('input[type=password]'), (e) => e.value), \
    ...document.cookie.split('; ').map((c) => c.slice(c.indexOf('=') + 1))].filter((v) => v.length >= 4)";

/// Blank the secrets of the page and of every frame attached to it, wherever
/// they turn up in `answer`.
pub(super) async fn mask(page: &Page, answer: &mut Value) -> Result<(), String> {
    let ask = json!({ "expression": SECRETS, "returnByValue": true });
    let mut replies = vec![page.devtools("Runtime.evaluate", ask.clone()).await?];
    for frame in page.frames() {
        // A frame that cannot be asked has gone; nothing of it is in the answer.
        if let Ok(reply) = page.devtools_in(&frame.session, "Runtime.evaluate", ask.clone()).await {
            replies.push(reply);
        }
    }
    let secrets: Vec<String> = replies
        .into_iter()
        .flat_map(|reply| serde_json::from_value::<Vec<String>>(reply["result"]["value"].clone()).unwrap_or_default())
        .collect();
    super::redact::hide(answer, &secrets);
    Ok(())
}

/// What only the window can do for a conversation's browser.
#[derive(Debug, Clone)]
pub enum Ask {
    /// Show this conversation's browser tab.
    Open,
    /// The agent sized the page, or gave the size back.
    Frame(Option<(f64, f64)>),
    Device(&'static str),
    Driving { tool: String, active: bool },
    /// The agent's pointer goes to a place on the page, takes that long, and
    /// presses there or only rests. `what` is the thing's own name.
    Hand { to: (f32, f32), press: bool, what: Option<String>, takes: Duration },
    /// Sign-in, a code or a captcha: the person has to do this one.
    Handoff(String),
}

/// What a window needs to draw a conversation's page.
pub struct Feeds {
    pub painted: async_channel::Receiver<()>,
    pub events: async_channel::Receiver<PageEvent>,
}

struct Entry {
    page: Page,
    /// Taken by the window when it first draws the page.
    feeds: Option<Feeds>,
}

pub struct NativeBrowser {
    pages: Mutex<HashMap<String, Entry>>,
    /// The conversation on screen.
    shown: Mutex<String>,
    /// Another tab of the window is in front of the browser tab.
    behind: AtomicBool,
    asks: async_channel::Sender<(String, Ask)>,
    /// The device pictures (`assets/devices`), for a screenshot's frame.
    skins: Mutex<Option<PathBuf>>,
    /// Where each conversation's pointer was last sent.
    hands: Mutex<HashMap<String, (f32, f32)>>,
}

/// The words of a thing out of the engine's description of it
/// (`button#save "Save changes"`), short enough for a label.
fn name_of(described: &str) -> Option<String> {
    let words = described.split_once('"')?.1.trim_end_matches('"').trim();
    let short: String = words.chars().take(NAME).collect();
    (!short.is_empty()).then(|| if short.len() < words.len() { format!("{}\u{2026}", short.trim_end()) } else { short })
}

const NAME: usize = 28;

/// What the page sees of a device, as the tools read it.
fn spec(device: &Device) -> DeviceSpec {
    let (width, height) = device.page_size();
    DeviceSpec {
        width: f64::from(width),
        height: f64::from(height),
        device_scale_factor: device.density,
        mobile: true,
        user_agent: device.user_agent.into(),
        scale: 1.0,
        id: device.id.into(),
    }
}

fn first_calls() -> Vec<(String, String)> {
    vec![
        ("Page.enable".into(), "{}".into()),
        ("Network.enable".into(), "{}".into()),
        ("Page.addScriptToEvaluateOnNewDocument".into(), json!({ "source": BROWSER_INIT_SCRIPT }).to_string()),
    ]
}

impl NativeBrowser {
    /// The window reads the receiver and does what it is asked.
    pub fn new() -> (Arc<Self>, async_channel::Receiver<(String, Ask)>) {
        aurora_lib::native::each_caller_has_its_own_page();
        let (asks, asked) = async_channel::unbounded();
        let browser = Self { pages: Mutex::default(), shown: Mutex::default(), behind: AtomicBool::new(false), asks, skins: Mutex::default(), hands: Mutex::default() };
        (Arc::new(browser), asked)
    }

    /// Where the device pictures are.
    pub fn set_skins(&self, folder: PathBuf) {
        *self.skins.lock().unwrap() = Some(folder);
    }

    pub(super) fn skins(&self) -> Option<PathBuf> {
        self.skins.lock().unwrap().clone()
    }

    /// The person typed an address on `page` (a conversation's, or one they
    /// opened): a size the agent gave it is over, as in today's window. A
    /// device stays, and so does everything the agent's own navigation does.
    pub fn person_typed(&self, page: &str) {
        aurora_lib::native::forget_browser_size(page);
        let Some(shown) = self.pages.lock().unwrap().get(page).map(|entry| entry.page.clone()) else { return };
        if shown.device().is_some() || !shown.emulated() {
            return;
        }
        let (width, height, scale) = shown.panel().unwrap_or(UNSEEN);
        shown.resize(width, height, scale);
        Self::send(
            shown,
            vec![
                ("Emulation.clearDeviceMetricsOverride", json!({})),
                ("Emulation.setTouchEmulationEnabled", json!({ "enabled": false })),
            ],
        );
        let _ = self.asks.try_send((page.to_owned(), Ask::Frame(None)));
    }

    /// Give the page the panel's own size back, and wait until it has it: the
    /// tool that asked reports what it measures next.
    async fn back_to_panel(&self, page: &Page) {
        let (width, height, scale) = page.panel().unwrap_or(UNSEEN);
        page.resize(width, height, scale);
        // The window has to stop sizing it as a device too.
        self.ask(Ask::Frame(None));
        let deadline = Instant::now() + RESTORE;
        while Instant::now() < deadline {
            match page.evaluate("innerWidth").await {
                Ok(seen) if seen.as_i64() == Some(i64::from(width)) => return,
                Ok(_) => tokio::time::sleep(RESTORE_LOOK).await,
                Err(error) => {
                    // The tool reads the page next and says what it finds.
                    eprintln!("browser: the page could not be measured after a reset: {error}");
                    return;
                }
            }
        }
    }

    /// The conversation a call is for: the tool's, else the one on screen.
    fn who(&self) -> String {
        aurora_lib::native::browser_caller().unwrap_or_else(|| self.shown.lock().unwrap().clone())
    }

    /// Whether the browser tab of the conversation on screen is in front.
    pub fn tab_in_front(&self, front: bool) {
        self.behind.store(!front, Ordering::Relaxed);
    }

    pub fn show(&self, conversation: &str) {
        *self.shown.lock().unwrap() = conversation.to_owned();
    }

    /// The conversation's page, opened now if it has none.
    pub fn page_of(&self, conversation: &str) -> Page {
        let mut pages = self.pages.lock().unwrap();
        pages
            .entry(conversation.to_owned())
            .or_insert_with(|| {
                let (bell, painted) = async_channel::bounded(1);
                // Bounded: a page nobody draws must not collect events for ever.
                let (tell, events) = async_channel::bounded(256);
                let (width, height, scale) = UNSEEN;
                let page = Page::open("about:blank", width, height, scale, bell, tell, first_calls());
                Entry { page, feeds: Some(Feeds { painted, events }) }
            })
            .page
            .clone()
    }

    pub fn take_feeds(&self, conversation: &str) -> Option<Feeds> {
        self.pages.lock().unwrap().get_mut(conversation).and_then(|entry| entry.feeds.take())
    }

    /// The conversation is gone; so is its page.
    pub fn close(&self, conversation: &str) {
        if let Some(entry) = self.pages.lock().unwrap().remove(conversation) {
            entry.page.close();
        }
    }

    /// The program is closing. Whether there was any page to close.
    pub fn close_all(&self) -> bool {
        let pages = std::mem::take(&mut *self.pages.lock().unwrap());
        for entry in pages.values() {
            entry.page.close();
        }
        !pages.is_empty()
    }

    pub(super) fn existing(&self) -> Option<Page> {
        self.pages.lock().unwrap().get(&self.who()).map(|entry| entry.page.clone())
    }

    pub(super) fn ask(&self, ask: Ask) {
        let _ = self.asks.try_send((self.who(), ask));
    }

    /// Send DevTools calls without making the caller wait.
    fn send(page: Page, calls: Vec<(&'static str, Value)>) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            eprintln!("browser: no runtime to send {} DevTools calls on", calls.len());
            return;
        };
        runtime.spawn(async move {
            for (method, params) in calls {
                if let Err(error) = page.devtools(method, params).await {
                    eprintln!("browser: {method}: {error}");
                }
            }
        });
    }
}

#[async_trait]
impl BrowserPages for NativeBrowser {
    fn has_window(&self, _label: &str) -> bool {
        self.existing().is_some_and(|page| page.ready())
    }

    fn is_visible(&self, _label: &str) -> bool {
        // A page nobody is looking at has nothing to bring forward: saying it
        // is hidden would pull the window to it, and wait, on every call.
        *self.shown.lock().unwrap() != self.who() || !self.behind.load(Ordering::Relaxed)
    }

    fn request_open_agent_browser(&self, _url: Option<&str>) -> Result<(), String> {
        // The navigate tool loads the address itself, once the page is ready.
        self.page_of(&self.who());
        self.ask(Ask::Open);
        Ok(())
    }

    fn request_browser_frame(&self, width: Option<f64>, height: Option<f64>) {
        let size = width.zip(height);
        if let Some(page) = self.existing() {
            let (panel_width, panel_height, _) = page.panel().unwrap_or(UNSEEN);
            let (w, h) = size.map_or((panel_width, panel_height), |(w, h)| (w as i32, h as i32));
            page.resize(w, h, page.size().2);
        }
        self.ask(Ask::Frame(size));
    }

    fn request_browser_device(&self, id: &str) {
        let (Some(device), Some(page)) = (Device::by_id(id), self.existing()) else { return };
        let (width, height) = device.page_size();
        page.resize(width, height, page.size().2);
        page.set_device(Some(device.id));
        Self::send(
            page,
            vec![
                ("Emulation.setDeviceMetricsOverride", json!({ "width": width, "height": height, "deviceScaleFactor": device.density, "mobile": true })),
                ("Emulation.setTouchEmulationEnabled", json!({ "enabled": true })),
                ("Emulation.setUserAgentOverride", json!({ "userAgent": device.user_agent })),
            ],
        );
        self.ask(Ask::Device(device.id));
    }

    fn signal_panel_activity(&self, tool: &str, active: bool) {
        self.ask(Ask::Driving { tool: tool.to_owned(), active });
    }

    /// The window draws it over the page (`surface/hand.rs`), so the page never
    /// holds it. The press waits for it to arrive, when someone is watching.
    async fn show_pointer(&self, _label: &str, x: f64, y: f64, press: bool, what: Option<&str>) {
        let (who, to) = (self.who(), (x as f32, y as f32));
        let from = self.hands.lock().unwrap().insert(who.clone(), to);
        let takes = from.map_or(aurora_theme::motion::HAND_MIN, |from| crate::surface::hand::sweep(from, to));
        let watched = *self.shown.lock().unwrap() == who && !self.behind.load(Ordering::Relaxed);
        self.ask(Ask::Hand { to, press, what: what.and_then(name_of), takes });
        if watched {
            tokio::time::sleep(takes).await;
        }
    }

    /// It is not in the page, so no picture of the page has it.
    async fn hide_pointer(&self, _label: &str) {}

    fn navigate_keeping_viewport(&self, _label: &str, url: &str) -> Result<(), String> {
        // DevTools emulation stays across navigation by itself.
        self.existing().ok_or("the browser is not open")?.navigate(url);
        Ok(())
    }

    fn current_url(&self, _label: &str) -> Result<String, String> {
        Ok(self.existing().ok_or("the browser is not open")?.url())
    }

    async fn live_url(&self, _label: &str) -> Option<String> {
        self.existing().map(|page| page.url()).filter(|url| !url.is_empty())
    }

    fn device(&self, _label: &str) -> Option<DeviceSpec> {
        self.existing().and_then(|page| page.device()).and_then(|id| Device::by_id(&id)).map(spec)
    }

    fn forget_device(&self, _label: &str) {
        let Some(page) = self.existing().filter(|page| page.device().is_some()) else { return };
        page.set_device(None);
        // An empty one gives the browser's own identity back.
        Self::send(page, vec![("Emulation.setUserAgentOverride", json!({ "userAgent": "" }))]);
    }

    async fn screenshot(&self, label: &str, selector: Option<&str>) -> Result<BrowserResult, String> {
        super::shot::take(self, label, selector).await
    }

    async fn screenshot_full_page(&self, label: &str) -> Result<BrowserResult, String> {
        super::whole::take(self, label).await
    }

    fn devtools_available(&self) -> bool {
        true
    }

    fn page_notices(&self) -> Vec<String> {
        self.existing().map(|page| page.notices()).unwrap_or_default()
    }

    async fn call_devtools(&self, _label: &str, method: &str, params: Value) -> Result<Value, String> {
        let page = self.existing().ok_or("the browser is not open")?;
        // `browser_set_viewport {"reset": true}`: the size goes back with it.
        let reset = method == "Emulation.clearDeviceMetricsOverride";
        let mut answer = page.devtools(method, params).await?;
        if reset {
            self.back_to_panel(&page).await;
        }
        // Every tool that reads the page does it through here, so this is
        // where password and cookie values are taken out of what comes back.
        if method == "Runtime.evaluate" || method == "Accessibility.getFullAXTree" {
            mask(&page, &mut answer).await?;
        }
        Ok(answer)
    }

    fn extra_tools(self: Arc<Self>) -> Vec<Arc<dyn ToolExecutor>> {
        super::tools::all(self)
    }
}

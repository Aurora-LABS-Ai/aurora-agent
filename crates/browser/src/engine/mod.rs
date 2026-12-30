//! Chromium's process roles, start and stop.
pub mod events;
mod asks;
pub mod frames;
mod handlers;
pub mod input;
mod inspect;
mod page;
mod shared;
mod status;
pub mod traffic;
mod task;

pub use events::{Cursor, Menu, PageEvent};
pub use page::Page;

use cef::*;
use std::path::PathBuf;

/// Switches that keep a page running when its window cannot be seen, and that
/// stop Chromium calling home on its own.
const SWITCHES: &[&str] = &[
    "disable-background-timer-throttling",
    "disable-renderer-backgrounding",
    "disable-backgrounding-occluded-windows",
    "disable-component-update",
    "disable-background-networking",
    "disable-sync",
    "disable-default-apps",
    "disable-domain-reliability",
    "disable-breakpad",
    "no-first-run",
    "no-pings",
    // Chrome's own "Sign in" window for a page asking for a password. With it
    // off the question comes to `Requests::auth_credentials`, which refuses.
    "disable-chrome-login-prompt",
];

/// Parts of Chromium that fetch things nobody asked for.
const QUIET_FEATURES: &str = "DnsOverHttpsUpgrade,MediaRouter,OptimizationHints,OptimizationGuideModelDownloading,Translate,AutofillServerCommunication,CertificateTransparencyComponentUpdater,InterestFeedContentSuggestions,NetworkTimeServiceQuerying,AimServerEligibilityEnabled,AimEnabled,PreconnectToSearch,SearchEnginePreconnector,SearchEnginePreconnect2";

/// Chromium's own "preload pages" setting, set to never: with it on, it looks
/// up and connects to the default search engine shortly after starting.
const NEVER_PREDICT: (&str, i32) = ("net.network_prediction_options", 2);
/// `window.print()` opens Windows' print dialog, even from a page nobody is
/// looking at.
const NO_PRINTING: (&str, i32) = ("printing.enabled", 0);

/// Chromium's own settings, set through a page's request context. Set on the
/// global one as Chromium starts, both were refused without a word, so each
/// result is written to `prefs.txt`. UI thread only.
pub(super) fn quiet_preferences(context: &RequestContext) {
    let set = |name: &str, number: Option<i32>| {
        let Some(mut value) = value_create() else { return; };
        // A yes-or-no preference refuses a number.
        match number {
            Some(number) => value.set_int(number),
            None => value.set_bool(0),
        };
        // Not empty: an empty one crosses to CEF as a null pointer, and it then
        // returns at once without setting anything.
        let mut error = CefString::from("-");
        let taken = context.set_preference(Some(&CefString::from(name)), Some(&mut value), Some(&mut error)) == 1;
        let line = if taken { format!("{name}: set\n") } else { format!("{name}: NOT set: {error}\n") };
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(data_folder().join("prefs.txt")) {
            let _ = file.write_all(line.as_bytes());
        }
    };
    set(NEVER_PREDICT.0, Some(NEVER_PREDICT.1));
    set(NO_PRINTING.0, (NO_PRINTING.1 != 0).then_some(NO_PRINTING.1));
}

/// Switches that would weaken the sandbox or open a way in from outside.
const FORBIDDEN: &[&str] = &[
    "--no-sandbox",
    "--single-process",
    "--disable-web-security",
    "--disable-gpu-sandbox",
    "--remote-debugging-port",
    "--remote-debugging-pipe",
];

/// Run in every frame before the page's own scripts, frames from other sites
/// included: `print()` would open Windows' print dialog on the person's screen
/// even from a page nobody is looking at, and Chromium's setting against
/// printing did not stop it.
///
const NO_DIALOGS: &str = "window.__aurora_frame = 1; \
    window.print = function print() { console.warn('aurora:print-refused'); };";

/// Passkeys: Windows shows its own security window for them, from a process of
/// its own that this program could neither see nor close. The interface is not
/// there yet when `NO_DIALOGS` runs, so this is put in as every document is
/// made (DevTools), on the prototype, where a page cannot step around it.
/// Frames from another site are not reached by it: see `frames`.
///
/// The same for device pickers and the colour picker, which open nothing here:
/// the page is refused and says so, or it would wait for nothing.
pub(super) const NO_ASKS: &str = "if (window.CredentialsContainer) { \
      for (const name of ['get', 'create']) { \
        const real = CredentialsContainer.prototype[name]; \
        Object.defineProperty(CredentialsContainer.prototype, name, { writable: false, configurable: false, value: function (options) { \
          return options && options.publicKey \
            ? (console.warn('aurora:passkey-refused'), Promise.reject(new DOMException('Passkeys are not available here', 'NotAllowedError'))) \
            : real.apply(this, arguments); \
        } }); \
      } \
    } \
    for (const [kind, name] of [['USB', 'requestDevice'], ['HID', 'requestDevice'], ['Serial', 'requestPort'], ['Bluetooth', 'requestDevice']]) { \
      if (!window[kind]) continue; \
      Object.defineProperty(window[kind].prototype, name, { writable: false, configurable: false, value: function () { \
        console.warn('aurora:device-refused'); \
        return Promise.reject(new DOMException('No device was chosen', 'NotFoundError')); \
      } }); \
    } \
    addEventListener('click', (event) => { \
      if (event.target && event.target.type === 'color') console.warn('aurora:colour-refused'); \
      const link = event.target && event.target.closest && event.target.closest('a[href]'); \
      if (link && !['http:', 'https:', 'file:', 'data:', 'blob:', 'about:', 'javascript:'].includes(link.protocol)) console.warn('aurora:link-refused'); \
    }, true);";

/// What those replacements write to the console, and what the agent is told.
const REFUSALS: [(&str, &str); 5] = [
    ("aurora:link-refused", "The link opens another program on this PC: not followed."),
    ("aurora:print-refused", "The page tried to print: refused, nothing was printed."),
    ("aurora:passkey-refused", "The page asked for a passkey: refused. Signing in with one is the person's to do."),
    ("aurora:device-refused", "The page asked to choose a device (USB, serial, Bluetooth): refused."),
    ("aurora:colour-refused", "The page's colour picker does not open here: set the field's value instead (browser_fill)."),
];

wrap_render_process_handler! {
    struct Renderer;

    impl RenderProcessHandler {
        fn on_context_created(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            if let Some(context) = context {
                // Both results must be given somewhere to go: without them CEF
                // runs nothing and says nothing.
                let (mut value, mut exception) = (None, None);
                context.eval(Some(&CefString::from(NO_DIALOGS)), None, 0, Some(&mut value), Some(&mut exception));
            }
        }
    }
}

wrap_app! {
    struct LabApp;

    impl App {
        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(Renderer::new())
        }

        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            // The browser process decides; Chromium hands switches down.
            if process_type.is_some_and(|kind| !kind.to_string().is_empty()) {
                return;
            }
            let Some(command_line) = command_line else { return; };
            for switch in SWITCHES {
                command_line.append_switch(Some(&CefString::from(*switch)));
            }
            let value = |name: &str, value: &str, line: &mut CommandLine| {
                line.append_switch_with_value(Some(&CefString::from(name)), Some(&CefString::from(value)));
            };
            value("disable-features", QUIET_FEATURES, command_line);
            // For finding out what Chromium asks the network for on its own.
            if std::env::args().any(|a| a == "--netlog") {
                let file = data_folder().join("netlog.json");
                value("log-net-log", &file.to_string_lossy(), command_line);
            }
        }
    }
}

/// The folder the profile and the results go to: the one the program names,
/// else beside it.
pub fn data_folder() -> PathBuf {
    if let Some(named) = std::env::var_os("AURORA_BROWSER_DATA") {
        return PathBuf::from(named);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().map(PathBuf::from).unwrap_or_default().join("lab-data")
}

/// How this process goes on after [`start`].
pub enum Started {
    /// It was one of Chromium's own processes and has done its work.
    Child(i32),
    Up,
    /// This is the program itself, without a browser.
    Refused { code: i32, why: &'static str },
}

/// The first thing every process of the program does.
pub fn start(instance: sys::HINSTANCE, sandbox_info: *mut u8) -> Started {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = MainArgs { instance };
    let mut app = LabApp::new();
    let code = execute_process(Some(&args), Some(&mut app), sandbox_info);
    if code >= 0 {
        return Started::Child(code);
    }

    let data = data_folder();
    let _ = std::fs::create_dir_all(&data);
    let refuse = |why: &str| {
        let _ = std::fs::write(data.join("refused.txt"), why);
    };
    if std::env::args().any(|a| FORBIDDEN.iter().any(|bad| a.starts_with(bad))) {
        let why = "a switch that weakens the sandbox is on the command line";
        refuse(why);
        return Started::Refused { code: 2, why };
    }
    if sandbox_info.is_null() {
        let why = "it was not started by the sandbox bootstrap";
        refuse(why);
        return Started::Refused { code: 3, why };
    }

    // Aurora's own profile, when the program names one: sign-ins stay, in a
    // folder of ours and never a browser of the person's. Else a new one.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let kept = std::env::var_os("AURORA_BROWSER_PROFILE").map(PathBuf::from);
    // Asked before Chromium is: a second start on one profile makes the first
    // program open a plain Chrome window.
    if let Some(profile) = &kept {
        if !claim(profile) {
            refuse(IN_USE);
            return Started::Refused { code: 5, why: IN_USE };
        }
    }
    let persist = i32::from(kept.is_some());
    let profile = kept.unwrap_or_else(|| data.join(format!("profile-{stamp}")));
    let settings = Settings {
        no_sandbox: 0,
        multi_threaded_message_loop: 1,
        windowless_rendering_enabled: 1,
        remote_debugging_port: 0,
        persist_session_cookies: persist,
        root_cache_path: CefString::from(profile.to_string_lossy().as_ref()),
        cache_path: CefString::from(profile.join("default").to_string_lossy().as_ref()),
        log_file: CefString::from(data.join("chromium.log").to_string_lossy().as_ref()),
        log_severity: LogSeverity::WARNING,
        ..Default::default()
    };
    if initialize(Some(&args), Some(&settings), Some(&mut app), sandbox_info) != 1 {
        refuse("Chromium did not start");
        return Started::Refused { code: 4, why: "Chromium did not start" };
    }
    Started::Up
}

const IN_USE: &str = "another Aurora window already has the browser open";

/// Hold the profile for as long as this program runs. The file is not shared,
/// and Windows lets it go even when the program is killed.
fn claim(profile: &std::path::Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt as _;
    static HELD: std::sync::Mutex<Option<std::fs::File>> = std::sync::Mutex::new(None);
    let file = std::fs::create_dir_all(profile).and_then(|()| {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .share_mode(0)
            .open(profile.join("aurora-in-use"))
    });
    match file {
        Ok(file) => {
            *HELD.lock().unwrap_or_else(|p| p.into_inner()) = Some(file);
            true
        }
        Err(_) => false,
    }
}

/// Run one Chromium process. A child process returns here with its exit code;
/// the browser process calls `ui` on this thread and shuts Chromium down after.
pub fn run(instance: sys::HINSTANCE, sandbox_info: *mut u8, ui: fn()) -> i32 {
    match start(instance, sandbox_info) {
        Started::Child(code) | Started::Refused { code, .. } => code,
        Started::Up => {
            ui();
            stop();
            0
        }
    }
}

/// Only after `Started::Up`, on the same thread, with every page closed.
pub fn stop() {
    shutdown();
}

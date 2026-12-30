//! Starting and stopping an emulator.
//!
//! Aurora starts the emulator the way Android Studio starts one it shows
//! inside its own window: `-qt-hide-window` (the phone runs, its own window
//! never appears) and `-grpc-use-token` (the control channel accepts the
//! token the emulator writes into its discovery file). Its output goes to
//! `logs/emulator-<name>.log`, which is what a failed start is explained from.
//!
//! An emulator Aurora started lives in a job object that ends with Aurora
//! (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), so a phone with no window can never
//! outlive the app that was hiding it, even after a crash. One the user
//! started is left alone unless the agent is asked to stop it.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use process_wrap::tokio::{ChildWrapper, CommandWrap};
use tokio_util::sync::CancellationToken;

use super::running::{self, RunningEmulator};
use super::sdk::Sdk;

/// How long a start may take before Aurora gives up: a cold boot of a fresh
/// image on a slow disk takes minutes.
pub const BOOT_LIMIT: Duration = Duration::from_secs(300);

/// Emulators Aurora started, by AVD name, held so their job stays open.
static LAUNCHED: LazyLock<parking_lot::Mutex<HashMap<String, Box<dyn ChildWrapper>>>> =
    LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

/// Starts in progress, by AVD name, with how far each has come (`launching`,
/// then `booting`). Kept here, not in the window, so a Phone tab opened in the
/// middle of a start (or of a start the agent asked for) shows it.
static STARTING: LazyLock<parking_lot::Mutex<HashMap<String, &'static str>>> =
    LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

/// The starts in progress: `(AVD name, stage)`.
#[must_use]
pub fn starting() -> Vec<(String, &'static str)> {
    let mut list: Vec<(String, &'static str)> = STARTING.lock().iter().map(|(avd, stage)| (avd.clone(), *stage)).collect();
    list.sort();
    list
}

fn set_stage(avd: &str, stage: &'static str) {
    STARTING.lock().insert(avd.to_string(), stage);
    super::events::start_progress(avd, stage);
}

/// Ends a start's "in progress" entry however the start ends, an abandoned
/// one included.
struct StartingGuard(String);

impl Drop for StartingGuard {
    fn drop(&mut self) {
        STARTING.lock().remove(&self.0);
    }
}

/// How Android comes up on a start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Boot {
    /// Resume the saved quick-boot state: a few seconds, and whatever was on
    /// screen (or frozen) when the phone last stopped comes back with it.
    #[default]
    Quick,
    /// Start Android from scratch. Apps and data are kept.
    Cold,
    /// Erase the phone's apps and data, then start from scratch.
    Wipe,
}

impl Boot {
    /// `quick`, `cold` or `wipe`, as the window sends it.
    pub fn parse(word: &str) -> Result<Self, String> {
        match word.trim().to_ascii_lowercase().as_str() {
            "" | "quick" => Ok(Self::Quick),
            "cold" => Ok(Self::Cold),
            "wipe" => Ok(Self::Wipe),
            other => Err(format!("`{other}` is not a way to start a phone (quick, cold or wipe)")),
        }
    }

    /// The emulator arguments this boot adds. Wiping also skips the saved
    /// state: that state belongs to the data being erased.
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Quick => &[],
            Self::Cold => &["-no-snapshot-load"],
            Self::Wipe => &["-wipe-data", "-no-snapshot-load"],
        }
    }
}

/// Options for one start.
#[derive(Debug, Clone, Copy, Default)]
pub struct StartOptions {
    pub boot: Boot,
}

/// The first console port (5554, 5556 … 5682) no running emulator holds and
/// nothing else is listening on, with its pair (+1, adb) and its control port
/// (+3000) free as well.
fn free_console_port(used_serials: &[String], free: impl Fn(u16) -> bool) -> Result<u16, String> {
    (5554..=5682u16)
        .step_by(2)
        .find(|port| {
            !used_serials.iter().any(|s| s == &format!("emulator-{port}"))
                && free(*port)
                && free(port + 1)
                && free(port + 3000)
        })
        .ok_or_else(|| "No free emulator port between 5554 and 5682. Stop an emulator first.".to_string())
}

fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn log_file(avd: &str) -> std::path::PathBuf {
    let safe: String = avd.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    crate::paths::logs_dir().join(format!("emulator-{safe}.log"))
}

/// Start `avd` with its window hidden and wait until Android has booted.
/// Already running: returned as it is.
pub async fn start(
    sdk: &Sdk,
    avd: &str,
    options: StartOptions,
    cancel: &CancellationToken,
) -> Result<RunningEmulator, String> {
    // Including one started without a control channel: the emulator refuses a
    // second copy of an AVD that is already running.
    if let Some(running) = running::list_all(sdk.adb().as_deref()).await.into_iter().find(|e| e.avd_name == avd) {
        // A cold boot or a wipe of a phone that is up would silently be a
        // no-op; the caller stops it first.
        if options.boot != Boot::Quick {
            return Err(format!("{avd} is already running. Stop it first, then start it again."));
        }
        return Ok(running);
    }
    let emulator = sdk.emulator().ok_or_else(|| {
        "The Android Emulator is not installed in the SDK. Ask the user to install it: Android Studio → Settings → Languages & Frameworks → Android SDK → SDK Tools → Android Emulator.".to_string()
    })?;
    let log_path = log_file(avd);
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log = std::fs::File::create(&log_path).map_err(|e| format!("could not create {}: {e}", log_path.display()))?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;

    // The control channel opens only when given a port: `-grpc-use-token`
    // alone sets its access check and opens nothing (seen live 2026-11-24:
    // no listener, no discovery file). Console port + 3000 is Android Studio's
    // pairing, so the ports of two phones never collide.
    let used: Vec<String> = running::list_all(sdk.adb().as_deref()).await.into_iter().map(|e| e.serial).collect();
    let console = free_console_port(&used, port_is_free)?;
    let (console_arg, grpc_arg) = (console.to_string(), (console + 3000).to_string());
    let mut command = tokio::process::Command::new(&emulator);
    command
        .args(["-avd", avd, "-qt-hide-window", "-port", &console_arg, "-grpc", &grpc_arg, "-grpc-use-token", "-no-boot-anim"])
        .args(options.boot.args())
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    // The emulator looks for its own libraries beside it.
    if let Some(dir) = emulator.parent() {
        command.current_dir(dir);
    }
    let mut wrapped = CommandWrap::from(command);
    #[cfg(windows)]
    {
        use windows_pw::Win32::System::Threading::CREATE_NO_WINDOW;
        wrapped
            .wrap(process_wrap::tokio::CreationFlags(CREATE_NO_WINDOW))
            .wrap(process_wrap::tokio::JobObject);
    }
    #[cfg(unix)]
    {
        wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());
    }
    wrapped.wrap(process_wrap::tokio::KillOnDrop);
    let child = wrapped
        .spawn()
        .map_err(|e| format!("could not start the emulator ({}): {e}", emulator.display()))?;
    crate::logging::log_info(
        "phone",
        &format!("starting {avd} ({:?} boot, pid {:?}), log {}", options.boot, child.id(), log_path.display()),
    );
    let _starting = StartingGuard(avd.to_string());
    set_stage(avd, "launching");
    LAUNCHED.lock().insert(avd.to_string(), child);

    let started = Instant::now();
    let outcome = wait_for_boot(sdk, avd, started, cancel).await;
    if let (Ok(emulator), Some(adb)) = (&outcome, sdk.adb()) {
        // In the background: Android's own corners and camera hole are
        // switched off when the Phone tab's skin draws them (`shape`). The
        // emulator turns them back on after every boot, so it is done here,
        // for every start, and never delays the start itself.
        let adb = super::adb::Adb::new(adb, &emulator.serial);
        tokio::spawn(async move {
            if let Ok(natural) = super::manager::wm_size(&adb).await {
                super::shape::match_skin(adb, natural).await;
            }
        });
    }
    if outcome.is_err() {
        // A start that failed or was abandoned must not leave a hidden
        // emulator behind.
        if let Some(mut child) = LAUNCHED.lock().remove(avd) {
            let _ = child.start_kill();
        }
    }
    outcome
}

async fn wait_for_boot(
    sdk: &Sdk,
    avd: &str,
    started: Instant,
    cancel: &CancellationToken,
) -> Result<RunningEmulator, String> {
    let mut announced: Option<RunningEmulator> = None;
    loop {
        if cancel.is_cancelled() {
            return Err("the start was cancelled; the emulator was stopped".into());
        }
        if started.elapsed() > BOOT_LIMIT {
            return Err(format!(
                "{avd} did not finish booting within {} s. Its log: {}",
                BOOT_LIMIT.as_secs(),
                log_file(avd).display()
            ));
        }
        if let Some(exit) = LAUNCHED.lock().get_mut(avd).and_then(|child| child.try_wait().ok().flatten()) {
            return Err(format!(
                "the emulator for {avd} exited during start ({exit}). Last lines of its log:\n{}",
                log_tail(&log_file(avd), 12)
            ));
        }
        if announced.is_none() {
            announced = running::list().into_iter().find(|e| e.avd_name == avd);
            if announced.is_some() {
                // The emulator is up; what is left is Android's own boot.
                set_stage(avd, "booting");
            }
        }
        if let Some(emulator) = &announced {
            if booted(sdk, emulator).await {
                crate::logging::log_info(
                    "phone",
                    &format!("{avd} booted as {} in {:.1} s", emulator.serial, started.elapsed().as_secs_f32()),
                );
                return Ok(emulator.clone());
            }
        }
        tokio::select! {
            () = cancel.cancelled() => {}
            () = tokio::time::sleep(Duration::from_millis(750)) => {}
        }
    }
}

/// Has Android finished booting? The control channel says so on Android 9
/// and later; `sys.boot_completed` says so on every version.
async fn booted(sdk: &Sdk, emulator: &RunningEmulator) -> bool {
    if let Some(port) = emulator.grpc_port {
        if let Ok(control) = super::grpc::EmulatorControl::connect(port, emulator.grpc_token.clone()).await {
            if let Ok(status) = control.status().await {
                if status.booted {
                    return true;
                }
            }
        }
    }
    let Some(adb) = sdk.adb() else { return false };
    let adb = super::adb::Adb::new(adb, &emulator.serial);
    adb.shell("getprop sys.boot_completed", Duration::from_secs(5))
        .await
        .is_ok_and(|out| out.trim() == "1")
}

/// Stop the emulator `emulator`: asked politely (`adb emu kill`, which lets it
/// save its quick-boot snapshot), then ended if Aurora started it and it is
/// still running 20 seconds later.
pub async fn stop(sdk: &Sdk, emulator: &RunningEmulator) -> Result<(), String> {
    if let Some(adb) = sdk.adb() {
        let _ = super::adb::run_adb(&adb, &["-s", &emulator.serial, "emu", "kill"], Duration::from_secs(10)).await;
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if !running::list().iter().any(|e| e.pid == emulator.pid) {
            LAUNCHED.lock().remove(&emulator.avd_name);
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    if let Some(mut child) = LAUNCHED.lock().remove(&emulator.avd_name) {
        child.start_kill().map_err(|e| format!("could not end the emulator: {e}"))?;
        return Ok(());
    }
    Err(format!(
        "{} did not stop within 20 s, and Aurora did not start it, so it was left running",
        emulator.avd_name
    ))
}

fn log_tail(path: &std::path::Path, lines: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_port_skips_running_phones_and_busy_ports() {
        assert_eq!(free_console_port(&[], |_| true), Ok(5554));
        assert_eq!(free_console_port(&["emulator-5554".into()], |_| true), Ok(5556));
        // 8556 (5556's control port) taken by something else: skip to 5558.
        assert_eq!(free_console_port(&["emulator-5554".into()], |p| p != 8556), Ok(5558));
        assert!(free_console_port(&[], |_| false).is_err());
    }

    #[test]
    fn each_boot_adds_its_emulator_arguments_and_a_wipe_never_resumes_old_state() {
        assert!(Boot::Quick.args().is_empty());
        assert_eq!(Boot::Cold.args(), ["-no-snapshot-load"]);
        assert_eq!(Boot::Wipe.args(), ["-wipe-data", "-no-snapshot-load"]);
        assert_eq!(Boot::parse("Cold"), Ok(Boot::Cold));
        assert_eq!(Boot::parse(""), Ok(Boot::Quick));
        assert!(Boot::parse("factory").is_err());
    }

    #[test]
    fn a_log_name_never_escapes_the_logs_folder() {
        let path = log_file("../../evil name");
        assert_eq!(path.parent(), Some(crate::paths::logs_dir().as_path()));
        assert!(path.file_name().unwrap().to_string_lossy().starts_with("emulator-"));
    }

    #[test]
    fn the_tail_keeps_the_last_lines_that_say_something() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("e.log");
        std::fs::write(&path, "one\n\ntwo\nthree\n").unwrap();
        assert_eq!(log_tail(&path, 2), "two\nthree");
    }
}

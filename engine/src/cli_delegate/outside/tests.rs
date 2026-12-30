use std::collections::HashSet;
use std::io::Write as _;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use super::super::task::{TaskMode, TaskOrigin, TaskSender, TASK_FORMAT_VERSION};
use super::*;

#[derive(Default)]
struct FakeTurns {
    active: Mutex<HashSet<String>>,
    cancelled: Mutex<Vec<String>>,
    queued: Mutex<Vec<(String, String, String)>>,
}

impl Turns for FakeTurns {
    fn is_active(&self, thread_id: &str) -> bool {
        self.active.lock().unwrap().contains(thread_id)
    }
    fn busy_threads(&self) -> Vec<String> {
        let mut threads: Vec<_> = self.active.lock().unwrap().iter().cloned().collect();
        threads.sort();
        threads
    }
    fn cancel(&self, turn_id: &str) {
        self.cancelled.lock().unwrap().push(turn_id.to_string());
    }
    fn enqueue(&self, thread_id: &str, text: String, shown: String) -> Result<(), String> {
        self.queued.lock().unwrap().push((thread_id.to_string(), text, shown));
        Ok(())
    }
    fn is_queued(&self, _: &str, marker: &str) -> bool {
        self.queued.lock().unwrap().iter().any(|(_, text, _)| text.contains(marker))
    }
    fn withdraw(&self, _: &str, marker: &str) -> bool {
        let mut queued = self.queued.lock().unwrap();
        let before = queued.len();
        queued.retain(|(_, text, _)| !text.contains(marker));
        before != queued.len()
    }
    fn remote_enabled(&self) -> bool {
        true
    }
}

#[derive(Default)]
struct FakeWindow {
    name: String,
    started: Mutex<Vec<TaskRequest>>,
    answered: Mutex<Vec<(String, String, String)>>,
    published: Mutex<Vec<BridgeState>>,
    other: AtomicBool,
    held: AtomicBool,
}

impl TaskWindow for FakeWindow {
    fn start(&self, task: TaskRequest) {
        self.started.lock().unwrap().push(task);
    }
    fn answer(&self, turn_id: &str, tool_use_id: &str, content: String) -> Result<(), String> {
        self.answered.lock().unwrap().push((turn_id.into(), tool_use_id.into(), content));
        Ok(())
    }
    fn shown(&self) -> Shown {
        Shown { workspace: Some("E:/made-up".into()), ..Shown::default() }
    }
    fn another_window(&self) -> bool {
        self.other.load(Ordering::Relaxed)
    }
    /// Names of this test's own: the person's Aurora never sees them.
    fn take_own_name(&self) -> Option<SingleInstance> {
        SingleInstance::new(&format!("{}-own", self.name)).ok().filter(SingleInstance::is_single)
    }
    fn take_name(&self) -> Option<SingleInstance> {
        SingleInstance::new(&self.name).ok().filter(SingleInstance::is_single)
    }
    fn name_held(&self, held: bool) {
        self.held.store(held, Ordering::Relaxed);
    }
    fn publish(&self, state: &BridgeState) {
        self.published.lock().unwrap().push(state.clone());
    }
}

struct Rig {
    dir: tempfile::TempDir,
    inbox: Inbox,
    turns: Arc<FakeTurns>,
    window: Arc<FakeWindow>,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let inbox = Inbox::at(dir.path().join("cli-tasks"));
    assert!(inbox.dir().starts_with(dir.path()));
    Rig {
        inbox,
        turns: Arc::default(),
        window: Arc::new(FakeWindow {
            name: format!("aurora-test-{}", uuid::Uuid::new_v4()),
            ..FakeWindow::default()
        }),
        dir,
    }
}

impl Rig {
    fn run(&self) -> Outside {
        Outside::start(self.inbox.clone(), self.turns.clone(), self.window.clone()).unwrap()
    }
    fn send(&self, id: &str, thread: Option<&str>, delivery: Delivery) -> TaskRequest {
        let task = request(id, thread, delivery);
        self.inbox.write_request(&task).unwrap();
        task
    }
    fn started(&self) -> Vec<String> {
        self.window.started.lock().unwrap().iter().map(|t| t.id.clone()).collect()
    }
    fn transcript(&self, id: &str) -> String {
        std::fs::read_to_string(self.inbox.transcript_path(id)).unwrap_or_default()
    }
}

fn request(id: &str, thread: Option<&str>, delivery: Delivery) -> TaskRequest {
    TaskRequest {
        version: TASK_FORMAT_VERSION,
        id: id.to_string(),
        created_at: "2026-09-01T14:22:33Z".to_string(),
        prompt: "do it".to_string(),
        workspace_path: "E:/made-up".to_string(),
        thread_id: thread.map(str::to_string),
        provider_id: None,
        model: None,
        mode: TaskMode::Agent,
        out_path: None,
        origin: TaskOrigin { pid: 1, cwd: None, host: None },
        sender: TaskSender::default(),
        delivery,
        follows: None,
    }
}

fn until(what: &str, ready: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < end, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Unique per test: the record of bound turns is the process's.
fn id(of: &str) -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    format!("20261228T100000-{of}{}", N.fetch_add(1, Ordering::Relaxed))
}

#[test]
fn a_task_is_claimed_and_given_to_the_window_once() {
    let rig = rig();
    let task = rig.send(&id("a"), None, Delivery::AfterTurn);
    let outside = rig.run();
    until("the task", || !rig.started().is_empty());
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(rig.started(), [task.id.clone()]);
    assert!(rig.inbox.claimed_path(&task.id).exists());
    assert!(outside.is_taking());
}

#[test]
fn a_task_stopped_before_it_was_claimed_never_starts() {
    let rig = rig();
    let task = rig.send(&id("b"), None, Delivery::AfterTurn);
    cancel::request(&rig.inbox, &task.id).unwrap();
    let _outside = rig.run();
    until("the ending", || rig.inbox.outcome(&task.id) == Some(ResultKind::Cancelled));
    assert!(rig.started().is_empty());
    assert!(!rig.inbox.task_path(&task.id).exists());
}

#[test]
fn a_second_task_for_one_conversation_waits_for_the_first() {
    let rig = rig();
    let first = rig.send(&id("c1"), Some("chat-c"), Delivery::AfterTurn);
    let outside = rig.run();
    until("the first", || rig.started().len() == 1);
    let second = rig.send(&id("c2"), Some("chat-c"), Delivery::AfterTurn);
    until("the queued line", || rig.transcript(&second.id).contains("running a turn"));
    assert_eq!(rig.started(), [first.id.clone()], "the first has no turn yet");
    // Its turn opens, runs and ends.
    rig.turns.active.lock().unwrap().insert("chat-c".into());
    outside.opened(&first.id);
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(rig.started().len(), 1);
    rig.turns.active.lock().unwrap().clear();
    until("the second", || rig.started().len() == 2);
}

#[test]
fn fail_if_busy_closes_and_says_why() {
    let rig = rig();
    rig.turns.active.lock().unwrap().insert("chat-d".into());
    let task = rig.send(&id("d"), Some("chat-d"), Delivery::FailIfBusy);
    let _outside = rig.run();
    until("the ending", || rig.inbox.outcome(&task.id) == Some(ResultKind::Error));
    assert!(rig.transcript(&task.id).contains("fail_if_busy"));
    assert!(rig.started().is_empty());
}

#[test]
fn into_turn_gives_the_words_to_the_running_turn_and_ends_when_it_reads_them() {
    let rig = rig();
    rig.turns.active.lock().unwrap().insert("chat-e".into());
    let task = rig.send(&id("e"), Some("chat-e"), Delivery::IntoTurn);
    let _outside = rig.run();
    until("the queue", || !rig.turns.queued.lock().unwrap().is_empty());
    let (thread, text, shown) = rig.turns.queued.lock().unwrap()[0].clone();
    assert_eq!((thread.as_str(), shown.as_str()), ("chat-e", "do it"));
    assert!(text.contains("<message_source>") && text.contains(&task.id));
    assert!(rig.inbox.outcome(&task.id).is_none());
    rig.turns.queued.lock().unwrap().clear();
    until("the ending", || rig.inbox.outcome(&task.id) == Some(ResultKind::Success));
    assert!(rig.started().is_empty());
}

#[test]
fn into_turn_runs_as_its_own_turn_when_the_turn_ends_first() {
    let rig = rig();
    rig.turns.active.lock().unwrap().insert("chat-f".into());
    let task = rig.send(&id("f"), Some("chat-f"), Delivery::IntoTurn);
    let _outside = rig.run();
    until("the queue", || !rig.turns.queued.lock().unwrap().is_empty());
    rig.turns.active.lock().unwrap().clear();
    until("its own turn", || rig.started() == [task.id.clone()]);
    assert!(rig.turns.queued.lock().unwrap().is_empty(), "taken back, so it is not read twice");
}

#[test]
fn a_running_task_is_cancelled_and_answered_even_after_another_window_opens() {
    let rig = rig();
    let task = rig.send(&id("g"), None, Delivery::AfterTurn);
    let outside = rig.run();
    until("the task", || !rig.started().is_empty());
    let turn = format!("turn-{}", task.id);
    mirror::bind_for_test(&task.id, &turn, rig.inbox.transcript_path(&task.id));
    outside.opened(&task.id);
    rig.window.other.store(true, Ordering::Relaxed);
    until("giving way", || !outside.is_taking());

    let answer = serde_json::json!({
        "version": 1, "toolUseId": "call-1", "content": "the answer",
        "uiResult": {}, "questionIds": ["q1"], "answeredAt": "2026-12-28T10:00:00Z"
    });
    std::fs::write(
        rig.inbox.dir().join(format!("{}{}", task.id, question::ANSWER_SUFFIX)),
        answer.to_string(),
    )
    .unwrap();
    until("the answer", || !rig.window.answered.lock().unwrap().is_empty());
    assert_eq!(
        rig.window.answered.lock().unwrap()[0],
        (turn.clone(), "call-1".to_string(), "the answer".to_string())
    );

    cancel::request(&rig.inbox, &task.id).unwrap();
    until("the stop", || rig.turns.cancelled.lock().unwrap().contains(&turn));
    mirror::finish(&turn, mirror::Outcome::Failed("cancelled"));
    assert_eq!(rig.inbox.outcome(&task.id), Some(ResultKind::Cancelled));
}

#[test]
fn nothing_is_claimed_while_another_window_is_open_and_all_of_it_afterwards() {
    let rig = rig();
    // Left claimed by a program that is gone.
    let dead = rig.send(&id("h1"), None, Delivery::AfterTurn);
    rig.inbox.claim(&dead.id).unwrap();
    let waiting = rig.send(&id("h2"), None, Delivery::AfterTurn);
    rig.window.other.store(true, Ordering::Relaxed);
    let outside = rig.run();
    std::thread::sleep(Duration::from_millis(1200));
    assert!(rig.started().is_empty() && !outside.is_taking());
    assert!(rig.inbox.task_path(&waiting.id).exists());
    assert!(rig.inbox.outcome(&dead.id).is_none(), "it may be the other window's");
    assert!(rig.window.published.lock().unwrap().is_empty());

    rig.window.other.store(false, Ordering::Relaxed);
    until("the task", || rig.started() == [waiting.id.clone()]);
    assert_eq!(rig.inbox.outcome(&dead.id), Some(ResultKind::Error));
}

#[test]
fn what_never_started_goes_back_in_the_queue_when_the_window_closes() {
    let rig = rig();
    rig.turns.active.lock().unwrap().insert("chat-i".into());
    let handed = rig.send(&id("i1"), None, Delivery::AfterTurn);
    let queued = rig.send(&id("i2"), Some("chat-i"), Delivery::AfterTurn);
    let outside = rig.run();
    until("both", || rig.inbox.claimed_path(&queued.id).exists() && rig.started().len() == 1);
    outside.stop();
    assert!(rig.inbox.task_path(&handed.id).exists(), "given to the window, no turn yet");
    assert!(rig.inbox.task_path(&queued.id).exists(), "waiting behind a turn");
    assert!(rig.inbox.outcome(&handed.id).is_none() && rig.inbox.outcome(&queued.id).is_none());
}

#[test]
fn the_bridge_says_the_window_is_open_and_then_closed() {
    let rig = rig();
    let outside = rig.run();
    until("the bridge", || !rig.window.published.lock().unwrap().is_empty());
    std::thread::sleep(Duration::from_millis(1200));
    {
        let published = rig.window.published.lock().unwrap();
        assert_eq!(published.len(), 1, "only on change");
        assert!(published[0].window_open && published[0].enabled && !published[0].busy);
        assert_eq!(published[0].workspace.as_deref(), Some("E:/made-up"));
    }
    outside.stop();
    assert!(!rig.window.published.lock().unwrap().last().unwrap().window_open);
    let _ = &rig.dir;
}

#[test]
fn todays_name_is_held_only_while_a_task_is_open() {
    let rig = rig();
    let outside = rig.run();
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!rig.window.held.load(Ordering::Relaxed), "idle: today's app starts without waiting");
    let task = rig.send(&id("j"), None, Delivery::AfterTurn);
    until("the task", || !rig.started().is_empty());
    assert!(rig.window.held.load(Ordering::Relaxed), "open: an older today's app must not close it");
    outside.fail(&task.id, "made up");
    until("letting go", || !rig.window.held.load(Ordering::Relaxed));
    assert!(!owner::held_elsewhere(&rig.inbox, &task.id));
}

#[test]
fn an_answer_an_older_aurora_took_is_said_on_the_task() {
    let rig = rig();
    let task = rig.send(&id("k"), None, Delivery::AfterTurn);
    let outside = rig.run();
    until("the task", || !rig.started().is_empty());
    let turn = format!("turn-{}", task.id);
    mirror::bind_for_test(&task.id, &turn, rig.inbox.transcript_path(&task.id));
    outside.opened(&task.id);
    let ask = serde_json::json!({"questions": [{"id": "q", "prompt": "Which?", "options": ["a"]}]});
    append(&rig.inbox, &task.id, None, &TaskEvent::Tool {
        tool_use_id: "call".into(),
        name: question::ASK_TOOL.into(),
        input: ask,
    });
    append(&rig.inbox, &task.id, None, &TaskEvent::Notice { message: DROPPED_ANSWER.into() });
    until("the word to the sender", || rig.transcript(&task.id).contains("send the answer again"));
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(rig.transcript(&task.id).matches("send the answer again").count(), 1);
    mirror::finish(&turn, mirror::Outcome::Failed("cancelled"));
}

// ── The native window and today's app on one inbox ───────────────────────

const ROLE: &str = "AURORA_OUTSIDE_TEST_ROLE";

fn note(dir: &Path, line: String) {
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("said.log")).unwrap();
    // One write, so two programs never mix their lines.
    log.write_all(format!("{line}\n").as_bytes()).unwrap();
}

/// The native window's side: the real runner, with turns that stay running.
struct Native {
    dir: PathBuf,
    runner: std::sync::OnceLock<Arc<Outside>>,
}

impl TaskWindow for Native {
    fn start(&self, task: TaskRequest) {
        let turn = format!("turn-{}", task.id);
        mirror::bind_for_test(&task.id, &turn, Inbox::open().transcript_path(&task.id));
        note(&self.dir, format!("native started {}", task.id));
        let runner = loop {
            if let Some(runner) = self.runner.get() {
                break runner.clone();
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        runner.opened(&task.id);
    }
    fn answer(&self, turn_id: &str, _: &str, content: String) -> Result<(), String> {
        note(&self.dir, format!("native answer {turn_id} {content}"));
        Ok(())
    }
    fn shown(&self) -> Shown {
        Shown::default()
    }
    fn another_window(&self) -> bool {
        self.dir.join("today-open").exists()
    }
}

struct NativeTurns(PathBuf);

impl Turns for NativeTurns {
    fn is_active(&self, _: &str) -> bool {
        false
    }
    fn busy_threads(&self) -> Vec<String> {
        Vec::new()
    }
    fn cancel(&self, turn_id: &str) {
        note(&self.0, format!("native cancel {turn_id}"));
        mirror::finish(turn_id, mirror::Outcome::Failed("cancelled"));
    }
    fn enqueue(&self, _: &str, _: String, _: String) -> Result<(), String> {
        Ok(())
    }
    fn is_queued(&self, _: &str, _: &str) -> bool {
        false
    }
    fn withdraw(&self, _: &str, _: &str) -> bool {
        false
    }
    fn remote_enabled(&self) -> bool {
        false
    }
}

/// Today's app as `watcher.rs` works: once at start, then 120 ms after a
/// request, cancel or answer file appears. `older`: as built before `owner`.
fn todays_app(dir: &Path, older: bool) {
    let inbox = Inbox::open();
    let name = presence::hold().expect("a name");
    // What it does with tasks left open, when it is the only Aurora.
    if name.is_single() {
        for id in inbox.claimed_ids() {
            if inbox.outcome(&id).is_none() && (older || !owner::held_elsewhere(&inbox, &id)) {
                mirror::close_unstarted_in(&inbox, &id, ResultKind::Error, Some("left over".into()));
            }
        }
    }
    let (wake, woken) = std::sync::mpsc::channel();
    let _watch = watch(inbox.dir(), wake);
    note(dir, "today ready".to_string());
    let end = Instant::now() + Duration::from_secs(60);
    while !dir.join("stop").exists() && Instant::now() < end {
        let answers = if older { question::waiting_answers(&inbox) } else { owner::answers_to_take(&inbox) };
        for id in answers {
            if question::take_answer(&inbox, &id).is_some() {
                note(dir, format!("today answer {id}"));
            }
        }
        let cancels = if older { cancel::pending(&inbox) } else { owner::cancels_to_take(&inbox) };
        for id in cancels {
            match decide_cancel(&inbox, &id) {
                CancelAction::Wait => {}
                CancelAction::CloseUnstarted => {
                    cancel::take(&inbox, &id);
                    mirror::close_unstarted_in(&inbox, &id, ResultKind::Cancelled, None);
                    note(dir, format!("today closed {id}"));
                }
                _ => {
                    cancel::take(&inbox, &id);
                }
            }
        }
        for request in inbox.pending().unwrap_or_default() {
            let elsewhere = request
                .thread_id
                .as_deref()
                .is_some_and(|thread| owner::thread_held_elsewhere(&inbox, thread));
            if (older || !elsewhere) && inbox.claim(&request.id).is_ok() {
                note(dir, format!("today claimed {}", request.id));
            }
        }
        // It looks only when a file event wakes it, never on a timer.
        while woken.recv_timeout(Duration::from_millis(100)).is_err() {
            if dir.join("stop").exists() || Instant::now() >= end {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(120));
        while woken.try_recv().is_ok() {}
    }
}

#[test]
fn one_of_two_auroras() {
    let (Some(dir), Ok(role)) = (std::env::var_os(CHILD).map(PathBuf::from), std::env::var(ROLE)) else {
        return;
    };
    assert!(Inbox::open().dir().starts_with(&dir), "the inbox must be the made-up one");
    if role != "native" {
        return todays_app(&dir, role == "older");
    }
    let window = Arc::new(Native { dir: dir.clone(), runner: Default::default() });
    let turns = Arc::new(NativeTurns(dir.clone()));
    let outside = Arc::new(Outside::start(Inbox::open(), turns, window.clone()).unwrap());
    let _ = window.runner.set(outside);
    let end = Instant::now() + Duration::from_secs(60);
    while !dir.join("stop").exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn answer_file(inbox: &Inbox, id: &str, content: &str) {
    let answer = serde_json::json!({
        "version": 1, "toolUseId": "call", "content": content,
        "uiResult": {}, "questionIds": ["q"], "answeredAt": "2026-12-28T10:00:00Z"
    });
    let path = question::answer_path(inbox, id);
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, answer.to_string()).unwrap();
    std::fs::rename(temp, path).unwrap();
}

/// Where a program started on this data folder looks (`paths::cli_tasks_dir`).
fn inbox_in(data: &std::path::Path) -> PathBuf {
    data.join("data").join("cli-tasks")
}

/// Both directions: what belongs to the native window's task reaches it with
/// today's app open, and today's keeps what is its own.
fn native_beside_todays(today_role: &str) {
    let dir = tempfile::tempdir().unwrap();
    let inbox = Inbox::at(inbox_in(dir.path()));
    std::fs::create_dir_all(inbox.dir()).unwrap();
    let key = format!("aurora-test-{}", uuid::Uuid::new_v4());
    let start = |role: &str| {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["cli_delegate::outside::tests::one_of_two_auroras", "--exact", "--nocapture"])
            .env(CHILD, dir.path())
            .env(ROLE, role)
            .env("AURORA_DATA_ROOT", dir.path())
            .env("AURORA_PRESENCE_KEY", &key)
            .env("AURORA_QUIET_PATHS", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        Program(child)
    };
    let said = || std::fs::read_to_string(dir.path().join("said.log")).unwrap_or_default();
    let heard = |line: String| until(&line, || said().contains(&line));
    let send = |name: &str, thread: &str| {
        let task = request(&format!("20261228T120000-{name}"), Some(thread), Delivery::AfterTurn);
        inbox.write_request(&task).unwrap();
        task.id
    };

    let _native = start("native");
    let first = send("first", "chat-x");
    heard(format!("native started {first}"));

    // Today's app starts while that task runs, and its window opens.
    let _today = start(today_role);
    heard("today ready".to_string());
    std::fs::write(dir.path().join("today-open"), b"").unwrap();
    std::thread::sleep(Duration::from_millis(900));
    assert!(inbox.outcome(&first).is_none(), "not closed as left over");

    for round in 0..5 {
        answer_file(&inbox, &first, &format!("round-{round}"));
        heard(format!("native answer turn-{first} round-{round}"));
        std::thread::sleep(Duration::from_millis(300));
    }
    let follow = send("follow", "chat-x");
    let taken = [format!("native started {follow}"), format!("today claimed {follow}")];
    if today_role == "today" {
        heard(taken[0].clone());
    } else {
        // An older build asks no one. The native window is ahead of its 120 ms on
        // a PC with time to spare; on a loaded one either may be first.
        until("the follow-up is taken", || taken.iter().any(|line| said().contains(line)));
        std::thread::sleep(Duration::from_millis(400));
    }
    let takers = taken.iter().filter(|line| said().contains(*line)).count();
    assert_eq!(takers, 1, "it ran twice: {}", said());
    cancel::request(&inbox, &first).unwrap();
    heard(format!("native cancel turn-{first}"));
    assert_eq!(inbox.outcome(&first), Some(ResultKind::Cancelled));

    // Today's own: a new task, and what belongs to it.
    let theirs = send("theirs", "chat-y");
    heard(format!("today claimed {theirs}"));
    answer_file(&inbox, &theirs, "for today");
    heard(format!("today answer {theirs}"));
    // Past the grace of a cancel: no one closed what was not theirs.
    std::thread::sleep(Duration::from_millis(1500));

    let all = said();
    // Today's build as it is now never touches it. An older one may read the
    // file too, in a tie; the native window has every answer either way.
    if today_role == "today" {
        assert!(!all.contains(&format!("today answer {first}")), "{all}");
        assert!(!all.contains(&taken[1]), "{all}");
    }
    assert!(!all.contains("today closed"), "{all}");
    assert!(!all.contains(&theirs.replace("2026", "turn-2026")), "{all}");
    assert!(!all.contains(&format!("native started {theirs}")), "{all}");
    let ending = std::fs::read_to_string(inbox.transcript_path(&first)).unwrap();
    assert_eq!(ending.matches("\"type\":\"result\"").count(), 1, "{ending}");
    std::fs::write(dir.path().join("stop"), b"").unwrap();
}

#[test]
fn a_native_task_keeps_its_answer_cancel_and_follow_up_with_todays_app_open() {
    native_beside_todays("today");
}

#[test]
fn and_with_an_older_todays_app_that_knows_no_owner() {
    native_beside_todays("older");
}

// ── Two programs on one inbox ────────────────────────────────────────────

const CHILD: &str = "AURORA_OUTSIDE_TEST_CHILD";

/// One of the two programs of the test below: the real presence name (made up
/// by the parent) and the real inbox of the parent's data folder.
struct ChildWindow {
    log: PathBuf,
    runner: std::sync::OnceLock<Arc<Outside>>,
}

impl TaskWindow for ChildWindow {
    fn start(&self, task: TaskRequest) {
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(&self.log).unwrap();
        writeln!(log, "{} {}", std::process::id(), task.id).unwrap();
        // Its turn starts and ends at once.
        append(&Inbox::open(), &task.id, None, &TaskEvent::Result {
            subtype: ResultKind::Success,
            result: None,
            error: None,
            duration_ms: 0,
            num_turns: 1,
        });
    }
    fn answer(&self, _: &str, _: &str, _: String) -> Result<(), String> {
        Ok(())
    }
    fn shown(&self) -> Shown {
        Shown::default()
    }
    fn another_window(&self) -> bool {
        false
    }
}

#[test]
fn a_second_program() {
    let Some(dir) = std::env::var_os(CHILD).map(PathBuf::from) else {
        return;
    };
    let inbox = Inbox::open();
    assert!(inbox.dir().starts_with(&dir), "the inbox must be the made-up one");
    let window = Arc::new(ChildWindow { log: dir.join("taken.log"), runner: Default::default() });
    let outside = Arc::new(Outside::start(inbox, Arc::new(FakeTurns::default()), window.clone()).unwrap());
    let _ = window.runner.set(outside);
    let end = Instant::now() + Duration::from_secs(60);
    while !dir.join("stop").exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct Program(std::process::Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn two_programs_on_one_inbox_take_each_task_once_and_the_second_takes_over() {
    let dir = tempfile::tempdir().unwrap();
    let inbox = Inbox::at(inbox_in(dir.path()));
    std::fs::create_dir_all(inbox.dir()).unwrap();
    let key = format!("aurora-test-{}", uuid::Uuid::new_v4());
    let start = || {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["cli_delegate::outside::tests::a_second_program", "--exact", "--nocapture"])
            .env(CHILD, dir.path())
            .env("AURORA_DATA_ROOT", dir.path())
            .env("AURORA_PRESENCE_KEY", &key)
            .env("AURORA_QUIET_PATHS", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        Program(child)
    };
    let mut programs = [start(), start()];
    let taken = || -> Vec<(u32, String)> {
        std::fs::read_to_string(dir.path().join("taken.log"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(pid, id)| (pid.parse().unwrap(), id.to_string()))
            .collect()
    };
    let send = |from: usize| -> Vec<String> {
        (from..from + 30)
            .map(|n| {
                let task = request(&format!("20261228T110000-{n:03}"), None, Delivery::AfterTurn);
                inbox.write_request(&task).unwrap();
                task.id
            })
            .collect()
    };

    let first = send(0);
    until("the first thirty", || taken().len() >= first.len());
    std::thread::sleep(Duration::from_millis(1200));
    let seen = taken();
    let mut ids: Vec<String> = seen.iter().map(|(_, id)| id.clone()).collect();
    ids.sort();
    assert_eq!(ids, first, "each task exactly once");
    let holder = seen[0].0;
    assert!(seen.iter().all(|(pid, _)| *pid == holder), "one program takes the work");

    let at = programs.iter().position(|p| p.0.id() == holder).unwrap();
    programs[at].0.kill().unwrap();
    programs[at].0.wait().unwrap();
    let second = send(30);
    until("the other to take over", || taken().len() >= first.len() + second.len());
    std::thread::sleep(Duration::from_millis(600));
    let later = &taken()[first.len()..];
    let mut ids: Vec<String> = later.iter().map(|(_, id)| id.clone()).collect();
    ids.sort();
    assert_eq!(ids, second);
    assert!(later.iter().all(|(pid, _)| *pid == programs[1 - at].0.id()));
    std::fs::write(dir.path().join("stop"), b"").unwrap();
}

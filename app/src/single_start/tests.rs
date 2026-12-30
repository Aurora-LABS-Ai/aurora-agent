//! Two real programs on made-up window folders; no window is opened or moved.

use std::io::Write as _;

use super::*;

const FOLDER: &str = "AURORA_SINGLE_TEST_FOLDER";

fn until(what: &str, ready: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(Instant::now() < end, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wanted(folder: &str) -> Asked {
    Asked { folder: Some(folder.into()), front: false }
}

/// The first program of the tests below.
#[test]
fn the_first_window() {
    let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) else {
        return;
    };
    let first = start(&folder, &Asked::default(), Duration::from_secs(3)).expect("first");
    std::fs::write(folder.join("ready"), b"").unwrap();
    let end = Instant::now() + Duration::from_secs(60);
    while Instant::now() < end && !folder.join("stop").exists() {
        if let Ok(asked) = first.asked.try_recv() {
            let mut log = OpenOptions::new().create(true).append(true).open(folder.join("got")).unwrap();
            writeln!(log, "{}", asked.folder.unwrap_or_default()).unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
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
fn a_second_start_hands_its_folder_to_the_first_and_ends() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("window");
    std::fs::create_dir_all(&folder).unwrap();
    let mut first = Program(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["single_start::tests::the_first_window", "--exact", "--nocapture"])
            .env(FOLDER, &folder)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    until("the first window", || folder.join("ready").exists());

    let second = start(&folder, &wanted("C:/made-up/project"), Duration::from_secs(10));
    assert!(second.is_none(), "handed over");
    until("the folder to arrive", || {
        std::fs::read_to_string(folder.join("got")).unwrap_or_default().contains("C:/made-up/project")
    });
    assert!(requests(&folder).is_empty());

    // Other window files: a run on made-up data is its own.
    let apart = start(&dir.path().join("other"), &wanted("x"), Duration::from_secs(1)).expect("its own");
    assert!(apart._lock.is_some());

    // The first is gone: the next start is the window.
    first.0.kill().unwrap();
    first.0.wait().unwrap();
    let next = start(&folder, &wanted("y"), Duration::from_secs(1)).expect("first again");
    assert!(next._lock.is_some());
}

#[test]
fn a_window_that_does_not_answer_does_not_stop_a_second_one() {
    let dir = tempfile::tempdir().unwrap();
    // Held, and nobody reading: a stuck window.
    let stuck = File::create(dir.path().join(LOCK)).unwrap();
    stuck.try_lock().unwrap();
    let second = start(dir.path(), &wanted("z"), Duration::from_millis(300)).expect("opens anyway");
    assert!(second._lock.is_none());
    assert!(requests(dir.path()).is_empty(), "its request is taken back");
}

//! The speech commands against a made-up program in place of CrispASR: it is
//! started only by a call, and closing ends it. No microphone, model or sound.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aurora_lib::native::{EventSink, Events};
use serde_json::{json, Value};

#[path = "../src/speech_commands.rs"]
mod speech_commands;

/// Stands for `crispasr`: notes its process id, then either answers as the
/// read-aloud server (four bytes of sound) or just stays until it is ended.
const PROGRAM: &str = r#"
use std::io::{Read, Write};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let server = args.iter().any(|a| a == "--server");
    let name = if server { "server.pid" } else { "stream.pid" };
    std::fs::write(name, std::process::id().to_string()).unwrap();
    if server {
        let port: u16 = args[args.iter().position(|a| a == "--port").unwrap() + 1].parse().unwrap();
        for stream in std::net::TcpListener::bind(("127.0.0.1", port)).unwrap().incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n\x00\x40\x00\xC0");
        }
    }
    loop { std::thread::sleep(std::time::Duration::from_secs(60)) }
}
"#;

struct Quiet;
impl EventSink for Quiet {
    fn emit_value(&self, _: &str, _: Value) {}
}

fn alive(pid: &str) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .expect("tasklist");
    String::from_utf8_lossy(&out.stdout).contains("crispasr")
}

fn pid(file: &Path) -> String {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(text) = std::fs::read_to_string(file) {
            if !text.is_empty() {
                return text;
            }
        }
        assert!(Instant::now() < end, "the program did not start: {}", file.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn made_up() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aurora-speech-test-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("kokoro/voices")).unwrap();
    std::fs::create_dir_all(dir.join("kokoro/espeak/espeak-ng-data")).unwrap();
    for file in ["model.gguf", "kokoro/kokoro.gguf", "kokoro/voices/heart.gguf", "kokoro/espeak/espeak-ng.dll"] {
        std::fs::write(dir.join(file), b"made up").unwrap();
    }
    std::fs::write(dir.join("program.rs"), PROGRAM).unwrap();
    let built = Command::new("rustc")
        .args(["--edition", "2021", "-o", "crispasr.exe", "program.rs"])
        .current_dir(&dir)
        .status()
        .expect("rustc");
    assert!(built.success());
    dir
}

#[tokio::test(flavor = "multi_thread")]
async fn programs_start_on_a_call_and_end_when_the_window_closes() {
    if !cfg!(windows) {
        return;
    }
    let dir = made_up();
    let events: Events = Arc::new(Quiet);
    let path = |p: &str| dir.join(p).to_string_lossy().into_owned();

    let config = json!({ "engine": "phonon", "runtimePath": path(""), "modelPath": path("model.gguf"),
        "backend": "auto", "chunkMs": 320, "unfixedTokens": 2 });
    assert!(!dir.join("stream.pid").exists() && !dir.join("kokoro/voices/server.pid").exists());
    let session = speech_commands::run("speech_stream_arm", json!({ "config": config }), events.clone())
        .await
        .expect("armed");
    let dictation = pid(&dir.join("stream.pid"));
    assert!(alive(&dictation));

    let spoken = speech_commands::run(
        "read_aloud_speak",
        json!({ "config": { "runtimePath": path(""), "voiceFolder": path("kokoro") },
            "text": "Made up.", "voice": "heart", "speed": 1.0 }),
        events.clone(),
    )
    .await
    .expect("spoken");
    assert_eq!(spoken["pcm"], "AEAAwA==");
    let voice = pid(&dir.join("kokoro/voices/server.pid"));
    assert!(alive(&voice));

    speech_commands::shutdown().await;
    let end = Instant::now() + Duration::from_secs(10);
    while (alive(&dictation) || alive(&voice)) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!alive(&dictation), "the dictation program was left running");
    assert!(!alive(&voice), "the voice program was left running");
    assert!(speech_commands::run("speech_stream_write", json!({ "sessionId": session, "pcmBase64": "AAAAAA==" }), events)
        .await
        .is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

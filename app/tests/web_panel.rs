//! Runs the real program (WebView2 needs a real window; a headless GPUI window
//! has none). The window never takes the keyboard. Needs a desktop session.

use std::process::Command;

#[test]
#[ignore = "opens a window: run it on purpose with `cargo test --test web_panel -- --ignored`"]
fn twenty_web_panels_open_and_close_under_a_blinking_caret() {
    let run = Command::new(env!("CARGO_BIN_EXE_aurora-window"))
        .args(["--sample", "--no-focus", "--web-cycles", "20"])
        .output()
        .expect("the program did not start");
    let said = String::from_utf8_lossy(&run.stdout);
    let failed = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "it ended with {}\n{said}\n{failed}", run.status);
    assert!(said.contains("20 web cycles passed"), "{said}\n{failed}");
}

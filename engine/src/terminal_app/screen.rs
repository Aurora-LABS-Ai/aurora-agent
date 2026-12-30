//! The terminal's screen is the app's alone while it runs.
//!
//! The engine runs in this process, and well over a hundred places in it
//! print straight to stdout or stderr (provider diagnostics, the code index,
//! the permission gate). In the desktop app those go nowhere; here they would
//! land on top of the drawn screen, and stay there, because only changed cells
//! are redrawn. So the app draws through its own handle to the console, and
//! the process's stdout and stderr point at a file until the terminal is
//! handed back: `<logs>/terminal-output.log`, started fresh each run.
//!
//! Aurora's log lines are not in that file: `logging::mirror_to_terminal(false)`
//! already keeps them in aurora.log only.
//!
//! Windows only for now. Elsewhere the app draws through stdout as before and
//! a stray print can still mark the screen.

use std::io;

/// What the app draws through. Everything written is collected and reaches
/// the terminal in one piece.
///
/// **A frame is one write** ([`FrameHold`]). The
/// drawing library sends a frame as three: the changed cells, then "show the
/// cursor", then "put it in the message box". Between the first and the last
/// the cursor stands on the last cell drawn, and with a spinner turning that
/// is 25 times a second: in Alvan's recording (2026-12-10) the cursor is
/// beside the spinner in about one frame of three and in the box in the
/// rest. Held back until the frame is whole, and with the cursor hidden
/// while it moves, the terminal never has a half-drawn frame to show.
pub struct Out<S = Sink> {
    sink: S,
    pending: Vec<u8>,
    in_frame: FrameHold,
}

/// The switch that holds a frame back until it is whole. The loop keeps one
/// ([`Out::hold`]) because the drawing library owns the writer itself and
/// hands back only its `Write` side.
#[derive(Clone, Default)]
pub struct FrameHold(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl FrameHold {
    /// A frame starts: nothing written to `out` reaches the terminal until
    /// [`Self::end`]. The cursor is hidden first; the frame's last
    /// instruction shows it again in its place.
    pub fn begin(&self, out: &mut impl io::Write) -> io::Result<()> {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
        out.write_all(HIDE_CURSOR)
    }

    /// The frame is whole: send it.
    pub fn end(&self, out: &mut impl io::Write) -> io::Result<()> {
        self.0.store(false, std::sync::atomic::Ordering::Relaxed);
        out.flush()
    }

    fn held(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(not(windows))]
pub type Sink = io::Stdout;
#[cfg(windows)]
pub type Sink = Console;

#[cfg(not(windows))]
pub fn out() -> io::Result<Out> {
    Ok(Out::over(io::stdout()))
}

/// Hide the cursor: it is shown again, in its place, by the frame's last
/// instruction.
const HIDE_CURSOR: &[u8] = b"\x1b[?25l";

impl<S: io::Write> Out<S> {
    fn over(sink: S) -> Self {
        Self { sink, pending: Vec::with_capacity(64 * 1024), in_frame: FrameHold::default() }
    }

    /// The switch for this writer's frames.
    pub fn hold(&self) -> FrameHold {
        self.in_frame.clone()
    }

    /// Send what is collected, in whole characters; the bytes of a character
    /// that has not all arrived wait for the rest.
    fn send(&mut self) -> io::Result<()> {
        let (text, held_back) = whole_characters(&self.pending);
        let keep = self.pending.len() - held_back;
        // Whatever happens to the write, these bytes are done with: a frame
        // the terminal refused is dropped whole. Kept, it would be written
        // again in front of the next one, and grow each time.
        self.pending.drain(..keep);
        if text.is_empty() {
            return Ok(());
        }
        self.sink.write_all(text.as_bytes())?;
        self.sink.flush()
    }
}

impl<S: io::Write> io::Write for Out<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    /// Inside a frame a flush waits for the frame's end.
    fn flush(&mut self) -> io::Result<()> {
        if self.in_frame.held() {
            return Ok(());
        }
        self.send()
    }
}

/// The console itself, whatever stdout points at.
///
/// Bytes written straight to a console handle are read in the console's code
/// page, which is rarely UTF-8: every box line and the wordmark's half blocks
/// would come out as two or three wrong letters each. Rust's own stdout
/// avoids that by handing the console UTF-16 (`WriteConsoleW`), and so does
/// this. It is only ever handed whole characters ([`Out::send`]).
#[cfg(windows)]
pub struct Console(std::fs::File);

#[cfg(windows)]
pub fn out() -> io::Result<Out> {
    let console = std::fs::OpenOptions::new().read(true).write(true).open("CONOUT$")?;
    Ok(Out::over(Console(console)))
}

#[cfg(windows)]
impl io::Write for Console {
    /// All of `bytes` (UTF-8, whole characters) or an error: never a part.
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::HANDLE;
        use windows_sys::Win32::System::Console::WriteConsoleW;

        let wide: Vec<u16> = String::from_utf8_lossy(bytes).encode_utf16().collect();
        let mut done = 0;
        while done < wide.len() {
            // In pieces the console takes in one call, never ending between
            // the two halves of one character.
            let mut len = (wide.len() - done).min(16 * 1024);
            if len > 1 && (0xD800..0xDC00).contains(&wide[done + len - 1]) {
                len -= 1;
            }
            let mut written = 0u32;
            // SAFETY: `wide[done..done + len]` is a live slice, and the handle
            // is this struct's own open console.
            let ok = unsafe { WriteConsoleW(self.0.as_raw_handle() as HANDLE, wide[done..].as_ptr(), len as u32, &mut written, std::ptr::null()) };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            done += written as usize;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The text in `bytes` that can be written now, and how many bytes at the
/// end wait for the rest of their character. Bytes that are no character at
/// all are left out, so one bad byte cannot hold everything after it back.
fn whole_characters(bytes: &[u8]) -> (String, usize) {
    let mut text = String::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                text.push_str(valid);
                return (text, 0);
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                // Checked just above to be UTF-8.
                text.push_str(std::str::from_utf8(valid).unwrap_or_default());
                match error.error_len() {
                    Some(bad) => rest = &after[bad..],
                    None => return (text, after.len()),
                }
            }
        }
    }
}

#[cfg(windows)]
mod redirect {
    use std::fs::File;
    use std::os::windows::io::AsRawHandle;
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};

    /// The handles stdout and stderr had (as numbers: a raw handle is not
    /// `Send`), and the file they point at meanwhile, kept open until they
    /// are put back.
    static HELD: Mutex<Option<(usize, usize, File)>> = Mutex::new(None);

    /// Point stdout and stderr at `file`, started empty.
    pub fn begin(file: &std::path::Path) -> std::io::Result<()> {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_some() {
            return Ok(());
        }
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let sink = File::create(file)?;
        // SAFETY: plain Win32 calls on this process's own standard handles;
        // `sink` stays open in `HELD` for as long as they point at it.
        unsafe {
            let out = GetStdHandle(STD_OUTPUT_HANDLE);
            let err = GetStdHandle(STD_ERROR_HANDLE);
            SetStdHandle(STD_OUTPUT_HANDLE, sink.as_raw_handle() as HANDLE);
            SetStdHandle(STD_ERROR_HANDLE, sink.as_raw_handle() as HANDLE);
            *held = Some((out as usize, err as usize, sink));
        }
        Ok(())
    }

    pub fn end() {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((out, err, _sink)) = held.take() {
            // SAFETY: the two handles are the ones this process started with.
            unsafe {
                SetStdHandle(STD_OUTPUT_HANDLE, out as HANDLE);
                SetStdHandle(STD_ERROR_HANDLE, err as HANDLE);
            }
        }
    }
}

/// Point stdout and stderr away from the terminal. A failure is not fatal:
/// the app still runs, with stray prints able to mark the screen as before.
pub fn keep_prints_off() {
    #[cfg(windows)]
    if let Err(error) = redirect::begin(&crate::paths::logs_dir().join("terminal-output.log")) {
        crate::logging::log_warn(
            "terminal",
            &format!("could not keep the engine's own prints off the screen: {error}"),
        );
    }
}

/// Give stdout and stderr back. Safe to call twice, and from a panic hook.
pub fn give_prints_back() {
    #[cfg(windows)]
    redirect::end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_characters_are_written_and_a_bad_byte_holds_nothing_back() {
        assert_eq!(whole_characters("╭─ aurora".as_bytes()), ("╭─ aurora".to_string(), 0));
        // "╭" is three bytes; two of them have arrived.
        let cut = &"ok ╭".as_bytes()[.."ok ╭".len() - 1];
        assert_eq!(whole_characters(cut), ("ok ".to_string(), 2), "the half character waits for its last byte");
        assert_eq!(whole_characters(b"a\xFFb"), ("ab".to_string(), 0), "a byte that is no character is left out");
    }

    /// What the engine prints lands in the file while the app has the screen,
    /// and on the terminal again after. Run alone (`-- --ignored`): for its
    /// moment it moves the whole test run's output, other tests' lines too.
    #[cfg(windows)]
    #[test]
    #[ignore = "redirects the whole process's output; run it on its own"]
    fn prints_go_to_the_file_while_the_app_has_the_screen() {
        use std::io::Write;
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("logs").join("terminal-output.log");
        redirect::begin(&file).expect("redirected");
        io::stdout().write_all(b"a provider's own print\n").and_then(|()| io::stdout().flush()).expect("stdout");
        io::stderr().write_all(b"a tool's own warning\n").expect("stderr");
        redirect::end();
        redirect::end();
        let kept = std::fs::read_to_string(&file).expect("the file");
        assert_eq!(kept.replace('\r', ""), "a provider's own print\na tool's own warning\n");
        io::stdout().write_all(b"").expect("stdout works again after the hand-back");
    }

    /// The real console, when the tests run in one: a frame with box lines
    /// and half blocks is accepted whole. Skipped where there is no console
    /// (a pipe, CI).
    #[cfg(windows)]
    #[test]
    fn a_frame_goes_to_the_console_in_one_flush() {
        use std::io::Write;
        let mut out = match out() {
            Ok(out) => out,
            // `AURORA_TEST_NEEDS_CONSOLE=1` makes "no console" a failure, for
            // a run that is known to have one.
            Err(error) if std::env::var_os("AURORA_TEST_NEEDS_CONSOLE").is_some() => panic!("no console: {error}"),
            Err(_) => return,
        };
        write!(out, "\u{1b}[s╭─▄▀ aurora\u{1b}[u\u{1b}[K").expect("collected");
        assert!(!out.pending.is_empty(), "nothing is written before the flush");
        out.flush().expect("the console took it");
        assert!(out.pending.is_empty());
    }

    /// Counts the pieces it is handed.
    #[derive(Default)]
    struct Pieces(Vec<String>);

    impl io::Write for Pieces {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.push(String::from_utf8_lossy(bytes).into_owned());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Alvan's recording, 2026-12-10: the cursor stood beside the spinner in
    /// one frame of three. The drawing library flushes a frame three times
    /// (cells, show cursor, place cursor); each flush was its own write, and
    /// the terminal showed the cursor wherever the first one left it.
    #[test]
    fn a_frame_reaches_the_terminal_as_one_piece_with_the_cursor_hidden_first() {
        use std::io::Write;
        let mut out = Out::over(Pieces::default());
        let hold = out.hold();
        hold.begin(&mut out).expect("begun");
        // The three flushes of one drawn frame.
        for part in ["cells…", "\u{1b}[?25h", "\u{1b}[5;9H"] {
            out.write_all(part.as_bytes()).and_then(|()| out.flush()).expect("collected");
        }
        assert!(out.sink.0.is_empty(), "nothing leaves before the frame is whole");
        hold.end(&mut out).expect("sent");
        assert_eq!(out.sink.0, ["\u{1b}[?25lcells…\u{1b}[?25h\u{1b}[5;9H"]);
        // Outside a frame a flush sends at once, as before.
        out.write_all(b"x").and_then(|()| out.flush()).expect("sent");
        assert_eq!(out.sink.0.len(), 2);
    }
}

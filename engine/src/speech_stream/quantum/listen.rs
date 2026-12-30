//! Turns an open microphone and a program that reads whole recordings into live
//! sentences.
//!
//! quantum-speech answers one recording at a time and is fast enough to read
//! the open sentence again every fifth of a second, so that is what happens:
//! [`Gate`] says where a sentence starts and ends, the sentence so far is read
//! again and again (`Revise`), and once more when it ends (`Commit`).
//!
//! Wire, from `crates/quantum-speech/src/main.rs`:
//!
//! ```text
//! in:  u32 id, u32 sample count, that many f32 samples (little endian)
//! out: {"ready":true}   once, when the model is loaded
//!      {"id":7,"ms":31,"text":"..."}
//!      {"error":"..."}  then it ends
//! ```

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, Lines};
use tokio::sync::mpsc::UnboundedReceiver;

use super::gate::{Gate, GateEvent, RATE};

/// The gate judges sound in pieces of 64 ms, as in Agent Studio.
const PIECE: usize = 1024;
/// New sound before the open sentence is read again.
const NEW_SOUND: usize = RATE / 5;

/// What the composer is told, in order.
#[derive(Debug, PartialEq, Eq)]
pub enum Update {
    /// The model is loaded and listening.
    Ready,
    /// The open sentence now reads this.
    Revise(String),
    /// The open sentence is finished and reads this.
    Commit(String),
}

/// The running program's two ends.
struct Program<W, R> {
    input: W,
    output: Lines<R>,
    next_id: u32,
}

impl<W: AsyncWrite + Unpin, R: AsyncBufRead + Unpin> Program<W, R> {
    async fn answer(&mut self) -> Result<serde_json::Value, String> {
        let line = self
            .output
            .next_line()
            .await
            .map_err(|error| format!("The speech program stopped answering: {error}"))?
            .ok_or_else(|| "The speech program closed unexpectedly.".to_string())?;
        let answer: serde_json::Value = serde_json::from_str(&line)
            .map_err(|_| format!("The speech program gave an answer Aurora cannot read: {line}"))?;
        match answer.get("error").and_then(serde_json::Value::as_str) {
            Some(error) => Err(format!("The speech program could not continue: {error}.")),
            None => Ok(answer),
        }
    }

    async fn read(&mut self, sound: &[f32]) -> Result<String, String> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let mut frame = Vec::with_capacity(8 + sound.len() * 4);
        frame.extend_from_slice(&id.to_le_bytes());
        frame.extend_from_slice(&(sound.len() as u32).to_le_bytes());
        for sample in sound {
            frame.extend_from_slice(&sample.to_le_bytes());
        }
        let sent = async {
            self.input.write_all(&frame).await?;
            self.input.flush().await
        };
        sent.await
            .map_err(|error| format!("Could not send audio to the speech program: {error}"))?;
        let answer = self.answer().await?;
        Ok(answer
            .get("text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string())
    }
}

/// Wait for the program to load its model. An error says why it could not.
pub async fn wait_until_ready<R: AsyncBufRead + Unpin>(output: R) -> Result<(), String> {
    let mut program = Program { input: tokio::io::sink(), output: output.lines(), next_id: 0 };
    program.answer().await.map(|_| ())
}

/// Listen until `audio` closes, which is the user pressing stop. The sentence
/// still open then is read once more and committed. Returning drops the
/// program's input, which ends it.
pub async fn listen<W, R>(
    input: W,
    output: R,
    mut audio: UnboundedReceiver<Vec<f32>>,
    mut tell: impl FnMut(Update),
) -> Result<(), String>
where
    W: AsyncWrite + Unpin,
    R: AsyncBufRead + Unpin,
{
    let mut program = Program { input, output: output.lines(), next_id: 0 };
    program.answer().await?;
    tell(Update::Ready);

    let mut gate = Gate::new();
    let mut waiting: Vec<f32> = Vec::new();
    let mut sentence: Option<Vec<f32>> = None;
    // Samples of the open sentence at the last read, and what it said.
    let mut read_at = 0;
    let mut shown = String::new();

    while let Some(block) = audio.recv().await {
        waiting.extend(block);
        // Sound that arrived during the last read belongs in the next one, not
        // in one read each.
        while let Ok(more) = audio.try_recv() {
            waiting.extend(more);
        }
        let whole = waiting.len() / PIECE * PIECE;
        let pieces: Vec<f32> = waiting.drain(..whole).collect();
        for piece in pieces.chunks_exact(PIECE) {
            for event in gate.push(piece.to_vec()) {
                match event {
                    GateEvent::Start(sound) => {
                        sentence = Some(sound);
                        read_at = 0;
                        shown.clear();
                    }
                    GateEvent::Sound(sound) => {
                        if let Some(open) = &mut sentence {
                            open.extend(sound);
                        }
                    }
                    GateEvent::End => {
                        if let Some(whole) = sentence.take() {
                            tell(Update::Commit(program.read(&whole).await?));
                        }
                    }
                    GateEvent::Drop => {
                        sentence = None;
                        tell(Update::Revise(String::new()));
                    }
                }
            }
        }
        if let Some(open) = &sentence {
            if open.len() - read_at >= NEW_SOUND {
                read_at = open.len();
                let text = program.read(open).await?;
                gate.heard(&text);
                if text != shown {
                    shown.clone_from(&text);
                    tell(Update::Revise(text));
                }
            }
        }
    }

    if let Some(mut open) = sentence {
        open.extend(waiting);
        tell(Update::Commit(program.read(&open).await?));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, BufReader};
    use tokio::sync::mpsc::unbounded_channel;

    /// A stand-in program that answers each recording with its length.
    async fn pretend(mut input: impl AsyncReadExt + Unpin, mut output: impl AsyncWrite + Unpin) {
        output.write_all(b"{\"ready\":true}\n").await.unwrap();
        loop {
            let Ok(id) = input.read_u32_le().await else { return };
            let count = input.read_u32_le().await.unwrap();
            let mut sound = vec![0u8; count as usize * 4];
            input.read_exact(&mut sound).await.unwrap();
            let line = format!("{{\"id\":{id},\"ms\":1,\"text\":\"heard {count}.\"}}\n");
            output.write_all(line.as_bytes()).await.unwrap();
        }
    }

    fn voice(samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|at| 0.1 * (2.0 * std::f32::consts::PI * 400.0 * at as f32 / RATE as f32).sin())
            .collect()
    }

    async fn run(blocks: Vec<Vec<f32>>) -> Vec<Update> {
        let (to_program, program_in) = tokio::io::duplex(1 << 16);
        let (program_out, from_program) = tokio::io::duplex(1 << 16);
        tokio::spawn(pretend(program_in, program_out));
        let (send, audio) = unbounded_channel();
        for block in blocks {
            send.send(block).unwrap();
        }
        drop(send);
        let mut updates = Vec::new();
        listen(to_program, BufReader::new(from_program), audio, |update| updates.push(update))
            .await
            .unwrap();
        updates
    }

    #[tokio::test]
    async fn stopping_mid_sentence_commits_every_sample() {
        // 10,000 is not a whole number of pieces: the rest must not be lost.
        let updates = run(vec![voice(10_000)]).await;
        assert_eq!(updates.first(), Some(&Update::Ready));
        assert_eq!(updates.last(), Some(&Update::Commit("heard 10000.".into())));
    }

    #[tokio::test]
    async fn a_pause_finishes_one_sentence_and_the_next_starts_fresh() {
        let quiet = || vec![0.0; 2 * RATE];
        let updates = run(vec![voice(RATE), quiet(), voice(RATE), quiet()]).await;
        let commits = updates.iter().filter(|update| matches!(update, Update::Commit(_))).count();
        assert_eq!(commits, 2, "{updates:?}");
    }

    #[tokio::test]
    async fn silence_types_nothing() {
        assert_eq!(run(vec![vec![0.0; 5 * RATE]]).await, vec![Update::Ready]);
    }

    #[tokio::test]
    async fn the_programs_own_reason_reaches_the_user() {
        let output = BufReader::new(&b"{\"error\":\"this speech model needs a newer speech engine\"}\n"[..]);
        let error = wait_until_ready(output).await.unwrap_err();
        assert!(error.contains("needs a newer speech engine"), "{error}");
        assert!(wait_until_ready(BufReader::new(&b""[..])).await.is_err());
    }

    /// Real program, real recording. Needs `AURORA_SPEECH_PROGRAM`,
    /// `AURORA_SPEECH_MODEL` and `AURORA_SPEECH_WAV` (16 kHz mono f32 samples
    /// after a 44-byte or longer header are not parsed here: pass raw f32).
    #[tokio::test]
    #[ignore = "needs the built program and a model file"]
    async fn a_real_recording_becomes_text() {
        let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
        let mut child = tokio::process::Command::new(env("AURORA_SPEECH_PROGRAM"))
            .args([env("AURORA_SPEECH_MODEL"), "en".into(), "6".into()])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let sound: Vec<f32> = std::fs::read(env("AURORA_SPEECH_WAV"))
            .unwrap()
            .chunks_exact(4)
            .map(|part| f32::from_le_bytes(part.try_into().unwrap()))
            .collect();
        let (send, audio) = unbounded_channel();
        // The composer's blocks at the speed of real speech.
        tokio::spawn(async move {
            for block in sound.chunks(1365) {
                if send.send(block.to_vec()).is_err() {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(85)).await;
            }
        });
        let started = std::time::Instant::now();
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        listen(input, BufReader::new(output), audio, |update| {
            println!("{:6} ms  {update:?}", started.elapsed().as_millis());
        })
        .await
        .unwrap();
        assert!(child.wait().await.unwrap().success());
    }
}

//! quantum-speech <model.tzf> <language> [threads]
//!
//! Reads recordings from standard input and answers one JSON line for each, in
//! order. It ends when its input closes, so it never outlives the client.
//!
//!   in:  u32 id, u32 sample count, that many f32 samples (16 kHz, one channel, little endian)
//!   out: {"ready":true}            once, when the model is loaded
//!        {"id":7,"ms":31,"text":"..."}
//!        {"error":"..."}           then it ends

#[cfg(all(target_arch = "x86_64", not(all(target_feature = "avx2", target_feature = "fma"))))]
compile_error!("Build with `pnpm speech:build`: without its processor flags the engine is ten times slower.");

mod features;
mod linear;
mod math;
mod model_file;
mod reader;
mod writer;
mod zipformer;

use reader::Reader;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::time::Instant;

/// One read uses hundreds of large buffers. Windows' own allocator returns each to the system
/// and pays to get it back; this one keeps them.
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Ten minutes. A larger count means the two sides lost step.
const MOST_SAMPLES: usize = 600 * features::RATE;

fn main() {
    if let Err(error) = run() {
        say(&format!("{{\"error\":{}}}", quoted(&error)));
        std::process::exit(1);
    }
}

fn run() -> model_file::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [model, language, rest @ ..] = &arguments[..] else {
        return Err("usage: quantum-speech <model.tzf> <language> [threads]".into());
    };
    math::use_threads(rest.first().and_then(|count| count.parse().ok()).unwrap_or(4))?;
    let reader = Reader::open(Path::new(model), language)?;
    // The first read sets up memory and threads; better now than on the first word.
    reader.read(&vec![0.0; features::RATE]);
    say("{\"ready\":true}");

    let mut input = std::io::stdin().lock();
    while let Some((id, sound)) = next(&mut input)? {
        let started = Instant::now();
        let text = reader.read(&sound);
        say(&format!("{{\"id\":{id},\"ms\":{},\"text\":{}}}", started.elapsed().as_millis(), quoted(&text)));
    }
    Ok(())
}

/// The next recording, or none when the client closed the input.
fn next(input: &mut impl Read) -> model_file::Result<Option<(u32, Vec<f32>)>> {
    let mut head = [0u8; 8];
    match input.read_exact(&mut head) {
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        result => result.map_err(|error| error.to_string())?,
    }
    let [id, count] = [0, 4].map(|at| u32::from_le_bytes(head[at..at + 4].try_into().unwrap()));
    if count as usize > MOST_SAMPLES {
        return Err(format!("a recording of {count} samples is too long"));
    }
    let mut bytes = vec![0u8; count as usize * 4];
    input.read_exact(&mut bytes).map_err(|error| error.to_string())?;
    Ok(Some((id, bytes.chunks_exact(4).map(|part| f32::from_le_bytes(part.try_into().unwrap())).collect())))
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    // The client is gone when this fails; the closed input ends the program next.
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' | '\\' => out.extend(['\\', letter]),
            letter if letter < ' ' => out.push_str(&format!("\\u{:04x}", letter as u32)),
            letter => out.push(letter),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recordings_are_read_one_after_another() {
        let mut bytes = Vec::new();
        for id in [7u32, 8] {
            bytes.extend(id.to_le_bytes());
            bytes.extend(2u32.to_le_bytes());
            bytes.extend([0.5f32, -0.5].iter().flat_map(|value| value.to_le_bytes()));
        }
        let mut input = &bytes[..];
        assert_eq!(next(&mut input).unwrap(), Some((7, vec![0.5, -0.5])));
        assert_eq!(next(&mut input).unwrap(), Some((8, vec![0.5, -0.5])));
        assert_eq!(next(&mut input).unwrap(), None);
    }

    #[test]
    fn text_is_safe_inside_json() {
        assert_eq!(quoted("say \"हाँ\"\n"), "\"say \\\"हाँ\\\"\\u000a\"");
    }
}

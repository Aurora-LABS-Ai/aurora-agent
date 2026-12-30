//! One loaded model and language: sound in, text out.

use crate::features::{Features, RATE};
use crate::model_file::{ModelFile, Result};
use crate::writer::Writer;
use crate::zipformer::Zipformer;
use std::path::Path;

/// Shorter sound holds no word.
const SHORTEST: usize = RATE / 5;
/// Longer recordings are cut at a pause: the time needed grows faster than the length.
const LONGEST: usize = 20 * RATE;
const CUT_AFTER: usize = 12 * RATE;
/// A pause is looked for in pieces of this size.
const PAUSE: usize = RATE / 10;
/// Silence after the last word. The model writes a word only once it has heard what follows, so
/// without this a short phrase loses its end.
const AFTER: usize = RATE * 8 / 10;

pub struct Reader {
    features: Features,
    encoder: Zipformer,
    writer: Writer,
    language: usize,
    language_row: Vec<f32>,
}

impl Reader {
    pub fn open(path: &Path, language: &str) -> Result<Reader> {
        let mut file = ModelFile::open(path)?;
        if file.texts.get("arch").is_some_and(|name| name != "zipformer") {
            return Err("this speech model needs a newer speech engine".into());
        }
        let encoder = Zipformer::load(&mut file)?;
        let writer = Writer::load(&mut file, encoder.outputs)?;
        let at = writer.language(language).ok_or_else(|| format!("this speech model does not know the language {language}"))?;
        let size = encoder.language_size();
        let rows = file.tensor("lang_embed.weight")?.values;
        let language_row = rows.get(at * size..(at + 1) * size).ok_or("the speech model's language table is too short")?.to_vec();
        Ok(Reader { features: Features::new(), encoder, writer, language: at, language_row })
    }

    pub fn read(&self, sound: &[f32]) -> String {
        let parts = cut(sound).into_iter().filter(|part| part.len() >= SHORTEST).map(|part| self.read_part(part));
        parts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ")
    }

    fn read_part(&self, sound: &[f32]) -> String {
        let mut sound = sound.to_vec();
        sound.resize(sound.len() + AFTER, 0.0);
        let heard = self.encoder.encode(&self.features.of(&sound), &self.language_row);
        self.writer.write(&heard, self.language)
    }
}

/// Parts of at most `LONGEST`, cut at the quietest moment after `CUT_AFTER`.
fn cut(mut sound: &[f32]) -> Vec<&[f32]> {
    let mut parts = Vec::new();
    while sound.len() > LONGEST {
        let energy = |part: &[f32]| part.iter().map(|value| value * value).sum::<f32>();
        let candidates = sound[CUT_AFTER..LONGEST].chunks_exact(PAUSE).map(energy).enumerate();
        let quietest = candidates.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |(at, _)| at);
        let (part, rest) = sound.split_at(CUT_AFTER + quietest * PAUSE + PAUSE / 2);
        parts.push(part);
        sound = rest;
    }
    parts.push(sound);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_sound_is_cut_in_its_pause_and_nothing_is_lost() {
        let mut sound = vec![0.1; 25 * RATE];
        sound[15 * RATE..15 * RATE + 2 * PAUSE].fill(0.0);
        let parts = cut(&sound);
        assert_eq!(parts.len(), 2);
        assert!((15 * RATE..15 * RATE + 2 * PAUSE).contains(&parts[0].len()));
        assert_eq!(parts.iter().map(|part| part.len()).sum::<usize>(), sound.len());
        assert_eq!(cut(&sound[..5 * RATE]).len(), 1);
    }
}

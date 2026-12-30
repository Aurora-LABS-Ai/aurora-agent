//! Writes the text. Moving through the encoder's rows, it picks the next word
//! piece from what was heard and what is already written, and how many rows to
//! jump (a transducer with durations).

use crate::linear::Linear;
use crate::math::{add, sigmoid, tanh};
use crate::model_file::{ModelFile, Result};
use std::collections::HashSet;

/// Nothing to write here, move on.
const BLANK: usize = 0;
/// Marks the end of what someone says; not text.
const END_OF_SPEECH: usize = 12;
/// Pieces written without moving on, before the writer must take a step.
const MOST_WITHOUT_MOVING: usize = 5;
/// The pieces before the current one that its own small filter looks at, in groups of channels.
const GROUP: usize = 4;

pub struct Writer {
    pieces: Vec<String>,
    languages: Vec<Language>,
    embedding: Vec<f32>,
    recent: Vec<f32>,
    context: usize,
    size: usize,
    memory: Memory,
    hear: Linear,
    recall: Linear,
    jump: Linear,
}

struct Language {
    code: String,
    /// The pieces this language may write, and the scores for just those.
    allowed: Vec<usize>,
    score: Linear,
    /// Added to the writer's own state, so every choice knows the language. Empty in older models.
    hint: Vec<f32>,
}

/// An LSTM over everything written so far.
struct Memory {
    enter: Linear,
    carry: Linear,
    leave: Linear,
    share: f32,
}

#[derive(Clone)]
struct State {
    written: Vec<usize>,
    hidden: Vec<f32>,
    cell: Vec<f32>,
    recalled: Vec<f32>,
}

/// Texts followed at the same time.
const DRAFTS: usize = 4;
/// A draft this much less likely than the best (as a logarithm) never catches up.
const TOO_FAR_BEHIND: f32 = 5.0;
/// Jumps considered after each written piece.
const JUMPS: usize = 2;

struct Draft {
    state: State,
    /// The last piece is written but not remembered yet. Most drafts are dropped before they
    /// are read again, so remembering waits until it is needed.
    fresh: bool,
    /// The row this draft reads next.
    at: usize,
    /// Pieces written in a row without moving.
    still: usize,
    score: f32,
}

struct Step {
    from: usize,
    piece: usize,
    jump: usize,
    still: usize,
    score: f32,
}

fn best_steps(mut steps: Vec<Step>) -> Vec<Step> {
    steps.sort_by(|a, b| b.score.total_cmp(&a.score));
    steps.truncate(DRAFTS);
    steps
}

/// The same text at the same place, reached two ways, is one draft with both chances added.
fn merged(drafts: Vec<Draft>) -> Vec<Draft> {
    let mut out: Vec<Draft> = Vec::new();
    for draft in drafts {
        match out.iter_mut().find(|other| other.at == draft.at && other.state.written == draft.state.written) {
            Some(same) => {
                let (high, low) = (same.score.max(draft.score), same.score.min(draft.score));
                same.score = high + (low - high).exp().ln_1p();
            }
            None => out.push(draft),
        }
    }
    out
}

/// Scores as logarithms of shares that add up to one.
fn log_shares(mut scores: Vec<f32>) -> Vec<f32> {
    let high = scores.iter().copied().fold(f32::MIN, f32::max);
    let total = high + scores.iter().map(|score| crate::math::exp(score - high)).sum::<f32>().ln();
    scores.iter_mut().for_each(|score| *score -= total);
    scores
}

/// Where the largest values are, best first.
fn top(values: &[f32], count: usize) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::with_capacity(count + 1);
    for (at, value) in values.iter().enumerate() {
        if out.len() == count && *value <= values[out[count - 1]] {
            continue;
        }
        let place = out.partition_point(|&other| values[other] >= *value);
        out.insert(place, at);
        out.truncate(count);
    }
    out
}

impl Writer {
    pub fn load(file: &mut ModelFile, heard: usize) -> Result<Writer> {
        let embedding = file.tensor("decoder.embedding.weight")?;
        let (vocabulary, size) = match embedding.dims[..] {
            [vocabulary, size] if size > 0 && size % GROUP == 0 => (vocabulary, size),
            _ => return Err("the speech model's word table has the wrong shape".into()),
        };
        let context = file.number("context")?;
        let hear = Linear::load(file, "joiner.encoder_proj", heard)?;
        let scores = file.values("joiner.output_linear.weight", vocabulary * hear.outputs)?;
        let score_bias = file.values("joiner.output_linear.bias", vocabulary)?;
        let hints = if file.has("lang_dec.weight") { file.tensor("lang_dec.weight")?.values } else { Vec::new() };

        // Pieces come in blocks: shared ones, then one block per language. The first block also
        // serves the others, for the English words inside them.
        let (shared, block) = (file.number("shared")?, file.number("lang_size")?);
        let count = file.number("n_langs")?;
        let own_letters: Vec<HashSet<char>> =
            (0..count).map(|at| file.texts.get(&format!("lang.{at}.own")).map(|own| own.chars().collect()).unwrap_or_default()).collect();
        let serves_all = file.numbers.get("first_block_all").is_none_or(|&value| value != 0);
        let languages = (0..count)
            .map(|at| {
                let foreign = |letter: char| !own_letters[at].contains(&letter) && own_letters.iter().any(|own| own.contains(&letter));
                let first = if serves_all || at == 0 { shared + block } else { shared };
                let own = shared + at * block..if at == 0 { 0 } else { shared + (at + 1) * block };
                let allowed: Vec<usize> = (0..first)
                    .chain(own)
                    .filter(|&piece| piece < vocabulary && file.pieces.get(piece).is_none_or(|text| !text.chars().any(foreign)))
                    .collect();
                let rows: Vec<f32> = allowed.iter().flat_map(|&piece| scores[piece * hear.outputs..(piece + 1) * hear.outputs].iter().copied()).collect();
                let bias = allowed.iter().map(|&piece| score_bias[piece]).collect();
                Ok(Language {
                    code: file.texts.get(&format!("lang.{at}")).cloned().ok_or("the speech model does not name its languages")?,
                    score: Linear::new(&rows,Some(bias), hear.outputs),
                    allowed,
                    hint: hints.get(at * size..(at + 1) * size).map(<[f32]>::to_vec).unwrap_or_default(),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Writer {
            languages,
            pieces: std::mem::take(&mut file.pieces),
            embedding: embedding.values,
            recent: file.values("decoder.conv.weight", size * GROUP * context)?,
            context,
            size,
            memory: Memory::load(file, size)?,
            hear,
            recall: Linear::load(file, "joiner.decoder_proj", size)?,
            jump: Linear::load(file, "joiner.duration_linear", scores.len() / vocabulary)?,
        })
    }

    pub fn language(&self, code: &str) -> Option<usize> {
        self.languages.iter().position(|language| language.code.eq_ignore_ascii_case(code))
    }

    /// Follows the few most likely texts side by side and returns the best. A word that
    /// sounds right on its own often turns out wrong once the next ones are heard.
    pub fn write(&self, heard: &[f32], language: usize) -> String {
        let language = &self.languages[language];
        let heard = self.hear.apply(heard);
        let rows: Vec<&[f32]> = heard.chunks_exact(self.hear.outputs).collect();
        let mut waiting = vec![Draft { state: self.begin(language), fresh: false, at: 0, still: 0, score: 0.0 }];
        let mut finished: Vec<Draft> = Vec::new();
        // Drafts jump ahead by different amounts; the ones furthest behind are always next.
        while let Some(at) = waiting.iter().map(|draft| draft.at).min() {
            let (mut now, later): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|draft| draft.at == at);
            for draft in now.iter_mut().filter(|draft| draft.fresh) {
                self.remember(&mut draft.state, language);
                draft.fresh = false;
            }
            let steps = self.steps(&now, rows[at], language);
            let mut next = later;
            for step in best_steps(steps) {
                let mut state = now[step.from].state.clone();
                let fresh = step.piece != BLANK;
                if fresh {
                    state.written.push(step.piece);
                }
                next.push(Draft { state, fresh, at: at + step.jump, still: step.still, score: step.score });
            }
            next = merged(next);
            next.sort_by(|a, b| b.score.total_cmp(&a.score));
            next.truncate(DRAFTS);
            // Usually one text is far ahead, and following the others is wasted time.
            let hopeless = next.first().map_or(0.0, |best| best.score - TOO_FAR_BEHIND);
            next.retain(|draft| draft.score > hopeless);
            (finished, waiting) = {
                let (mut done, open): (Vec<_>, Vec<_>) = next.into_iter().partition(|draft| draft.at >= rows.len());
                done.append(&mut finished);
                (done, open)
            };
        }
        let best = finished.iter().max_by(|a, b| a.score.total_cmp(&b.score));
        best.map(|draft| self.text(&draft.state.written[self.context..])).unwrap_or_default()
    }

    /// The likeliest ways to go on from each draft.
    fn steps(&self, drafts: &[Draft], heard: &[f32], language: &Language) -> Vec<Step> {
        let mix = |draft: &Draft| heard.iter().zip(&draft.state.recalled).map(|(heard, recalled)| tanh(heard + recalled)).collect::<Vec<_>>();
        let mixed: Vec<f32> = drafts.iter().flat_map(mix).collect();
        let (pieces, jumps) = (language.score.apply(&mixed), self.jump.apply(&mixed));
        let scored = pieces.chunks_exact(language.score.outputs).zip(jumps.chunks_exact(self.jump.outputs));
        let mut out = Vec::new();
        for ((from, draft), (pieces, jumps)) in drafts.iter().enumerate().zip(scored) {
            let pieces = log_shares(pieces.to_vec());
            let any = log_shares(jumps.to_vec());
            // Writing nothing always moves on, by the likeliest jump: other jumps lead to the same text.
            let moving = log_shares(jumps[1..].to_vec());
            let onward = top(&moving, 1)[0];
            for choice in top(&pieces, DRAFTS) {
                let piece = language.allowed[choice];
                let score = draft.score + pieces[choice];
                if piece == BLANK {
                    out.push(Step { from, piece, jump: onward + 1, still: 0, score: score + moving[onward] });
                    continue;
                }
                for jump in top(&any, JUMPS) {
                    let score = score + any[jump];
                    let still = if jump == 0 { draft.still + 1 } else { 0 };
                    let (jump, still) = if still == MOST_WITHOUT_MOVING { (1, 0) } else { (jump, still) };
                    out.push(Step { from, piece, jump, still, score });
                }
            }
        }
        out
    }

    /// The state before the first word: only blanks were written.
    fn begin(&self, language: &Language) -> State {
        let hidden = vec![0.0; self.memory.leave.inputs];
        let mut state = State { written: vec![BLANK; self.context], cell: hidden.clone(), hidden, recalled: Vec::new() };
        self.remember(&mut state, language);
        state
    }

    /// Takes the last written piece into the memory, and works out what it leads to.
    fn remember(&self, state: &mut State, language: &Language) {
        self.memory.step(self.embedded(state.written[state.written.len() - 1]), state);
        let mut recalled = self.recent_pieces(&state.written[state.written.len() - self.context..]);
        let memory = self.memory.leave.apply(&state.hidden);
        recalled.iter_mut().zip(memory).for_each(|(value, memory)| *value += self.memory.share * memory);
        add(&mut recalled, &language.hint);
        state.recalled = self.recall.apply(&recalled);
    }

    fn embedded(&self, piece: usize) -> &[f32] {
        &self.embedding[piece * self.size..(piece + 1) * self.size]
    }

    /// A filter over the last few pieces, each channel seeing only its own group.
    fn recent_pieces(&self, pieces: &[usize]) -> Vec<f32> {
        let mut out = vec![0.0; self.size];
        for (channel, out) in out.iter_mut().enumerate() {
            let group = channel / GROUP * GROUP;
            for (at, &piece) in pieces.iter().enumerate() {
                let inputs = &self.embedded(piece)[group..group + GROUP];
                for (input, value) in inputs.iter().enumerate() {
                    *out += self.recent[(channel * GROUP + input) * self.context + at] * value;
                }
            }
            *out = out.max(0.0);
        }
        out
    }

    /// "▁" begins a word.
    fn text(&self, written: &[usize]) -> String {
        let pieces = written.iter().filter(|&&piece| piece != END_OF_SPEECH).filter_map(|&piece| self.pieces.get(piece));
        pieces.map(String::as_str).collect::<String>().replace('▁', " ").replace(['«', '»'], "\"").split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

impl Memory {
    fn load(file: &mut ModelFile, size: usize) -> Result<Memory> {
        let mut bias = file.tensor("decoder.lstm.bias_ih_l0")?.values;
        let hidden = bias.len() / 4;
        add(&mut bias, &file.values("decoder.lstm.bias_hh_l0", 4 * hidden)?);
        Ok(Memory {
            enter: Linear::new(&file.values("decoder.lstm.weight_ih_l0", 4 * hidden * size)?, Some(bias), size),
            carry: Linear::new(&file.values("decoder.lstm.weight_hh_l0", 4 * hidden * hidden)?, None, hidden),
            leave: Linear::new(&file.values("decoder.lstm_proj.weight", size * hidden)?, None, hidden),
            share: file.values("decoder.lstm_gate_m.g", 1)?[0],
        })
    }

    fn step(&self, input: &[f32], state: &mut State) {
        let mut gates = self.enter.apply(input);
        add(&mut gates, &self.carry.apply(&state.hidden));
        let size = state.hidden.len();
        for at in 0..size {
            let gate = |which: usize| gates[which * size + at];
            state.cell[at] = sigmoid(gate(1)) * state.cell[at] + sigmoid(gate(0)) * tanh(gate(2));
            state.hidden[at] = sigmoid(gate(3)) * tanh(state.cell[at]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_values_come_best_first() {
        assert_eq!(top(&[0.1, 0.9, 0.3, 0.9, 0.5], 3), [1, 3, 4]);
        assert_eq!(top(&[0.2], 3), [0]);
    }

    #[test]
    fn two_ways_to_the_same_text_count_together() {
        let draft = |piece, score: f32| Draft {
            state: State { written: vec![piece], hidden: vec![], cell: vec![], recalled: vec![] },
            fresh: false,
            at: 1,
            still: 0,
            score: score.ln(),
        };
        let out = merged(vec![draft(5, 0.25), draft(6, 0.4), draft(5, 0.25)]);
        assert_eq!(out.len(), 2);
        assert!((out[0].score.exp() - 0.5).abs() < 1e-6);
    }
}

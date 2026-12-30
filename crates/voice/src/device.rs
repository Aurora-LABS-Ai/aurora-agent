//! The real microphone and speaker (cpal), behind traits so everything above
//! them can be tested with none.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample as _, SampleFormat, SizedSample};

use crate::audio;

pub trait Microphone {
    /// Start recording. `heard` gets 16 kHz mono blocks and the meter's value,
    /// on the audio thread. The recording ends when what is returned is dropped.
    fn open(&self, heard: Box<dyn FnMut(Vec<f32>, f32) + Send>) -> Result<Box<dyn Recording>, String>;
}

/// An open microphone.
pub trait Recording {}

pub trait Speaker {
    /// Play 24 kHz mono after everything already queued and `gap` seconds of quiet.
    fn play(&mut self, sound: Vec<f32>, gap: f32) -> Result<(), String>;
    /// Seconds still to be heard.
    fn ahead(&self) -> f32;
    /// Silence, now.
    fn stop(&mut self);
}

pub struct CpalMicrophone;

struct Open(#[allow(dead_code)] cpal::Stream);
impl Recording for Open {}

fn blocked(error: impl std::fmt::Display) -> String {
    format!("Microphone access failed: {error}")
}

fn input<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut heard: Box<dyn FnMut(Vec<f32>, f32) + Send>,
) -> Result<cpal::Stream, String>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let rate = config.sample_rate;
    let mut level = 0.0;
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let samples: Vec<f32> = data.iter().map(|s| f32::from_sample(*s)).collect();
                let mono = audio::to_mono(&samples, channels);
                level = audio::level(level, &mono);
                heard(audio::resample(&mono, rate, audio::HEARD_RATE), level);
            },
            |error| eprintln!("voice: the microphone stopped: {error}"),
            None,
        )
        .map_err(blocked)
}

impl Microphone for CpalMicrophone {
    fn open(&self, heard: Box<dyn FnMut(Vec<f32>, f32) + Send>) -> Result<Box<dyn Recording>, String> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or("No microphone was found.")?;
        let supported = device.default_input_config().map_err(blocked)?;
        let format = supported.sample_format();
        let config = supported.config();
        let stream = match format {
            SampleFormat::F32 => input::<f32>(&device, config, heard),
            SampleFormat::I16 => input::<i16>(&device, config, heard),
            SampleFormat::U16 => input::<u16>(&device, config, heard),
            SampleFormat::I32 => input::<i32>(&device, config, heard),
            other => Err(format!("This microphone records in a form Aurora cannot read ({other}).")),
        }?;
        stream.play().map_err(blocked)?;
        Ok(Box::new(Open(stream)))
    }
}

/// Samples waiting to be heard, at the device's rate.
type Queue = Arc<Mutex<VecDeque<f32>>>;

fn queue(queue: &Queue) -> std::sync::MutexGuard<'_, VecDeque<f32>> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Add a sentence behind what waits: the gap first, or a moment's lead when
/// nothing does.
fn add(waiting: &mut VecDeque<f32>, sound: &[f32], gap: f32, rate: u32) {
    let quiet = if waiting.is_empty() { 0.02 } else { gap };
    waiting.extend(std::iter::repeat_n(0.0, (quiet * rate as f32) as usize));
    waiting.extend(audio::resample(sound, audio::SPOKEN_RATE, rate));
}

/// Fill one buffer of the device from what waits, silence after it.
fn fill<T: SizedSample + FromSample<f32>>(out: &mut [T], channels: usize, waiting: &mut VecDeque<f32>) {
    for frame in out.chunks_mut(channels.max(1)) {
        let value = T::from_sample(waiting.pop_front().unwrap_or(0.0));
        frame.fill(value);
    }
}

fn output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    waiting: Queue,
) -> Result<cpal::Stream, String> {
    let channels = usize::from(config.channels);
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| fill(out, channels, &mut queue(&waiting)),
            |error| eprintln!("voice: the speaker stopped: {error}"),
            None,
        )
        .map_err(|error| format!("The sound could not be played: {error}"))
}

/// Opened at the first sentence, and kept.
#[derive(Default)]
pub struct CpalSpeaker {
    waiting: Queue,
    open: Option<(cpal::Stream, u32)>,
}

impl CpalSpeaker {
    fn start(&self) -> Result<(cpal::Stream, u32), String> {
        let failed = |error: cpal::Error| format!("The sound could not be played: {error}");
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("No speaker was found.")?;
        let supported = device.default_output_config().map_err(failed)?;
        let format = supported.sample_format();
        let config = supported.config();
        let rate = config.sample_rate;
        let waiting = self.waiting.clone();
        let stream = match format {
            SampleFormat::F32 => output::<f32>(&device, config, waiting),
            SampleFormat::I16 => output::<i16>(&device, config, waiting),
            SampleFormat::U16 => output::<u16>(&device, config, waiting),
            SampleFormat::I32 => output::<i32>(&device, config, waiting),
            other => Err(format!("This speaker takes a form Aurora cannot write ({other}).")),
        }?;
        stream.play().map_err(failed)?;
        Ok((stream, rate))
    }
}

impl Speaker for CpalSpeaker {
    fn play(&mut self, sound: Vec<f32>, gap: f32) -> Result<(), String> {
        if self.open.is_none() {
            self.open = Some(self.start()?);
        }
        let rate = self.open.as_ref().map_or(audio::SPOKEN_RATE, |(_, rate)| *rate);
        add(&mut queue(&self.waiting), &sound, gap, rate);
        Ok(())
    }

    fn ahead(&self) -> f32 {
        let rate = self.open.as_ref().map_or(audio::SPOKEN_RATE, |(_, rate)| *rate);
        queue(&self.waiting).len() as f32 / rate as f32
    }

    fn stop(&mut self) {
        queue(&self.waiting).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_queue_behind_each_other_with_their_gap() {
        let mut waiting = VecDeque::new();
        add(&mut waiting, &[0.5; 2_400], 0.45, 48_000);
        assert_eq!(waiting.len(), 960 + 4_800);
        add(&mut waiting, &[0.5; 2_400], 0.45, 48_000);
        assert_eq!(waiting.len(), 960 + 4_800 + 21_600 + 4_800);
    }

    #[test]
    fn a_device_buffer_gets_the_same_sample_on_every_channel_then_silence() {
        let mut waiting = VecDeque::from([0.5, -0.5]);
        let mut out = [1.0f32; 6];
        fill(&mut out, 2, &mut waiting);
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5, 0.0, 0.0]);
    }
}

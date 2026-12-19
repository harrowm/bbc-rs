//! Sound out of the host's default audio device, through `cpal`.
//!
//! The emulator produces mono samples at the device's rate (see `Sn76489::set_sample_rate`); `push` queues
//! them and the audio thread's callback takes them off the front. The queue is bounded, so if emulation
//! runs ahead of the device (or the window is dragged and stalls) the oldest sound is dropped instead of
//! the delay growing. When the queue runs dry the device is fed silence.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample, Stream};

/// The longest delay the queue may build up, in seconds.
const MAX_QUEUED_SECONDS: f32 = 0.25;

type Queue = Arc<Mutex<VecDeque<f32>>>;

pub struct AudioOutput {
    // Dropping the stream stops the sound, so it is kept for as long as the output lives.
    _stream: Stream,
    queue: Queue,
    rate: u32,
    capacity: usize,
}

/// Fill an output buffer of interleaved frames from the queue, one mono sample per frame.
fn fill<T: SizedSample + FromSample<f32>>(out: &mut [T], channels: usize, queue: &Queue) {
    let mut queue = queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for frame in out.chunks_mut(channels) {
        let sample = T::from_sample(queue.pop_front().unwrap_or(0.0));
        frame.fill(sample);
    }
}

fn open<T: SizedSample + FromSample<f32> + Send + 'static>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    queue: Queue,
) -> Result<Stream, String> {
    let channels = usize::from(config.channels.max(1));
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _| fill(out, channels, &queue),
            |e| eprintln!("audio: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

impl AudioOutput {
    /// Open the default output device and start it playing.
    pub fn new() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no audio output device")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let rate = supported.sample_rate();
        let format = supported.sample_format();
        let config = supported.config();
        let queue: Queue = Arc::new(Mutex::new(VecDeque::new()));
        let stream = match format {
            cpal::SampleFormat::F32 => open::<f32>(&device, config, queue.clone()),
            cpal::SampleFormat::F64 => open::<f64>(&device, config, queue.clone()),
            cpal::SampleFormat::I16 => open::<i16>(&device, config, queue.clone()),
            cpal::SampleFormat::I32 => open::<i32>(&device, config, queue.clone()),
            cpal::SampleFormat::U16 => open::<u16>(&device, config, queue.clone()),
            cpal::SampleFormat::U8 => open::<u8>(&device, config, queue.clone()),
            other => Err(format!("unsupported audio sample format {other:?}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(AudioOutput {
            _stream: stream,
            queue,
            rate,
            capacity: (rate as f32 * MAX_QUEUED_SECONDS) as usize,
        })
    }

    /// The device's sample rate, which the sound chip must be told to produce.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Queue samples for playing (in the range -1 to 1).
    pub fn push(&self, samples: &[f32]) {
        let mut queue = self
            .queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.extend(samples.iter().copied());
        let excess = queue.len().saturating_sub(self.capacity);
        queue.drain(..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue_of(samples: &[f32]) -> Queue {
        Arc::new(Mutex::new(samples.iter().copied().collect()))
    }

    #[test]
    fn mono_samples_are_copied_to_every_channel_of_a_frame() {
        let q = queue_of(&[0.5, -0.25]);
        let mut out = [0.0f32; 6];
        fill(&mut out, 3, &q);
        assert_eq!(out, [0.5, 0.5, 0.5, -0.25, -0.25, -0.25]);
    }

    #[test]
    fn an_empty_queue_plays_silence() {
        let q = queue_of(&[1.0]);
        let mut out = [9.0f32; 4];
        fill(&mut out, 2, &q);
        assert_eq!(out, [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn samples_convert_to_the_device_format() {
        let q = queue_of(&[1.0, -1.0, 0.0]);
        let mut out = [0i16; 3];
        fill(&mut out, 1, &q);
        assert_eq!(out[0], i16::MAX);
        assert_eq!(out[2], 0);
        assert!(out[1] <= -i16::MAX);
    }
}

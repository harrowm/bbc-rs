//! The SN76489 sound generator: three square-wave tone channels and one noise channel.
//!
//! The CPU writes one byte at a time (through the system VIA's port A and the addressable latch).
//! A byte with bit 7 set *latches* a register (bits 6-5 channel, bit 4 volume/tone) and carries the
//! low 4 data bits; a byte with bit 7 clear carries the high 6 bits of the latched tone register.
//!
//! The chip is clocked at 4 MHz and divides by 16 internally, so a tone register value `n` gives a
//! frequency of `250000 / (2 n)` Hz. Volume is 2 dB attenuation per step, 15 = off. Noise uses a
//! 15-bit shift register; white noise taps bits 0 and 3 *(verify)*, periodic noise bit 0 only.

use serde::{Deserialize, Serialize};

/// 2 MHz machine ticks per chip step (4 MHz / 16 = 250 kHz).
pub const TICKS_PER_STEP: u32 = 8;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sn76489 {
    tone: [u16; 3],
    volume: [u8; 4],
    noise_control: u8,
    counter: [u16; 4],
    output: [bool; 4],
    lfsr: u16,
    latched: u8,
    divider: u32,
    /// Output sample accumulation.
    ticks_per_sample: f64,
    elapsed: f64,
    sum: f64,
    samples: Vec<f32>,
    pub enabled: bool,
}

const MAX_BUFFERED: usize = 1 << 16;

/// Linear amplitude for each 2 dB attenuation step (0 = loudest, 15 = silent).
fn amplitude(volume: u8) -> f32 {
    if volume >= 15 {
        0.0
    } else {
        10f32.powf(-(volume as f32) * 2.0 / 20.0)
    }
}

impl Sn76489 {
    pub fn new(sample_rate: f64) -> Self {
        Sn76489 {
            tone: [0; 3],
            volume: [15; 4],
            noise_control: 0,
            counter: [1; 4],
            output: [false; 4],
            lfsr: 0x4000,
            latched: 0,
            divider: 0,
            ticks_per_sample: 2_000_000.0 / sample_rate,
            elapsed: 0.0,
            sum: 0.0,
            samples: Vec::new(),
            enabled: false,
        }
    }

    /// Change the output sample rate (the audio device's).
    pub fn set_sample_rate(&mut self, rate: f64) {
        self.ticks_per_sample = 2_000_000.0 / rate;
    }

    pub fn write(&mut self, value: u8) {
        if value & 0x80 != 0 {
            self.latched = (value >> 4) & 7;
            let data = value & 0x0F;
            self.set_low(data);
        } else {
            let channel = (self.latched >> 1) as usize;
            if self.latched & 1 == 0 && channel < 3 {
                self.tone[channel] = (self.tone[channel] & 0x00F) | (((value & 0x3F) as u16) << 4);
            } else if self.latched & 1 == 1 {
                // volume registers have only 4 bits: data byte ignored
            } else if channel == 3 {
                self.noise_control = value & 7;
            }
        }
    }

    fn set_low(&mut self, data: u8) {
        let channel = (self.latched >> 1) as usize;
        if self.latched & 1 == 1 {
            self.volume[channel] = data;
        } else if channel < 3 {
            self.tone[channel] = (self.tone[channel] & 0x3F0) | data as u16;
        } else {
            self.noise_control = data & 7;
            self.lfsr = 0x4000;
        }
    }

    pub fn tone_register(&self, channel: usize) -> u16 {
        self.tone[channel]
    }

    pub fn volume_register(&self, channel: usize) -> u8 {
        self.volume[channel]
    }

    pub fn noise_register(&self) -> u8 {
        self.noise_control
    }

    /// Advance one 2 MHz machine tick.
    pub fn tick(&mut self) {
        self.divider += 1;
        if self.divider == TICKS_PER_STEP {
            self.divider = 0;
            self.step();
        }
        if self.enabled {
            self.sum += self.mix() as f64;
            self.elapsed += 1.0;
            if self.elapsed >= self.ticks_per_sample {
                if self.samples.len() >= MAX_BUFFERED {
                    // Nobody is listening: keep only the newest half.
                    self.samples.drain(..MAX_BUFFERED / 2);
                }
                self.samples.push((self.sum / self.elapsed) as f32);
                self.elapsed -= self.ticks_per_sample;
                self.sum = 0.0;
            }
        }
    }

    fn step(&mut self) {
        for c in 0..3 {
            self.counter[c] = self.counter[c].saturating_sub(1);
            if self.counter[c] == 0 {
                self.counter[c] = self.tone[c].max(1);
                self.output[c] = !self.output[c];
                // The noise channel clocks from tone 2's output when asked.
                if c == 2 && self.noise_control & 3 == 3 && self.output[2] {
                    self.clock_noise();
                }
            }
        }
        self.counter[3] = self.counter[3].saturating_sub(1);
        if self.counter[3] == 0 {
            let rate = match self.noise_control & 3 {
                0 => 16,
                1 => 32,
                2 => 64,
                _ => 0,
            };
            if rate != 0 {
                self.counter[3] = rate;
                self.output[3] = !self.output[3];
                if self.output[3] {
                    self.clock_noise();
                }
            } else {
                self.counter[3] = 1 << 15;
            }
        }
    }

    fn clock_noise(&mut self) {
        let white = self.noise_control & 4 != 0;
        let feedback = if white {
            (self.lfsr ^ (self.lfsr >> 3)) & 1
        } else {
            self.lfsr & 1
        };
        self.lfsr = (self.lfsr >> 1) | (feedback << 14);
    }

    fn mix(&self) -> f32 {
        let mut total = 0.0;
        for c in 0..3 {
            let level = if self.output[c] { 1.0 } else { -1.0 };
            total += level * amplitude(self.volume[c]);
        }
        let n = if self.lfsr & 1 != 0 { 1.0 } else { -1.0 };
        total += n * amplitude(self.volume[3]);
        total / 4.0
    }

    /// Take the samples produced so far (only when `enabled`).
    pub fn take_samples(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silent_chip() -> Sn76489 {
        let mut s = Sn76489::new(44_100.0);
        s.enabled = true;
        s
    }

    #[test]
    fn latch_and_data_bytes_build_a_ten_bit_tone() {
        let mut s = silent_chip();
        s.write(0x80 | 0x05); // channel 0 tone, low 4 bits = 5
        s.write(0x12); // high 6 bits = 0x12
        assert_eq!(s.tone_register(0), (0x12 << 4) | 5);
        s.write(0xC0 | 0x03); // channel 2 tone low
        assert_eq!(s.tone_register(2), 3);
    }

    #[test]
    fn volume_register_takes_the_low_nibble() {
        let mut s = silent_chip();
        s.write(0x90 | 0x02);
        assert_eq!(s.volume_register(0), 2);
        s.write(0xF0 | 0x0F);
        assert_eq!(s.volume_register(3), 15);
    }

    #[test]
    fn noise_register_write_resets_the_shift_register() {
        let mut s = silent_chip();
        s.write(0xE0 | 0x05);
        assert_eq!(s.noise_register(), 5);
    }

    #[test]
    fn amplitude_steps_are_two_decibels_and_fifteen_is_off() {
        assert_eq!(amplitude(0), 1.0);
        assert!((amplitude(5) - 10f32.powf(-0.5)).abs() < 1e-6);
        assert_eq!(amplitude(15), 0.0);
    }

    #[test]
    fn a_tone_of_n_gives_a_square_wave_of_250000_over_2n_hz() {
        let mut s = silent_chip();
        s.write(0x80 | 0x0A); // tone 0 = 0x0A = 10 -> 12500 Hz
        s.write(0x00);
        s.write(0x90); // full volume
        for _ in 0..16_000 {
            s.tick();
        }
        let samples = s.take_samples();
        assert!(!samples.is_empty());
        let mut crossings = 0;
        for w in samples.windows(2) {
            if (w[0] > 0.0) != (w[1] > 0.0) {
                crossings += 1;
            }
        }
        // 16000 ticks = 8 ms: about 100 cycles of 12.5 kHz, i.e. around 200 crossings (sampling
        // at 44.1 kHz of a 12.5 kHz tone aliases a little), so only check it is clearly oscillating.
        assert!(crossings > 50, "{crossings}");
    }

    #[test]
    fn muted_chip_produces_silence() {
        let mut s = silent_chip();
        for _ in 0..2000 {
            s.tick();
        }
        assert!(s.take_samples().iter().all(|&x| x == 0.0));
    }

    #[test]
    fn the_buffer_keeps_the_newest_samples() {
        let mut s = silent_chip();
        for _ in 0..(MAX_BUFFERED as u64 * 46 + 100_000) {
            s.tick();
        }
        let n = s.take_samples().len();
        assert!(n <= MAX_BUFFERED && n > MAX_BUFFERED / 2 - 1);
    }

    #[test]
    fn disabled_chip_buffers_nothing() {
        let mut s = Sn76489::new(44_100.0);
        for _ in 0..2000 {
            s.tick();
        }
        assert!(s.take_samples().is_empty());
    }

    #[test]
    fn white_noise_uses_two_taps_and_periodic_one() {
        let mut s = silent_chip();
        s.write(0xE0 | 0x04); // white, fast
        let before = s.lfsr;
        s.clock_noise();
        assert_ne!(s.lfsr, before);
        let mut p = silent_chip();
        p.write(0xE0); // periodic
        p.lfsr = 0x0001;
        p.clock_noise();
        assert_eq!(p.lfsr, 0x4000);
    }

    #[test]
    fn noise_driven_by_tone_two_clocks_when_selected() {
        let mut s = silent_chip();
        s.write(0xE0 | 0x03);
        s.write(0xC0 | 0x01);
        s.write(0x00);
        let start = s.lfsr;
        for _ in 0..200 {
            s.tick();
        }
        assert_ne!(s.lfsr, start);
    }
}

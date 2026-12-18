//! The uPD7002 analogue to digital converter at `FEC0`: four channels for joysticks and paddles.
//!
//! Writing `FEC0` starts a conversion of the channel in bits 0-1 (bit 3 selects 8-bit rather than
//! 12-bit, taking about 4 ms or 10 ms). The end-of-conversion line goes to CB1 of the system VIA.
//! Reading `FEC0` gives the status (bit 7 busy, bit 6 complete), `FEC1` the high byte and `FEC2` the low byte of the result.
//! Joystick positions are set from outside (default centre). Values are 16-bit, 0x8000 = centre.

use serde::{Deserialize, Serialize};

const TICKS_8BIT: u32 = 8_000; // 4 ms at 2 MHz
const TICKS_12BIT: u32 = 20_000; // 10 ms at 2 MHz

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Adc {
    /// Channel inputs, 0..=0xFFFF.
    pub inputs: [u16; 4],
    channel: u8,
    busy: bool,
    remaining: u32,
    result: u16,
    /// Level of the end-of-conversion line (CB1): high while converting.
    pub eoc_level: bool,
}

impl Adc {
    pub fn new() -> Self {
        Adc {
            inputs: [0x8000; 4],
            channel: 0,
            busy: false,
            remaining: 0,
            result: 0,
            eoc_level: false,
        }
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        if addr & 3 == 0 {
            self.channel = value & 3;
            self.busy = true;
            self.eoc_level = true;
            self.remaining = if value & 8 != 0 {
                TICKS_12BIT
            } else {
                TICKS_8BIT
            };
        }
    }

    pub fn read(&mut self, addr: u16) -> u8 {
        match addr & 3 {
            0 => {
                // Bit 7: converting. Bit 6: conversion complete (the MOS's 100 Hz routine does
                // `BIT &FEC0 : BVS` and only reads the result when this is set).
                let busy = if self.busy { 0x80 } else { 0 };
                let done = if self.busy { 0 } else { 0x40 };
                busy | done | ((self.result >> 12) as u8 & 0x30) | self.channel
            }
            1 => (self.result >> 8) as u8,
            2 => self.result as u8,
            _ => 0,
        }
    }

    /// Advance one 2 MHz tick.
    pub fn tick(&mut self) {
        if self.busy {
            self.remaining -= 1;
            if self.remaining == 0 {
                self.busy = false;
                self.result = self.inputs[self.channel as usize];
                self.eoc_level = false;
            }
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }
}

impl Default for Adc {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversion_takes_four_milliseconds_in_8_bit_mode() {
        let mut a = Adc::new();
        a.inputs[2] = 0x1234;
        a.write(0, 2);
        assert!(a.is_busy() && a.eoc_level);
        for _ in 0..7_999 {
            a.tick();
        }
        assert!(a.is_busy());
        a.tick();
        assert!(!a.is_busy() && !a.eoc_level);
        assert_eq!(a.read(1), 0x12);
        assert_eq!(a.read(2), 0x34);
    }

    #[test]
    fn twelve_bit_conversions_take_ten_milliseconds() {
        let mut a = Adc::new();
        a.write(0, 8 | 1);
        for _ in 0..19_999 {
            a.tick();
        }
        assert!(a.is_busy());
        a.tick();
        assert!(!a.is_busy());
    }

    #[test]
    fn status_shows_busy_and_channel() {
        let mut a = Adc::new();
        a.write(0, 3);
        assert_eq!(a.read(0) & 0xC3, 0x83, "busy: bit 7 set, bit 6 clear");
        for _ in 0..8000 {
            a.tick();
        }
        assert_eq!(a.read(0) & 0xC0, 0x40, "done: bit 6 set, bit 7 clear");
        assert_eq!(a.read(0) & 3, 3);
        assert_eq!(a.read(3), 0);
    }

    #[test]
    fn centred_by_default() {
        let mut a = Adc::new();
        a.write(0, 0);
        for _ in 0..8000 {
            a.tick();
        }
        assert_eq!(a.read(1), 0x80);
    }
}

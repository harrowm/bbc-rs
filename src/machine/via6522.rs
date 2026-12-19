//! The 6522 versatile interface adapter. The BBC Micro has two: the *system* VIA at `FE40` (keyboard,
//! sound chip, the addressable latch, vertical sync and the ADC's end-of-conversion line) and the *user*
//! VIA at `FE60` (the user port, the printer port and, for software, a spare pair of timers).
//!
//! Written from the Rockwell/WDC 6522 data sheet and the BBC Micro Advanced User Guide, then adjusted until
//! it agreed with timing programs run on real machines (Tom Seddon's, dp111's and scarybeasts' VIA tests;
//! see `tests/timing.rs`).
//!
//! # Time
//!
//! One [`Via::tick`] is one 1 MHz clock. A CPU access happens between two ticks.
//!
//! * **Timer 1.** Writing T1C-H loads the counter from the latch on the next tick, and it then counts down
//!   once a tick. The tick on which it goes from 0 to &FFFF is the underflow: the flag is set and the
//!   counter reloads from the latch on the tick after, so a free-running timer with latch `N` has a
//!   period of `N + 2` ticks and a one-shot's flag appears `N + 2` ticks after the write.
//! * **Timer 2** is the same, but never reloads from the latch (it carries on counting down from &FFFF),
//!   and sets its flag only once per write.
//! * **The IRQ output** follows the flags one tick late when something is raised, and drops at once when
//!   something is cleared. The 6502 takes an interrupt that was asserted when its access began, even if the
//!   access itself clears it (`irq_seen`).
//! * **Accesses at the moment a flag is set.** Reading T1C-L, or writing a timer 1 register or the IFR, in the
//!   tick-gap after the T1 flag was set does not clear the flag.
//!
//! # Not modelled
//!
//! The shift register's internal clocking is approximate: it takes the right time and sets its flag
//! after eight bits, and shifts bits through CB2, but the CB1 clock output does not toggle.

use serde::{Deserialize, Serialize};

/// Interrupt flag / enable bits.
pub mod irq {
    pub const CA2: u8 = 0x01;
    pub const CA1: u8 = 0x02;
    pub const SHIFT: u8 = 0x04;
    pub const CB2: u8 = 0x08;
    pub const CB1: u8 = 0x10;
    pub const TIMER2: u8 = 0x20;
    pub const TIMER1: u8 = 0x40;
    pub const ANY: u8 = 0x80;
}

/// Auxiliary control register bits.
const ACR_LATCH_A: u8 = 0x01;
const ACR_LATCH_B: u8 = 0x02;
const ACR_T2_PULSES: u8 = 0x20;
const ACR_T1_FREE_RUN: u8 = 0x40;
const ACR_T1_PB7: u8 = 0x80;

/// A read-only copy of the VIA's registers, for the debugger and tests.
#[derive(Clone, Copy, Debug)]
pub struct ViaSnapshot {
    pub output_a: u8,
    pub output_b: u8,
    pub direction_a: u8,
    pub direction_b: u8,
    pub timer1: u16,
    pub timer1_latch: u16,
    pub timer2: u16,
    pub aux_control: u8,
    pub peripheral_control: u8,
    pub flags: u8,
    pub enables: u8,
}

/// How the shift register is clocked and which way it shifts (ACR bits 4-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShiftMode {
    Off,
    InTimer2,
    InPhi2,
    InExternal,
    OutFreeRun,
    OutTimer2,
    OutPhi2,
    OutExternal,
}

impl ShiftMode {
    fn from_acr(acr: u8) -> Self {
        match (acr >> 2) & 7 {
            0 => ShiftMode::Off,
            1 => ShiftMode::InTimer2,
            2 => ShiftMode::InPhi2,
            3 => ShiftMode::InExternal,
            4 => ShiftMode::OutFreeRun,
            5 => ShiftMode::OutTimer2,
            6 => ShiftMode::OutPhi2,
            _ => ShiftMode::OutExternal,
        }
    }

    fn shifts_out(self) -> bool {
        matches!(
            self,
            ShiftMode::OutFreeRun
                | ShiftMode::OutTimer2
                | ShiftMode::OutPhi2
                | ShiftMode::OutExternal
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Via {
    // Ports. `input_*` are the levels the outside world drives onto the pins.
    ora: u8,
    orb: u8,
    ddra: u8,
    ddrb: u8,
    pub input_a: u8,
    pub input_b: u8,
    latched_a: u8,
    latched_b: u8,

    // Control lines.
    ca1: bool,
    ca2_in: bool,
    cb1: bool,
    cb2_in: bool,
    ca2_out: bool,
    cb2_out: bool,
    /// A one-tick pulse on CA2 / CB2 is under way (output mode 5).
    ca2_pulse: bool,
    cb2_pulse: bool,

    acr: u8,
    pcr: u8,
    ifr: u8,
    ier: u8,

    // Timer 1.
    t1: u16,
    t1_latch: u16,
    t1_load: bool,
    /// A write to T1C-H has started a timeout that has not happened yet (one-shot mode raises the flag only
    /// once per write).
    t1_armed: bool,
    /// The T1 flag was set in the tick just gone, so a write to the timer in this gap does not clear it.
    t1_just_set: bool,
    /// The level T1 drives on PB7 when ACR bit 7 is set.
    t1_pb7: bool,

    // Timer 2.
    t2: u16,
    t2_latch_low: u8,
    t2_high_pending: u8,
    t2_load: bool,
    t2_armed: bool,
    /// ACR bit 5 takes effect a tick after it is written.
    t2_pulses: bool,
    /// The PB6 level at the last tick, to find its falling edges.
    pb6_before: bool,

    // Shift register.
    sr: u8,
    sr_bits_left: u8,
    sr_clock: u32,

    // Interrupt output.
    irq_out: bool,
    irq_seen: bool,
}

impl Default for Via {
    fn default() -> Self {
        Self::new()
    }
}

impl Via {
    pub fn new() -> Self {
        Via {
            ora: 0,
            orb: 0,
            ddra: 0,
            ddrb: 0,
            input_a: 0xFF,
            input_b: 0xFF,
            latched_a: 0xFF,
            latched_b: 0xFF,
            ca1: false,
            ca2_in: false,
            cb1: false,
            cb2_in: false,
            ca2_out: true,
            cb2_out: true,
            ca2_pulse: false,
            cb2_pulse: false,
            acr: 0,
            pcr: 0,
            ifr: 0,
            ier: 0,
            t1: 0xFFFF,
            t1_latch: 0xFFFF,
            t1_load: false,
            t1_armed: false,
            t1_just_set: false,
            t1_pb7: true,
            t2: 0xFFFF,
            t2_latch_low: 0xFF,
            t2_high_pending: 0xFF,
            t2_load: false,
            t2_armed: false,
            t2_pulses: false,
            pb6_before: true,
            sr: 0,
            sr_bits_left: 0,
            sr_clock: 0,
            irq_out: false,
            irq_seen: false,
        }
    }

    pub fn snapshot(&self) -> ViaSnapshot {
        ViaSnapshot {
            output_a: self.ora,
            output_b: self.orb,
            direction_a: self.ddra,
            direction_b: self.ddrb,
            timer1: self.t1,
            timer1_latch: self.t1_latch,
            timer2: self.t2,
            aux_control: self.acr,
            peripheral_control: self.pcr,
            flags: self.ifr,
            enables: self.ier,
        }
    }

    // ---- Outputs -----------------------------------------------------------------------------

    fn pending(&self) -> bool {
        self.ifr & self.ier & 0x7F != 0
    }

    /// Is the IRQ line asserted (as the CPU would see it)?
    pub fn irq(&self) -> bool {
        self.irq_out || self.irq_seen
    }

    /// What the port A pins are driven to by the VIA (input bits read as zero).
    pub fn port_a_output(&self) -> u8 {
        self.ora & self.ddra
    }

    pub fn port_a_direction(&self) -> u8 {
        self.ddra
    }

    pub fn port_b_output(&self) -> u8 {
        self.orb & self.ddrb
    }

    pub fn port_b_direction(&self) -> u8 {
        self.ddrb
    }

    pub fn ca2_output(&self) -> bool {
        self.ca2_out
    }

    pub fn cb2_output(&self) -> bool {
        self.cb2_out
    }

    // ---- Control line inputs -----------------------------------------------------------------

    fn set_flag(&mut self, bits: u8) {
        self.ifr |= bits;
    }

    pub fn set_ca1(&mut self, level: bool) {
        if level == self.ca1 {
            return;
        }
        self.ca1 = level;
        let active = level == (self.pcr & 0x01 != 0);
        if active {
            self.set_flag(irq::CA1);
            if self.acr & ACR_LATCH_A != 0 {
                self.latched_a = self.pins_a();
            }
            // In handshake mode the CA2 output goes high again on the active CA1 edge.
            if (self.pcr >> 1) & 7 == 4 {
                self.ca2_out = true;
            }
        }
    }

    pub fn set_ca2(&mut self, level: bool) {
        if level == self.ca2_in {
            return;
        }
        self.ca2_in = level;
        // Only the input modes (PCR bit 3 clear) watch the pin.
        if self.pcr & 0x08 == 0 && level == (self.pcr & 0x04 != 0) {
            self.set_flag(irq::CA2);
        }
    }

    pub fn set_cb1(&mut self, level: bool) {
        if level == self.cb1 {
            return;
        }
        self.cb1 = level;
        let active = level == (self.pcr & 0x10 != 0);
        if active {
            self.set_flag(irq::CB1);
            if self.acr & ACR_LATCH_B != 0 {
                self.latched_b = self.pins_b();
            }
            if (self.pcr >> 5) & 7 == 4 {
                self.cb2_out = true;
            }
        }
        // An external shift clock moves the register on its rising edge.
        if level
            && matches!(
                ShiftMode::from_acr(self.acr),
                ShiftMode::InExternal | ShiftMode::OutExternal
            )
        {
            self.shift_one();
        }
    }

    pub fn set_cb2(&mut self, level: bool) {
        if level == self.cb2_in {
            return;
        }
        self.cb2_in = level;
        if self.pcr & 0x80 == 0 && level == (self.pcr & 0x40 != 0) {
            self.set_flag(irq::CB2);
        }
    }

    // ---- Pins --------------------------------------------------------------------------------

    fn pins_a(&self) -> u8 {
        (self.ora & self.ddra) | (self.input_a & !self.ddra)
    }

    fn pins_b(&self) -> u8 {
        let mut pins = (self.orb & self.ddrb) | (self.input_b & !self.ddrb);
        if self.acr & ACR_T1_PB7 != 0 {
            pins = (pins & 0x7F) | if self.t1_pb7 { 0x80 } else { 0 };
        }
        pins
    }

    // ---- Time --------------------------------------------------------------------------------

    pub fn tick(&mut self) {
        // The interrupt output has caught up with the flags.
        self.irq_out = self.pending();
        self.irq_seen = false;
        self.t1_just_set = false;

        self.tick_timer1();
        self.tick_timer2();
        self.tick_shift();

        if self.ca2_pulse {
            self.ca2_pulse = false;
            self.ca2_out = true;
        }
        if self.cb2_pulse {
            self.cb2_pulse = false;
            self.cb2_out = true;
        }
    }

    fn tick_timer1(&mut self) {
        if self.t1_load {
            self.t1 = self.t1_latch;
            self.t1_load = false;
            return;
        }
        let (next, underflow) = self.t1.overflowing_sub(1);
        self.t1 = next;
        if !underflow {
            return;
        }
        // The counter goes round again from the latch on the next tick, in either mode.
        self.t1_load = true;
        // A timeout only raises the flag if one was started: by a write to T1C-H, and then (in one-shot mode)
        // only the first. Switching to free-running mode afterwards does not start it again.
        if self.t1_armed {
            let free_run = self.acr & ACR_T1_FREE_RUN != 0;
            self.set_flag(irq::TIMER1);
            self.t1_just_set = true;
            self.t1_pb7 = if free_run { !self.t1_pb7 } else { true };
            self.t1_armed = free_run;
        }
    }

    fn tick_timer2(&mut self) {
        let pb6 = if self.ddrb & 0x40 != 0 {
            self.orb & 0x40 != 0
        } else {
            self.input_b & 0x40 != 0
        };
        let falling_edge = self.pb6_before && !pb6;
        self.pb6_before = pb6;
        let counting_pulses = self.t2_pulses;
        self.t2_pulses = self.acr & ACR_T2_PULSES != 0;

        if self.t2_load {
            self.t2 = u16::from_le_bytes([self.t2_latch_low, self.t2_high_pending]);
            self.t2_load = false;
            return;
        }
        if counting_pulses && !falling_edge {
            return;
        }
        let (next, underflow) = self.t2.overflowing_sub(1);
        self.t2 = next;
        if underflow && self.t2_armed {
            self.set_flag(irq::TIMER2);
            self.t2_armed = false;
        }
    }

    // ---- Shift register ----------------------------------------------------------------------

    fn shift_one(&mut self) {
        if self.sr_bits_left == 0 {
            return;
        }
        let mode = ShiftMode::from_acr(self.acr);
        if mode.shifts_out() {
            self.cb2_out = self.sr & 0x80 != 0;
            self.sr = self.sr << 1 | u8::from(self.cb2_out);
        } else {
            self.sr = self.sr << 1 | u8::from(self.cb2_in);
        }
        self.sr_bits_left -= 1;
        if self.sr_bits_left == 0 && mode != ShiftMode::OutFreeRun {
            self.set_flag(irq::SHIFT);
        } else if self.sr_bits_left == 0 {
            self.sr_bits_left = 8; // free-running output never stops
        }
    }

    fn tick_shift(&mut self) {
        let mode = ShiftMode::from_acr(self.acr);
        let period = match mode {
            ShiftMode::InTimer2 | ShiftMode::OutTimer2 | ShiftMode::OutFreeRun => {
                2 * (u32::from(self.t2_latch_low) + 2)
            }
            ShiftMode::InPhi2 | ShiftMode::OutPhi2 => 2,
            _ => return,
        };
        if self.sr_bits_left == 0 {
            return;
        }
        self.sr_clock += 1;
        if self.sr_clock >= period {
            self.sr_clock = 0;
            self.shift_one();
        }
    }

    fn start_shifting(&mut self) {
        if ShiftMode::from_acr(self.acr) != ShiftMode::Off {
            self.sr_bits_left = 8;
            self.sr_clock = 0;
        }
    }

    // ---- Register access ---------------------------------------------------------------------

    /// Remember that the CPU found the interrupt line asserted as this access began.
    fn note_irq_seen(&mut self) {
        if self.irq_out {
            self.irq_seen = true;
        }
    }

    /// After a flag or enable changes by CPU access: a line that has dropped drops at once.
    fn settle_irq(&mut self) {
        if !self.pending() {
            self.irq_out = false;
        }
    }

    fn ca2_mode(&self) -> u8 {
        (self.pcr >> 1) & 7
    }

    fn cb2_mode(&self) -> u8 {
        (self.pcr >> 5) & 7
    }

    /// Reading or writing port A: clear the CA flags (CA2's only if it is not an "independent" input) and
    /// run the CA2 handshake.
    fn touch_port_a(&mut self) {
        self.ifr &= !irq::CA1;
        if !matches!(self.ca2_mode(), 1 | 3) {
            self.ifr &= !irq::CA2;
        }
        match self.ca2_mode() {
            4 => self.ca2_out = false,
            5 => {
                self.ca2_out = false;
                self.ca2_pulse = true;
            }
            _ => {}
        }
    }

    fn touch_port_b(&mut self) {
        self.ifr &= !irq::CB1;
        if !matches!(self.cb2_mode(), 1 | 3) {
            self.ifr &= !irq::CB2;
        }
        match self.cb2_mode() {
            4 => self.cb2_out = false,
            5 => {
                self.cb2_out = false;
                self.cb2_pulse = true;
            }
            _ => {}
        }
    }

    fn apply_pcr(&mut self) {
        match self.ca2_mode() {
            6 => self.ca2_out = false,
            7 => self.ca2_out = true,
            _ => {}
        }
        match self.cb2_mode() {
            6 => self.cb2_out = false,
            7 => self.cb2_out = true,
            _ => {}
        }
    }

    pub fn read(&mut self, addr: u16) -> u8 {
        self.note_irq_seen();
        let value = match addr & 0x0F {
            0x0 => {
                let pins = if self.acr & ACR_LATCH_B != 0 {
                    (self.latched_b & !self.ddrb) | (self.orb & self.ddrb)
                } else {
                    self.pins_b()
                };
                self.touch_port_b();
                if self.acr & ACR_T1_PB7 != 0 {
                    (pins & 0x7F) | if self.t1_pb7 { 0x80 } else { 0 }
                } else {
                    pins
                }
            }
            0x1 => {
                let value = if self.acr & ACR_LATCH_A != 0 {
                    self.latched_a
                } else {
                    self.pins_a()
                };
                self.touch_port_a();
                value
            }
            0x2 => self.ddrb,
            0x3 => self.ddra,
            0x4 => {
                if !self.t1_just_set {
                    self.ifr &= !irq::TIMER1;
                }
                self.t1 as u8
            }
            0x5 => (self.t1 >> 8) as u8,
            0x6 => self.t1_latch as u8,
            0x7 => (self.t1_latch >> 8) as u8,
            0x8 => {
                self.ifr &= !irq::TIMER2;
                self.t2 as u8
            }
            0x9 => (self.t2 >> 8) as u8,
            0xA => {
                let value = self.sr;
                self.ifr &= !irq::SHIFT;
                self.start_shifting();
                value
            }
            0xB => self.acr,
            0xC => self.pcr,
            0xD => self.ifr | if self.pending() { irq::ANY } else { 0 },
            0xE => self.ier | 0x80,
            _ => {
                if self.acr & ACR_LATCH_A != 0 {
                    self.latched_a
                } else {
                    self.pins_a()
                }
            }
        };
        self.settle_irq();
        value
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        self.note_irq_seen();
        match addr & 0x0F {
            0x0 => {
                self.orb = value;
                self.touch_port_b();
            }
            0x1 => {
                self.ora = value;
                self.touch_port_a();
            }
            0x2 => self.ddrb = value,
            0x3 => self.ddra = value,
            0x4 | 0x6 => {
                self.t1_latch = (self.t1_latch & 0xFF00) | u16::from(value);
            }
            0x5 => {
                self.t1_latch = (self.t1_latch & 0x00FF) | u16::from(value) << 8;
                self.t1_load = true;
                self.t1_armed = true;
                if !self.t1_just_set {
                    self.ifr &= !irq::TIMER1;
                }
                self.t1_pb7 = false;
            }
            0x7 => {
                self.t1_latch = (self.t1_latch & 0x00FF) | u16::from(value) << 8;
                if !self.t1_just_set {
                    self.ifr &= !irq::TIMER1;
                }
            }
            0x8 => self.t2_latch_low = value,
            0x9 => {
                self.t2_high_pending = value;
                self.t2_load = true;
                self.t2_armed = true;
                self.ifr &= !irq::TIMER2;
            }
            0xA => {
                self.sr = value;
                self.ifr &= !irq::SHIFT;
                self.start_shifting();
            }
            0xB => {
                self.acr = value;
                // Switching to one-shot in the tick-gap after a timeout makes that timeout the one shot.
                if self.t1_just_set && value & ACR_T1_FREE_RUN == 0 {
                    self.t1_armed = false;
                }
            }
            0xC => {
                self.pcr = value;
                self.apply_pcr();
            }
            0xD => {
                let mut clear = value & 0x7F;
                if self.t1_just_set {
                    clear &= !irq::TIMER1; // too late to clear a flag that was only just set
                }
                self.ifr &= !clear;
            }
            0xE => {
                if value & 0x80 != 0 {
                    self.ier |= value & 0x7F;
                } else {
                    self.ier &= !(value & 0x7F);
                }
            }
            _ => self.ora = value,
        }
        self.settle_irq();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn via() -> Via {
        Via::new()
    }

    fn ticks(v: &mut Via, n: u32) {
        for _ in 0..n {
            v.tick();
        }
    }

    /// Write T1 latch low and high (which starts the timer) and count the ticks to the flag.
    fn ticks_to_timer1_flag(v: &mut Via, n: u16) -> u32 {
        v.write(4, n as u8);
        v.write(5, (n >> 8) as u8);
        let mut t = 0;
        while v.read(0xD) & irq::TIMER1 == 0 {
            v.tick();
            t += 1;
            assert!(t < 200_000, "the timer never fired");
        }
        t
    }

    #[test]
    fn ports_read_outputs_where_the_direction_says_output_and_pins_elsewhere() {
        let mut v = via();
        v.write(3, 0xF0); // DDRA: high nibble output
        v.write(1, 0xA5);
        v.input_a = 0x3C;
        assert_eq!(v.read(1), 0xA0 | 0x0C);
        assert_eq!(v.port_a_output(), 0xA0);
        assert_eq!(v.port_a_direction(), 0xF0);
        v.write(2, 0x0F);
        v.write(0, 0x77);
        v.input_b = 0xC0;
        assert_eq!(v.read(0), 0xC0 | 0x07);
        assert_eq!(v.port_b_output(), 0x07);
    }

    #[test]
    fn timer_1_one_shot_flags_n_plus_2_ticks_after_the_write() {
        for n in [0u16, 1, 2, 10, 255, 256, 1000] {
            let mut v = via();
            assert_eq!(
                ticks_to_timer1_flag(&mut v, n),
                u32::from(n) + 2,
                "latch {n}"
            );
        }
    }

    #[test]
    fn timer_1_free_run_repeats_every_n_plus_2_ticks() {
        let mut v = via();
        v.write(0xB, ACR_T1_FREE_RUN);
        v.write(4, 20);
        v.write(5, 0);
        let mut times = Vec::new();
        for t in 1..=200u32 {
            v.tick();
            v.read(4); // clear the flag (too late to clear one set on the tick just gone)
            if v.read(0xD) & irq::TIMER1 != 0 {
                times.push(t);
            }
        }
        assert_eq!(times, vec![22, 44, 66, 88, 110, 132, 154, 176, 198]);
    }

    #[test]
    fn one_shot_flags_once_and_free_run_forever() {
        let mut v = via();
        ticks_to_timer1_flag(&mut v, 5);
        v.tick();
        v.read(4);
        ticks(&mut v, 200_000);
        assert_eq!(v.read(0xD) & irq::TIMER1, 0, "the one-shot does not repeat");
    }

    #[test]
    fn reading_t1_low_or_writing_t1_high_clears_the_flag() {
        let mut v = via();
        ticks_to_timer1_flag(&mut v, 3);
        ticks(&mut v, 2);
        assert_ne!(v.read(0xD) & irq::TIMER1, 0);
        v.read(4);
        assert_eq!(v.read(0xD) & irq::TIMER1, 0);
        ticks_to_timer1_flag(&mut v, 3);
        ticks(&mut v, 2);
        v.write(5, 0x10);
        assert_eq!(v.read(0xD) & irq::TIMER1, 0);
    }

    #[test]
    fn timer_1_pb7_goes_low_on_the_write_and_high_at_the_timeout() {
        let mut v = via();
        v.write(0xB, ACR_T1_PB7);
        v.write(2, 0x80);
        v.write(4, 6);
        v.write(5, 0);
        assert_eq!(v.read(0) & 0x80, 0);
        ticks(&mut v, 8);
        assert_eq!(v.read(0) & 0x80, 0x80);
    }

    #[test]
    fn timer_2_flags_once_per_write_and_keeps_counting() {
        let mut v = via();
        v.write(8, 4);
        v.write(9, 0);
        let mut t = 0;
        while v.read(0xD) & irq::TIMER2 == 0 {
            v.tick();
            t += 1;
        }
        assert_eq!(t, 6);
        v.read(8);
        ticks(&mut v, 70_000);
        assert_eq!(
            v.read(0xD) & irq::TIMER2,
            0,
            "it wrapped but is not armed again"
        );
    }

    #[test]
    fn timer_2_counts_falling_edges_of_pb6_in_pulse_counting_mode() {
        let mut v = via();
        v.write(0xB, ACR_T2_PULSES);
        v.write(8, 3);
        v.write(9, 0);
        ticks(&mut v, 4);
        let before = v.snapshot().timer2;
        ticks(&mut v, 50);
        assert_eq!(v.snapshot().timer2, before, "no pulses, no counting");
        for _ in 0..5 {
            v.input_b = 0x00;
            v.tick();
            v.input_b = 0x40;
            v.tick();
        }
        assert_ne!(
            v.read(0xD) & irq::TIMER2,
            0,
            "four pulses took it through zero"
        );
    }

    #[test]
    fn the_irq_output_needs_an_enabled_flag_and_follows_it_one_tick_late() {
        let mut v = via();
        v.write(0xE, 0x80 | irq::TIMER1);
        v.write(4, 2);
        v.write(5, 0);
        ticks(&mut v, 4);
        assert_ne!(v.read(0xD) & irq::TIMER1, 0, "the flag is set");
        assert_eq!(v.read(0xD) & 0x80, 0x80, "and bit 7 shows it at once");
        assert!(!v.irq(), "but the line follows a tick later");
        v.tick();
        assert!(v.irq());
        v.read(4);
        assert!(!v.irq_out, "clearing the flag drops the output at once");
    }

    #[test]
    fn disabling_an_interrupt_drops_the_line() {
        let mut v = via();
        v.write(0xE, 0x80 | irq::CA1);
        v.set_ca1(true);
        ticks(&mut v, 2);
        v.set_ca1(false);
        v.write(0xC, 0x01);
        v.set_ca1(true);
        ticks(&mut v, 2);
        assert!(v.irq());
        v.write(0xE, irq::CA1);
        v.tick();
        assert!(!v.irq(), "and the line is down by the next tick");
    }

    #[test]
    fn writing_ier_and_ifr_sets_and_clears_by_bit() {
        let mut v = via();
        v.write(0xE, 0x80 | 0x41);
        assert_eq!(v.read(0xE), 0x80 | 0x41);
        v.write(0xE, 0x01);
        assert_eq!(v.read(0xE), 0x80 | 0x40);
        v.set_cb1(true);
        v.set_cb1(false);
        v.write(0xC, 0x00);
        v.set_cb1(true);
        v.set_cb1(false);
        assert_eq!(v.read(0xD) & 0x7F, irq::CB1);
        v.write(0xD, irq::CB1);
        assert_eq!(v.read(0xD) & 0x7F, 0);
    }

    #[test]
    fn ca1_edge_follows_pcr_and_reading_port_a_clears_the_flag() {
        let mut v = via();
        v.write(0xC, 0x00); // negative edge
        v.set_ca1(true);
        assert_eq!(v.read(0xD) & irq::CA1, 0, "a rising edge is not active");
        v.set_ca1(false);
        assert_ne!(v.read(0xD) & irq::CA1, 0);
        v.read(1);
        assert_eq!(v.read(0xD) & irq::CA1, 0);
        v.write(0xC, 0x01); // positive edge
        v.set_ca1(true);
        assert_ne!(v.read(0xD) & irq::CA1, 0);
        v.write(1, 0);
        assert_eq!(v.read(0xD) & irq::CA1, 0, "writing port A clears it too");
    }

    #[test]
    fn independent_ca2_interrupts_survive_a_port_a_read() {
        let mut v = via();
        v.write(0xC, 0b0010); // CA2 independent, negative edge
        v.set_ca2(true);
        v.set_ca2(false);
        assert_ne!(v.read(0xD) & irq::CA2, 0);
        v.read(1);
        assert_ne!(v.read(0xD) & irq::CA2, 0);
        v.write(0xC, 0b0000); // ordinary input mode
        v.set_ca2(true);
        v.set_ca2(false);
        v.read(1);
        assert_eq!(v.read(0xD) & irq::CA2, 0);
    }

    #[test]
    fn ca2_handshake_goes_low_on_port_a_access_and_high_on_ca1() {
        let mut v = via();
        v.write(0xC, 0b1000); // CA2 handshake, CA1 negative
        assert!(v.ca2_output());
        v.write(1, 0x12);
        assert!(!v.ca2_output());
        v.set_ca1(true);
        v.set_ca1(false);
        assert!(v.ca2_output());
    }

    #[test]
    fn ca2_pulse_mode_lasts_one_tick_and_manual_modes_hold_a_level() {
        let mut v = via();
        v.write(0xC, 0b1010);
        v.read(1);
        assert!(!v.ca2_output());
        v.tick();
        assert!(v.ca2_output());
        v.write(0xC, 0b1100);
        assert!(!v.ca2_output());
        v.write(0xC, 0b1110);
        assert!(v.ca2_output());
    }

    #[test]
    fn port_a_latching_holds_the_pins_from_the_ca1_edge() {
        let mut v = via();
        v.write(0xB, ACR_LATCH_A);
        v.write(0xC, 0x01);
        v.input_a = 0x11;
        v.set_ca1(true);
        v.input_a = 0x22;
        assert_eq!(v.read(1), 0x11);
        v.set_ca1(false);
        v.set_ca1(true);
        assert_eq!(v.read(1), 0x22);
    }

    #[test]
    fn the_shift_register_shifts_out_through_cb2_and_flags_after_eight_bits() {
        let mut v = via();
        v.write(0xB, 0b0001_1000); // shift out under phi2
        v.write(0xA, 0b1010_0101);
        let mut seen = Vec::new();
        for _ in 0..16 {
            v.tick();
            seen.push(v.cb2_output());
        }
        assert_ne!(v.read(0xD) & irq::SHIFT, 0, "eight bits shifted");
        // Two ticks a bit, the top bit first.
        assert!(seen[1]);
        assert!(!seen[3]);
        assert!(seen[5]);
        v.read(0xA);
        assert_eq!(
            v.read(0xD) & irq::SHIFT,
            0,
            "reading the register clears the flag"
        );
    }

    #[test]
    fn the_shift_register_shifts_in_from_cb2() {
        let mut v = via();
        v.write(0xB, 0b0000_1000); // shift in under phi2
        v.input_b = 0xFF;
        v.read(0xA);
        v.set_cb2(true);
        ticks(&mut v, 16);
        assert_eq!(v.read(0xA), 0xFF);
    }

    #[test]
    fn a_write_to_t1_high_in_the_tick_after_the_flag_does_not_clear_it() {
        let mut v = via();
        v.write(4, 3);
        v.write(5, 0);
        ticks(&mut v, 5); // the flag is set by the fifth tick
        assert_ne!(v.read(0xD) & irq::TIMER1, 0);
        v.write(5, 0x20);
        assert_ne!(v.read(0xD) & irq::TIMER1, 0, "too late to clear");
        v.tick();
        v.write(5, 0x20);
        assert_eq!(v.read(0xD) & irq::TIMER1, 0, "a tick later it clears");
    }

    #[test]
    fn the_interrupt_the_cpu_saw_as_its_access_began_stays_for_that_instruction() {
        let mut v = via();
        v.write(0xE, 0x80 | irq::TIMER1);
        v.write(4, 1);
        v.write(5, 0);
        ticks(&mut v, 4);
        assert!(v.irq());
        v.read(4); // the access that clears it
        assert!(
            v.irq(),
            "still reported for the instruction that was already under way"
        );
        v.tick();
        assert!(!v.irq());
    }
}

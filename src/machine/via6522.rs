//! The 6522 versatile interface adapter. The BBC Micro has two: the *system* VIA at `FE40` (keyboard,
//! sound chip, the addressable latch, vertical sync and the ADC's end-of-conversion line) and the
//! *user* VIA at `FE60` (the user port, the printer port and, for software, a spare pair of timers).
//!
//! Began as the VIA in `atom-rs` (see docs/decisions.md D1 on licence provenance), extended with what the BBC needs: the four
//! control lines CA1/CA2/CB1/CB2 with edge detection, handshake outputs, input latching, PB6 pulse
//! counting for timer 2, and the shift register.
//!
//! Timing: one [`Via::tick`] is one 1 MHz clock. Timer 1 raises its flag `N+1` ticks after the
//! write to T1C-H that loaded `N`, and free-runs with a period of `N+2`.
//!
//! Simplified: the shift register shifts at the right rates and sets its flag after eight shifts,
//! but the shifted bits only appear on CB2 and are only taken from CB2 in the internally clocked modes.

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

const ACR_LATCH_A: u8 = 0x01;
const ACR_LATCH_B: u8 = 0x02;
const ACR_T1_FREE_RUN: u8 = 0x40;
const ACR_T1_PB7: u8 = 0x80;
const ACR_T2_PULSE_COUNT: u8 = 0x20;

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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Via {
    output_a: u8,
    output_b: u8,
    direction_a: u8,
    direction_b: u8,
    /// The levels the outside world drives on the port pins.
    pub input_a: u8,
    pub input_b: u8,
    latched_a: u8,
    latched_b: u8,

    t1_counter: u16,
    t1_latch: u16,
    t1_armed: bool,
    t1_reload_pending: bool,
    pb7_level: bool,
    t2_counter: u16,
    t2_latch_low: u8,
    t2_armed: bool,
    /// After T1C-H / T2C-H is written the counter holds for one clock before it starts counting.
    t1_hold: bool,
    /// The IRQ output is registered: it follows an interrupt flag a clock after the flag sets, but drops
    /// as soon as the flag is cleared.
    irq_q: bool,
    /// The T1 flag was set on this very clock: a register access in the same clock (a write to T1C-H, T1L-H
    /// or IFR, or a read of T1C-L) cannot clear it. Needed by the scarybeasts VIA test I2 and by
    /// jsbeeb's TestTimings.
    t1_justhit: bool,
    t2_hold: bool,
    pb6_was_high: bool,
    /// ACR bit 5 as the timer saw it on the previous clock: switching T2 to or from pulse counting takes
    /// effect a clock after the write (scarybeasts T23: a real BBC reads 251, 249).
    t2_pulse_q: bool,

    shift_register: u8,
    shift_count: u8,
    shift_divider: u16,
    shift_running: bool,

    aux_control: u8,
    peripheral_control: u8,
    flags: u8,
    enables: u8,

    ca1: bool,
    cb1: bool,
    ca2_in: bool,
    cb2_in: bool,
    ca2_out: bool,
    cb2_out: bool,
    /// CA2 pulse/handshake output: ticks of low remaining (pulse mode), or `None`.
    ca2_pulse: bool,
}

impl Via {
    pub fn new() -> Self {
        Via {
            output_a: 0,
            output_b: 0,
            direction_a: 0,
            direction_b: 0,
            input_a: 0xFF,
            input_b: 0xFF,
            latched_a: 0,
            latched_b: 0,
            t1_counter: 0xFFFF,
            t1_latch: 0xFFFF,
            t1_armed: false,
            t1_reload_pending: false,
            pb7_level: true,
            t2_counter: 0xFFFF,
            t2_latch_low: 0xFF,
            t2_armed: false,
            t1_hold: false,
            irq_q: false,
            t1_justhit: false,
            t2_hold: false,
            pb6_was_high: true,
            t2_pulse_q: false,
            shift_register: 0,
            shift_count: 0,
            shift_divider: 0,
            shift_running: false,
            aux_control: 0,
            peripheral_control: 0,
            flags: 0,
            enables: 0,
            ca1: false,
            cb1: false,
            ca2_in: false,
            cb2_in: false,
            ca2_out: true,
            cb2_out: true,
            ca2_pulse: false,
        }
    }

    pub fn snapshot(&self) -> ViaSnapshot {
        ViaSnapshot {
            output_a: self.output_a,
            output_b: self.output_b,
            direction_a: self.direction_a,
            direction_b: self.direction_b,
            timer1: self.t1_counter,
            timer1_latch: self.t1_latch,
            timer2: self.t2_counter,
            aux_control: self.aux_control,
            peripheral_control: self.peripheral_control,
            flags: self.flags,
            enables: self.enables,
        }
    }

    /// The IRQ output: asserted while any enabled interrupt flag is set.
    pub fn irq(&self) -> bool {
        self.irq_q && self.flags & self.enables & 0x7F != 0
    }

    /// What the chip drives on port A pins configured as outputs (the pins as a whole are
    /// `output_a & direction_a | input_a & !direction_a`).
    pub fn port_a_output(&self) -> u8 {
        self.output_a
    }
    pub fn port_a_direction(&self) -> u8 {
        self.direction_a
    }
    pub fn port_b_output(&self) -> u8 {
        self.output_b
    }
    pub fn port_b_direction(&self) -> u8 {
        self.direction_b
    }
    /// The level of the CA2 / CB2 output pins.
    pub fn ca2_output(&self) -> bool {
        self.ca2_out
    }
    pub fn cb2_output(&self) -> bool {
        self.cb2_out
    }

    // ---- Control line inputs ---------------------------------------------------------------

    /// Drive the CA1 input pin. An active edge (chosen by PCR bit 0) sets the CA1 flag.
    pub fn set_ca1(&mut self, level: bool) {
        if level == self.ca1 {
            return;
        }
        self.ca1 = level;
        let active_high = self.peripheral_control & 0x01 != 0;
        if level == active_high {
            self.flags |= irq::CA1;
            if self.aux_control & ACR_LATCH_A != 0 {
                self.latched_a = self.input_a;
            }
            // Handshake mode: a CA1 edge ends the CA2 low level.
            if self.peripheral_control & 0x0E == 0x08 {
                self.ca2_out = true;
            }
        }
    }

    /// Drive the CB1 input pin (PCR bit 4 chooses the active edge).
    pub fn set_cb1(&mut self, level: bool) {
        if level == self.cb1 {
            return;
        }
        self.cb1 = level;
        let active_high = self.peripheral_control & 0x10 != 0;
        if level == active_high {
            self.flags |= irq::CB1;
            if self.aux_control & ACR_LATCH_B != 0 {
                self.latched_b = self.input_b;
            }
            if self.peripheral_control & 0xE0 == 0x80 {
                self.cb2_out = true;
            }
        }
    }

    /// Drive the CA2 pin when it is an input (PCR bits 3..1 = 0xx).
    pub fn set_ca2(&mut self, level: bool) {
        if level == self.ca2_in {
            return;
        }
        self.ca2_in = level;
        if self.peripheral_control & 0x08 == 0 {
            let active_high = self.peripheral_control & 0x04 != 0;
            if level == active_high {
                self.flags |= irq::CA2;
            }
        }
    }

    pub fn set_cb2(&mut self, level: bool) {
        if level == self.cb2_in {
            return;
        }
        self.cb2_in = level;
        if self.peripheral_control & 0x80 == 0 {
            let active_high = self.peripheral_control & 0x40 != 0;
            if level == active_high {
                self.flags |= irq::CB2;
            }
        }
    }

    // ---- Clock -----------------------------------------------------------------------------

    /// Advance one 1 MHz clock.
    pub fn tick(&mut self) {
        self.irq_q = self.flags & self.enables & 0x7F != 0;
        self.t1_justhit = false;
        if self.ca2_pulse {
            self.ca2_pulse = false;
            self.ca2_out = true;
        }
        self.tick_timer1();
        self.tick_timer2();
        self.tick_shift();
    }

    fn set_t1_flag(&mut self) {
        self.flags |= irq::TIMER1;
        self.t1_justhit = true;
    }

    fn clear_t1_flag_by_write(&mut self) {
        if !self.t1_justhit {
            self.flags &= !irq::TIMER1;
        }
    }

    fn tick_timer1(&mut self) {
        if self.t1_hold {
            self.t1_hold = false;
            return;
        }
        if self.t1_reload_pending {
            self.t1_counter = self.t1_latch;
            self.t1_reload_pending = false;
            return;
        }
        if self.t1_counter == 0 {
            let free = self.aux_control & ACR_T1_FREE_RUN != 0;
            if self.t1_armed {
                self.set_t1_flag();
                if free {
                    self.pb7_level = !self.pb7_level;
                } else {
                    self.t1_armed = false;
                    self.pb7_level = true;
                }
            }
            // The counter reloads from the latches on every underflow, one-shot or free-running; in
            // one-shot mode only the flag and PB7 are suppressed after the first. (Agrees with jsbeeb's
            // TestTimings expectations; not independently checked on hardware.)
            self.t1_reload_pending = true;
        }
        self.t1_counter = self.t1_counter.wrapping_sub(1);
    }

    fn tick_timer2(&mut self) {
        let pulse_counting = self.t2_pulse_q;
        self.t2_pulse_q = self.aux_control & ACR_T2_PULSE_COUNT != 0;
        if self.t2_hold {
            self.t2_hold = false;
            return;
        }
        if pulse_counting {
            // PB6 as the pin sees it: our own output if DDRB makes it one (a real BBC counts the
            // falling edge made by switching PB6 to an output holding 0).
            let pin = (self.output_b & self.direction_b) | (self.input_b & !self.direction_b);
            let high = pin & 0x40 != 0;
            let falling = self.pb6_was_high && !high;
            self.pb6_was_high = high;
            if !falling {
                return;
            }
        }
        if self.t2_counter == 0 && self.t2_armed {
            self.flags |= irq::TIMER2;
            self.t2_armed = false;
        }
        self.t2_counter = self.t2_counter.wrapping_sub(1);
    }

    /// Shift register: `ACR` bits 4..2 pick the mode. Modes 0 and the externally clocked ones (3, 7)
    /// do not shift here; the others take a shift every `period` ticks and flag after eight.
    fn tick_shift(&mut self) {
        if !self.shift_running {
            return;
        }
        let mode = (self.aux_control >> 2) & 7;
        let period = match mode {
            1 | 4 | 5 => self.t2_latch_low as u16 + 2,
            2 | 6 => 2,
            _ => return,
        };
        self.shift_divider += 1;
        if self.shift_divider < period {
            return;
        }
        self.shift_divider = 0;
        if mode >= 4 {
            self.cb2_out = self.shift_register & 0x80 != 0;
            self.shift_register = self.shift_register.rotate_left(1);
        } else {
            self.shift_register = (self.shift_register << 1) | self.cb2_in as u8;
        }
        self.shift_count += 1;
        if self.shift_count == 8 {
            self.shift_count = 0;
            self.flags |= irq::SHIFT;
            // Mode 5 (free-running out) never stops; the others do.
            if mode != 5 {
                self.shift_running = false;
            }
        }
    }

    fn start_shift(&mut self) {
        let mode = (self.aux_control >> 2) & 7;
        self.flags &= !irq::SHIFT;
        if mode != 0 {
            self.shift_running = true;
            self.shift_count = 0;
            self.shift_divider = 0;
        }
    }

    // ---- Registers -------------------------------------------------------------------------

    pub fn read(&mut self, addr: u16) -> u8 {
        match addr & 0xF {
            0x0 => {
                self.flags &= !(irq::CB1 | if self.cb2_independent() { 0 } else { irq::CB2 });
                self.read_port_b()
            }
            0x1 => {
                self.flags &= !(irq::CA1 | if self.ca2_independent() { 0 } else { irq::CA2 });
                self.ca2_handshake_after_access();
                self.read_port_a()
            }
            0x2 => self.direction_b,
            0x3 => self.direction_a,
            0x4 => {
                if !self.t1_justhit {
                    self.flags &= !irq::TIMER1;
                }
                self.t1_counter as u8
            }
            0x5 => (self.t1_counter >> 8) as u8,
            0x6 => self.t1_latch as u8,
            0x7 => (self.t1_latch >> 8) as u8,
            0x8 => {
                self.flags &= !irq::TIMER2;
                self.t2_counter as u8
            }
            0x9 => (self.t2_counter >> 8) as u8,
            0xA => {
                let value = self.shift_register;
                self.start_shift();
                value
            }
            0xB => self.aux_control,
            0xC => self.peripheral_control,
            0xD => self.read_flags(),
            0xE => self.enables | irq::ANY,
            _ => self.read_port_a(),
        }
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        match addr & 0xF {
            0x0 => {
                self.flags &= !(irq::CB1 | if self.cb2_independent() { 0 } else { irq::CB2 });
                self.output_b = value;
                if self.peripheral_control & 0xE0 == 0x80 {
                    self.cb2_out = false;
                }
            }
            0x1 => {
                self.flags &= !(irq::CA1 | if self.ca2_independent() { 0 } else { irq::CA2 });
                self.output_a = value;
                self.ca2_handshake_after_access();
            }
            0x2 => self.direction_b = value,
            0x3 => self.direction_a = value,
            0x4 | 0x6 => self.t1_latch = (self.t1_latch & 0xFF00) | value as u16,
            0x5 => {
                self.t1_latch = (self.t1_latch & 0x00FF) | ((value as u16) << 8);
                self.t1_counter = self.t1_latch;
                self.t1_hold = true;
                self.t1_armed = true;
                self.t1_reload_pending = false;
                self.clear_t1_flag_by_write();
                if self.aux_control & ACR_T1_PB7 != 0 {
                    self.pb7_level = false;
                }
            }
            0x7 => {
                self.t1_latch = (self.t1_latch & 0x00FF) | ((value as u16) << 8);
                self.clear_t1_flag_by_write();
            }
            0x8 => self.t2_latch_low = value,
            0x9 => {
                self.t2_counter = ((value as u16) << 8) | self.t2_latch_low as u16;
                self.t2_hold = true;
                self.t2_armed = true;
                self.flags &= !irq::TIMER2;
            }
            0xA => {
                self.shift_register = value;
                self.start_shift();
            }
            0xB => {
                // Switching to one-shot in the very clock the flag sets makes that timeout the one
                // shot (scarybeasts AC3 and AC6).
                if value & ACR_T1_FREE_RUN == 0 && self.t1_justhit {
                    self.t1_armed = false;
                }
                self.aux_control = value;
                if (value >> 2) & 7 == 0 {
                    self.shift_running = false;
                }
            }
            0xC => {
                self.peripheral_control = value;
                self.apply_output_modes();
            }
            0xD => {
                let keep = if self.t1_justhit {
                    self.flags & irq::TIMER1
                } else {
                    0
                };
                self.flags &= !(value & 0x7F);
                self.flags |= keep;
            }
            0xE => {
                if value & irq::ANY != 0 {
                    self.enables |= value & 0x7F;
                } else {
                    self.enables &= !(value & 0x7F);
                }
            }
            _ => self.output_a = value,
        }
    }

    fn ca2_independent(&self) -> bool {
        matches!(self.peripheral_control & 0x0E, 0x02 | 0x06)
    }

    fn cb2_independent(&self) -> bool {
        matches!(self.peripheral_control & 0xE0, 0x20 | 0x60)
    }

    /// After a PCR write, CA2/CB2 in manual output modes take their level at once.
    fn apply_output_modes(&mut self) {
        match self.peripheral_control & 0x0E {
            0x0C => self.ca2_out = false,
            0x0E => self.ca2_out = true,
            0x08 | 0x0A => self.ca2_out = true,
            _ => {}
        }
        match self.peripheral_control & 0xE0 {
            0xC0 => self.cb2_out = false,
            0xE0 => self.cb2_out = true,
            0x80 | 0xA0 => self.cb2_out = true,
            _ => {}
        }
    }

    /// Reading or writing ORA drives the CA2 handshake or pulse output.
    fn ca2_handshake_after_access(&mut self) {
        match self.peripheral_control & 0x0E {
            0x08 => self.ca2_out = false,
            0x0A => {
                self.ca2_out = false;
                self.ca2_pulse = true;
            }
            _ => {}
        }
    }

    fn read_port_a(&self) -> u8 {
        let pins = if self.aux_control & ACR_LATCH_A != 0 {
            self.latched_a
        } else {
            self.input_a
        };
        (self.output_a & self.direction_a) | (pins & !self.direction_a)
    }

    fn read_port_b(&self) -> u8 {
        let pins = if self.aux_control & ACR_LATCH_B != 0 {
            self.latched_b
        } else {
            self.input_b
        };
        let mut value = (self.output_b & self.direction_b) | (pins & !self.direction_b);
        if self.aux_control & ACR_T1_PB7 != 0 {
            value = (value & 0x7F) | ((self.pb7_level as u8) << 7);
        }
        value
    }

    fn read_flags(&self) -> u8 {
        let any = if self.irq() { irq::ANY } else { 0 };
        (self.flags & 0x7F) | any
    }
}

impl Default for Via {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORB: u16 = 0x0;
    const ORA: u16 = 0x1;
    const DDRB: u16 = 0x2;
    const DDRA: u16 = 0x3;
    const T1C_L: u16 = 0x4;
    const T1C_H: u16 = 0x5;
    const T1L_L: u16 = 0x6;
    const T1L_H: u16 = 0x7;
    const T2C_L: u16 = 0x8;
    const T2C_H: u16 = 0x9;
    const SR: u16 = 0xA;
    const ACR: u16 = 0xB;
    const PCR: u16 = 0xC;
    const IFR: u16 = 0xD;
    const IER: u16 = 0xE;

    fn run(via: &mut Via, cycles: u32) {
        for _ in 0..cycles {
            via.tick();
        }
    }

    #[test]
    fn output_pins_follow_direction_register() {
        let mut via = Via::new();
        via.input_a = 0b1111_0000;
        via.write(DDRA, 0x0F);
        via.write(ORA, 0xFF);
        assert_eq!(via.read(ORA), 0xFF);
        via.write(ORA, 0x00);
        assert_eq!(via.read(ORA), 0b1111_0000);
    }

    #[test]
    fn timer1_one_shot_irq_asserts_n_plus_3_clocks_after_the_write() {
        // One clock of hold after the write, N clocks to count down to zero, one to underflow (the flag
        // sets) and one more for the registered IRQ output.
        let mut via = Via::new();
        via.write(IER, 0xC0);
        via.write(T1C_L, 10);
        via.write(T1C_H, 0);
        run(&mut via, 12);
        assert!(!via.irq());
        run(&mut via, 1);
        assert!(via.irq());
        assert_eq!(via.read(IFR), 0xC0);
        via.read(T1C_L);
        assert!(!via.irq());
        run(&mut via, 100);
        assert!(!via.irq(), "one-shot fires once");
    }

    #[test]
    fn timer1_free_run_repeats_every_n_plus_2_cycles() {
        let mut via = Via::new();
        via.write(ACR, 0x40);
        via.write(IER, 0xC0);
        via.write(T1C_L, 10);
        via.write(T1C_H, 0);
        run(&mut via, 13);
        assert!(via.irq());
        via.read(T1C_L);
        run(&mut via, 11);
        assert!(!via.irq());
        run(&mut via, 1);
        assert!(via.irq());
    }

    #[test]
    fn timer1_latch_writes_do_not_start_the_timer() {
        let mut via = Via::new();
        via.write(IER, 0xC0);
        via.write(T1L_L, 3);
        via.write(T1L_H, 0);
        run(&mut via, 20);
        assert!(!via.irq());
        assert_eq!(via.read(T1L_L), 3);
        assert_eq!(via.read(T1L_H), 0);
    }

    #[test]
    fn pb7_toggles_with_timer1_in_free_run_output_mode() {
        let mut via = Via::new();
        via.write(ACR, 0xC0);
        via.write(T1C_L, 4);
        via.write(T1C_H, 0);
        assert_eq!(via.read(ORB) & 0x80, 0);
        run(&mut via, 5);
        assert_eq!(via.read(ORB) & 0x80, 0);
        run(&mut via, 1);
        assert_eq!(via.read(ORB) & 0x80, 0x80);
        run(&mut via, 6);
        assert_eq!(via.read(ORB) & 0x80, 0);
    }

    #[test]
    fn the_counter_holds_for_a_clock_after_the_high_byte_is_written() {
        let mut via = Via::new();
        via.write(T2C_L, 9);
        via.write(T2C_H, 0);
        assert_eq!(via.read(T2C_L), 9);
        run(&mut via, 1);
        assert_eq!(via.read(T2C_L), 9, "held for one clock");
        run(&mut via, 1);
        assert_eq!(via.read(T2C_L), 8);
    }

    #[test]
    fn a_one_shot_timer1_keeps_cycling_from_its_latch_without_new_interrupts() {
        let mut via = Via::new();
        via.write(IER, 0xC0);
        via.write(T1C_L, 4);
        via.write(T1C_H, 0);
        run(&mut via, 7);
        assert!(via.irq());
        via.read(T1C_L);
        run(&mut via, 40);
        assert!(!via.irq(), "only one interrupt in one-shot mode");
        // The counter was reloaded from the latch on each underflow, so it stays small.
        assert!(via.read(T1C_H) == 0 && via.read(T1C_L) <= 4);
    }

    #[test]
    fn timer2_one_shot() {
        let mut via = Via::new();
        via.write(IER, 0xA0);
        via.write(T2C_L, 5);
        via.write(T2C_H, 0);
        run(&mut via, 6);
        assert!(!via.irq());
        run(&mut via, 1);
        assert_eq!(
            via.read(IFR) & 0x20,
            0x20,
            "flag set N+2 clocks after the write"
        );
        assert!(!via.irq(), "the IRQ output follows a clock later");
        run(&mut via, 1);
        assert!(via.irq());
        via.write(IFR, 0x20);
        assert!(!via.irq());
    }

    #[test]
    fn timer2_counts_pb6_pulses_when_asked() {
        let mut via = Via::new();
        via.write(ACR, 0x20);
        via.write(T2C_L, 2);
        via.write(T2C_H, 0);
        run(&mut via, 50);
        assert_eq!(via.snapshot().flags & irq::TIMER2, 0);
        for _ in 0..3 {
            via.input_b = 0x00;
            via.tick();
            via.input_b = 0x40;
            via.tick();
        }
        assert_ne!(via.snapshot().flags & irq::TIMER2, 0);
    }

    #[test]
    fn disabled_interrupts_do_not_assert_irq() {
        let mut via = Via::new();
        via.write(T1C_L, 2);
        via.write(T1C_H, 0);
        run(&mut via, 5);
        assert!(!via.irq());
        assert_eq!(via.read(IFR), 0x40);
    }

    #[test]
    fn ier_set_and_clear_modes() {
        let mut via = Via::new();
        via.write(IER, 0x82);
        via.write(IER, 0xC0);
        assert_eq!(via.read(IER), 0xC2);
        via.write(IER, 0x42);
        assert_eq!(via.read(IER), 0x80);
    }

    #[test]
    fn ca1_negative_edge_sets_flag_and_reading_port_a_clears_it() {
        let mut via = Via::new();
        via.set_ca1(true);
        assert_eq!(
            via.snapshot().flags & irq::CA1,
            0,
            "rising edge ignored by default"
        );
        via.set_ca1(false);
        assert_ne!(via.snapshot().flags & irq::CA1, 0);
        via.read(ORA);
        assert_eq!(via.snapshot().flags & irq::CA1, 0);
    }

    #[test]
    fn ca1_positive_edge_when_pcr_bit0_set() {
        let mut via = Via::new();
        via.write(PCR, 0x01);
        via.set_ca1(true);
        assert_ne!(via.snapshot().flags & irq::CA1, 0);
    }

    #[test]
    fn cb1_edge_polarity_comes_from_pcr_bit4() {
        let mut via = Via::new();
        via.set_cb1(true);
        via.set_cb1(false);
        assert_ne!(via.snapshot().flags & irq::CB1, 0);
        via.read(ORB);
        via.write(PCR, 0x10);
        via.set_cb1(true);
        assert_ne!(via.snapshot().flags & irq::CB1, 0);
    }

    #[test]
    fn ca2_input_edges_and_independent_mode() {
        let mut via = Via::new();
        via.set_ca2(true);
        via.set_ca2(false); // negative edge
        assert_ne!(via.snapshot().flags & irq::CA2, 0);
        via.read(ORA);
        assert_eq!(
            via.snapshot().flags & irq::CA2,
            0,
            "ORA access clears CA2 flag"
        );
        via.write(PCR, 0x02); // independent negative edge
        via.set_ca2(true);
        via.set_ca2(false);
        via.read(ORA);
        assert_ne!(
            via.snapshot().flags & irq::CA2,
            0,
            "independent: ORA access leaves it"
        );
    }

    #[test]
    fn cb2_input_edges() {
        let mut via = Via::new();
        via.set_cb2(true);
        via.set_cb2(false);
        assert_ne!(via.snapshot().flags & irq::CB2, 0);
        via.write(ORB, 0);
        assert_eq!(via.snapshot().flags & irq::CB2, 0);
    }

    #[test]
    fn ca2_manual_output_modes() {
        let mut via = Via::new();
        via.write(PCR, 0x0C);
        assert!(!via.ca2_output());
        via.write(PCR, 0x0E);
        assert!(via.ca2_output());
    }

    #[test]
    fn cb2_manual_output_modes() {
        let mut via = Via::new();
        via.write(PCR, 0xC0);
        assert!(!via.cb2_output());
        via.write(PCR, 0xE0);
        assert!(via.cb2_output());
    }

    #[test]
    fn ca2_handshake_goes_low_on_access_and_high_on_ca1_edge() {
        let mut via = Via::new();
        via.write(PCR, 0x08);
        assert!(via.ca2_output());
        via.write(ORA, 1);
        assert!(!via.ca2_output());
        via.set_ca1(true);
        via.set_ca1(false);
        assert!(via.ca2_output());
    }

    #[test]
    fn ca2_pulse_mode_is_low_for_one_cycle() {
        let mut via = Via::new();
        via.write(PCR, 0x0A);
        via.write(ORA, 1);
        assert!(!via.ca2_output());
        via.tick();
        assert!(via.ca2_output());
    }

    #[test]
    fn cb2_handshake_on_orb_write() {
        let mut via = Via::new();
        via.write(PCR, 0x80);
        via.write(ORB, 1);
        assert!(!via.cb2_output());
        via.set_cb1(true);
        via.set_cb1(false);
        assert!(via.cb2_output());
    }

    #[test]
    fn input_latching_holds_port_a_at_the_ca1_edge() {
        let mut via = Via::new();
        via.write(ACR, 0x01);
        via.input_a = 0x12;
        via.set_ca1(true);
        via.set_ca1(false);
        via.input_a = 0x34;
        assert_eq!(via.read(ORA), 0x12);
    }

    #[test]
    fn input_latching_holds_port_b() {
        let mut via = Via::new();
        via.write(ACR, 0x02);
        via.input_b = 0x56;
        via.set_cb1(true);
        via.set_cb1(false);
        via.input_b = 0x78;
        assert_eq!(via.read(ORB), 0x56);
    }

    #[test]
    fn shift_out_under_phi2_takes_eight_shifts_of_two_cycles() {
        let mut via = Via::new();
        via.write(ACR, 0b0001_1000); // mode 6: shift out under phi2
        via.write(SR, 0xA5);
        run(&mut via, 15);
        assert_eq!(via.snapshot().flags & irq::SHIFT, 0);
        run(&mut via, 1);
        assert_ne!(via.snapshot().flags & irq::SHIFT, 0);
    }

    #[test]
    fn shift_in_collects_cb2_bits() {
        let mut via = Via::new();
        via.write(ACR, 0b0000_1000); // mode 2: shift in under phi2
        via.read(SR);
        via.set_cb2(true);
        run(&mut via, 16);
        assert_eq!(via.read(SR), 0xFF);
    }

    #[test]
    fn disabling_shift_mode_stops_it() {
        let mut via = Via::new();
        via.write(ACR, 0b0001_1000);
        via.write(SR, 1);
        via.write(ACR, 0);
        run(&mut via, 40);
        assert_eq!(via.snapshot().flags & irq::SHIFT, 0);
    }

    #[test]
    fn registers_that_hold_a_byte_read_back() {
        let mut via = Via::new();
        for (r, v) in [(DDRA, 0xA5), (DDRB, 0x5A), (ACR, 0x41), (PCR, 0xCE)] {
            via.write(r, v);
            assert_eq!(via.read(r), v);
        }
    }

    #[test]
    fn registers_repeat_every_sixteen_addresses() {
        let mut via = Via::new();
        via.write(0xFE40 + DDRA, 0x77);
        assert_eq!(via.read(0xFE50 + DDRA), 0x77);
    }

    #[test]
    fn port_a_no_handshake_alias_at_f() {
        let mut via = Via::new();
        via.write(DDRA, 0xFF);
        via.write(0xF, 0x42);
        assert_eq!(via.read(0xF), 0x42);
        assert_eq!(via.port_a_output(), 0x42);
        assert_eq!(via.port_a_direction(), 0xFF);
    }

    #[test]
    fn power_on_state() {
        let mut via = Via::default();
        let s = via.snapshot();
        assert_eq!(
            (s.direction_a, s.direction_b, s.flags, s.enables),
            (0, 0, 0, 0)
        );
        assert!(!via.irq());
        assert_eq!(via.read(IER), 0x80);
        assert_eq!(via.port_b_output(), 0);
        assert_eq!(via.port_b_direction(), 0);
    }
}

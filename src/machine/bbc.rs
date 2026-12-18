//! The whole computer: a 6502 wired to the BBC Micro Model B's memory and chips.
//!
//! [`BbcBus`] implements the CPU's [`Bus`] trait, and on every bus cycle it first advances all the
//! other chips by one 2 MHz tick, then performs the access. So everything stays in step with the CPU.
//!
//! ## Memory map
//! | Range | What |
//! |-------|------|
//! | `0000-7FFF` | 32 KB RAM (the top of it is the screen) |
//! | `8000-BFFF` | the sideways ROM selected by `FE30`, one of 16 |
//! | `C000-FBFF`, `FF00-FFFF` | the MOS |
//! | `FC00-FCFF` FRED, `FD00-FDFF` JIM | 1 MHz expansion buses (nothing fitted) |
//! | `FE00-FEFF` SHEILA | the chips: see [`BbcBus::sheila_read`] |
//!
//! ## SHEILA
//! `FE00` 6845 CRTC, `FE08` ACIA, `FE10` serial ULA, `FE20` video ULA, `FE30` ROM select,
//! `FE40` system VIA, `FE60` user VIA, `FE80` 8271 disc controller, `FEC0` ADC.
//!
//! ## Timing
//! Everything in `FC00-FEFF` is on the 1 MHz bus: an access waits for the next 1 MHz boundary and
//! then lasts two 2 MHz ticks, costing the CPU 1 or 2 extra cycles.
//!
//! ## System VIA wiring
//! Port A is the slow data bus (keyboard, sound chip). Port B bits 0-2 address the 8-bit addressable
//! latch and bit 3 is the data written to it: latch 0 = sound write (active low), 3 = keyboard
//! auto-scan enable, 4-5 = screen wrap size, 6/7 = LEDs. PB4/PB5 are the joystick fire buttons (low
//! = pressed). CA1 = vsync (the falling edge, at the *end* of the pulse, is what the MOS's PCR selects), CA2 = keyboard
//! interrupt, CB1 = ADC end of conversion.

use m6502::{Bus, Cpu};

use super::adc::Adc;
use super::disk::DiskImage;
use super::fdc8271::Fdc8271;
use super::keyboard::{self, Keyboard};
use super::sn76489::Sn76489;
use super::tape::{Acia, Tape};
use super::via6522::Via;
use super::video::Video;

pub const RAM_SIZE: usize = 0x8000;
pub const ROM_SIZE: usize = 0x4000;
/// 2 MHz ticks in one 50 Hz PAL frame (312 lines of 64 microseconds).
pub const TICKS_PER_FRAME: u64 = 312 * 64 * 2;

/// Everything on the CPU's bus.
pub struct BbcBus {
    pub ram: Vec<u8>,
    pub os: Vec<u8>,
    pub roms: Vec<Option<Vec<u8>>>,
    pub rom_select: u8,
    pub sysvia: Via,
    pub uservia: Via,
    pub video: Video,
    pub sound: Sn76489,
    pub keyboard: Keyboard,
    pub adc: Adc,
    pub fdc: Fdc8271,
    nmi_edge: bool,
    /// The IRQ line as it stood in the most recent bus cycle before that cycle's access took effect. The
    /// 6502 polls during the cycle before an instruction's last, and an interrupt asserted at any point in
    /// it is taken, even if a write in that very cycle then clears the flag (the dummy write of a DEC on a
    /// timer register, say): see jsbeeb's TestTimings rows 0 and 1.
    irq_seen: bool,
    fdc_nmi_was: bool,
    /// The addressable latch (IC32), bit n = output n.
    pub latch: u8,
    /// Joystick fire buttons: bit 0 = button 0 (PB4), bit 1 = button 1 (PB5). 1 = pressed.
    pub fire: u8,
    /// 2 MHz ticks since power on.
    pub cycles: u64,
    pub acia: Acia,
    pub tape: Tape,
    /// When `Some`, every SHEILA access is recorded as (cycle, address, value, is_write).
    pub io_trace: Option<Vec<(u64, u16, u8, bool)>>,
}

impl BbcBus {
    pub fn new(os: &[u8]) -> Self {
        let mut os_rom = vec![0xFFu8; ROM_SIZE];
        os_rom[..os.len().min(ROM_SIZE)].copy_from_slice(&os[..os.len().min(ROM_SIZE)]);
        let mut bus = BbcBus {
            ram: vec![0; RAM_SIZE],
            os: os_rom,
            roms: vec![None; 16],
            rom_select: 0,
            sysvia: Via::new(),
            uservia: Via::new(),
            video: Video::new(),
            sound: Sn76489::new(44_100.0),
            keyboard: Keyboard::new(),
            adc: Adc::new(),
            fdc: Fdc8271::new(),
            nmi_edge: false,
            irq_seen: false,
            fdc_nmi_was: false,
            latch: 0,
            fire: 0,
            cycles: 0,
            acia: Acia::new(),
            tape: Tape::new(),
            io_trace: None,
        };
        bus.update_system_via_pins();
        bus
    }

    /// Fit a sideways ROM in `slot` (0-15). An 8 KB image is mirrored to fill the 16 KB slot.
    pub fn load_rom(&mut self, slot: usize, image: &[u8]) {
        let mut rom = vec![0xFFu8; ROM_SIZE];
        if image.len() <= ROM_SIZE / 2 {
            rom[..image.len()].copy_from_slice(image);
            rom[ROM_SIZE / 2..ROM_SIZE / 2 + image.len()].copy_from_slice(image);
        } else {
            let n = image.len().min(ROM_SIZE);
            rom[..n].copy_from_slice(&image[..n]);
        }
        self.roms[slot & 15] = Some(rom);
    }

    // ---- Time -------------------------------------------------------------------------------

    /// Advance every chip by one 2 MHz tick.
    pub fn tick(&mut self) {
        self.cycles += 1;
        if self.cycles & 1 == 0 {
            // The VIA samples CA1 (the 6845's vsync) on its own 1 MHz clock.
            self.sysvia.set_ca1(self.video.vsync_active);
            self.sysvia.tick();
            self.uservia.tick();
            self.fdc.tick();
            let nmi = self.fdc.nmi_asserted();
            if nmi && !self.fdc_nmi_was {
                self.nmi_edge = true;
            }
            self.fdc_nmi_was = nmi;
        }
        self.adc.tick();
        self.sound.tick();
        self.tick_tape();
        if self.video.ula.crtc_fast_clock() || self.cycles & 1 == 0 {
            self.video.tick(&self.ram);
        }
        self.sysvia.set_cb1(self.adc.eoc_level);
        self.sysvia.set_ca2(self.keyboard_interrupt());
    }

    fn tick_tape(&mut self) {
        self.tape.motor = self.acia.motor_on() && self.acia.tape_selected();
        if !self.tape.is_loaded() {
            return;
        }
        if let Some(byte) = self.tape.tick() {
            self.acia.receive(byte);
        }
        self.acia.set_carrier(self.tape.carrier());
    }

    /// Wait for the 1 MHz bus: an odd tick needs one more to line up.
    fn sync_1mhz(&mut self) {
        if self.cycles & 1 == 1 {
            self.tick();
        }
    }

    fn keyboard_interrupt(&self) -> bool {
        if self.latch & 0x08 != 0 {
            self.keyboard.any_key()
        } else {
            self.keyboard
                .any_in_column(self.sysvia.port_a_output() & 0x0F)
        }
    }

    // ---- Port wiring ------------------------------------------------------------------------

    /// Recompute what the outside world presents on the system VIA's input pins.
    pub fn update_system_via_pins(&mut self) {
        let out_a = self.sysvia.port_a_output();
        let code = out_a & 0x7F;
        let pressed = self.keyboard.pressed(code) && self.latch & 0x08 == 0;
        self.sysvia.input_a =
            (code & !self.sysvia.port_a_direction()) | if pressed { 0x80 } else { 0 };
        // Joystick fires are active low on PB4/PB5; PB6/PB7 (speech) read high.
        let mut b = 0xCF;
        if self.fire & 1 == 0 {
            b |= 0x10;
        }
        if self.fire & 2 == 0 {
            b |= 0x20;
        }
        self.sysvia.input_b = b;
    }

    fn write_latch(&mut self, value: u8) {
        let bit = value & 7;
        let data = value & 8 != 0;
        let old = self.latch;
        if data {
            self.latch |= 1 << bit;
        } else {
            self.latch &= !(1 << bit);
        }
        // Sound chip write-enable is active low: the byte on port A is taken on the falling edge.
        if old & 1 != 0 && self.latch & 1 == 0 {
            let byte = self.sysvia.port_a_output();
            self.sound.write(byte);
        }
        let size = (self.latch >> 4) & 3;
        self.video.screen_size = [0x5000, 0x4000, 0x2800, 0x2000][size as usize];
    }

    // ---- SHEILA -----------------------------------------------------------------------------

    pub fn sheila_read(&mut self, addr: u16) -> u8 {
        match addr & 0xFF {
            0x00..=0x07 => {
                if addr & 1 == 1 {
                    self.video.crtc.read_register()
                } else {
                    0
                }
            }
            0x08..=0x0F => self.acia.read(addr),
            0x40..=0x5F => {
                self.update_system_via_pins();
                self.sysvia.read(addr)
            }
            0x60..=0x7F => self.uservia.read(addr),
            0x80..=0x9F => self.fdc.read(addr),
            0xC0..=0xDF => self.adc.read(addr),
            _ => 0xFF,
        }
    }

    pub fn sheila_write(&mut self, addr: u16, value: u8) {
        match addr & 0xFF {
            0x00..=0x07 => {
                if addr & 1 == 0 {
                    self.video.crtc.write_select(value);
                } else {
                    self.video.crtc.write_register(value);
                }
            }
            0x08..=0x0F => self.acia.write(addr, value),
            0x10..=0x17 => self.acia.serial_ula = value,
            0x20..=0x2F => {
                if addr & 1 == 0 {
                    self.video.ula.write_control(value);
                } else {
                    self.video.ula.write_palette(value);
                }
            }
            0x30..=0x3F => self.rom_select = value & 0x0F,
            0x40..=0x5F => {
                self.sysvia.write(addr, value);
                if addr & 0xF == 0 {
                    self.write_latch(value);
                }
                self.update_system_via_pins();
            }
            0x60..=0x7F => self.uservia.write(addr, value),
            0x80..=0x9F => self.fdc.write(addr, value),
            0xC0..=0xDF => self.adc.write(addr, value),
            _ => {}
        }
    }

    /// The byte at `addr` without ticking or side effects (RAM and ROM only; devices read 0xFF).
    pub fn peek(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x7FFF => self.ram[addr as usize],
            0x8000..=0xBFFF => match &self.roms[self.rom_select as usize] {
                Some(rom) => rom[(addr - 0x8000) as usize],
                None => 0xFF,
            },
            0xFC00..=0xFEFF => 0xFF,
            _ => self.os[(addr - 0xC000) as usize],
        }
    }

    /// FRED, JIM and SHEILA: the memory-mapped I/O page.
    fn is_io(addr: u16) -> bool {
        (0xFC00..0xFF00).contains(&addr)
    }

    /// Devices on the 1 MHz bus stretch the CPU cycle (to 2 or 3 ticks, depending on phase): FRED and
    /// JIM, the CRTC, ACIA, serial ULA and STATID (`FE00-FE1F`), both VIAs (`FE40-FE7F`) and the ADC
    /// (`FEC0-FEDF`). The video ULA, ROMSEL, 8271, Econet and the Tube run at 2 MHz.
    /// (BeebWiki, "Cycle stretching"; the Advanced User Guide, p.443.)
    fn is_1mhz(addr: u16) -> bool {
        matches!(addr, 0xFC00..=0xFE1F | 0xFE40..=0xFE7F | 0xFEC0..=0xFEDF)
    }

    pub fn irq_line(&self) -> bool {
        self.sysvia.irq() || self.uservia.irq() || self.acia.irq()
    }
}

impl Bus for BbcBus {
    fn read(&mut self, addr: u16) -> u8 {
        if Self::is_io(addr) {
            let slow = Self::is_1mhz(addr);
            if slow {
                self.sync_1mhz();
            }
            self.tick();
            self.irq_seen = self.irq_line();
            let v = if addr >= 0xFE00 {
                self.sheila_read(addr)
            } else {
                0xFF
            };
            if let Some(t) = self.io_trace.as_mut() {
                t.push((self.cycles, addr, v, false));
            }
            if slow {
                self.tick();
            }
            v
        } else {
            self.tick();
            self.irq_seen = self.irq_line();
            self.peek(addr)
        }
    }

    fn write(&mut self, addr: u16, value: u8) {
        if Self::is_io(addr) {
            let slow = Self::is_1mhz(addr);
            if slow {
                self.sync_1mhz();
            }
            self.tick();
            self.irq_seen = self.irq_line();
            if addr >= 0xFE00 {
                self.sheila_write(addr, value);
            }
            if let Some(t) = self.io_trace.as_mut() {
                t.push((self.cycles, addr, value, true));
            }
            if slow {
                self.tick();
            }
        } else {
            self.tick();
            self.irq_seen = self.irq_line();
            if addr < 0x8000 {
                self.ram[addr as usize] = value;
            }
        }
    }

    fn irq_asserted(&mut self) -> bool {
        self.irq_seen || self.irq_line()
    }

    fn take_nmi_edge(&mut self) -> bool {
        std::mem::take(&mut self.nmi_edge)
    }
}

/// A queued keystroke for the typist.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    code: u8,
    shift: bool,
    /// For a letter: was it typed as upper case? (Whether SHIFT is needed depends on CAPS LOCK.)
    letter_upper: Option<bool>,
}

/// The computer: CPU plus bus, with helpers for running and inspecting it headlessly.
pub struct Bbc {
    pub cpu: Cpu,
    pub bus: BbcBus,
    pub debug: super::debug::Debugger,
    typing: std::collections::VecDeque<Stroke>,
    /// Frames the current stroke has been held / released.
    hold_frames: u32,
    state: TypistState,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TypistState {
    Idle,
    Down(u32),
    Up(u32),
}

/// Frames a typed key stays down, and the gap between keys.
const KEY_DOWN_FRAMES: u32 = 3;
const KEY_UP_FRAMES: u32 = 3;

impl Bbc {
    /// A Model B with the given MOS image, reset and ready to run.
    pub fn new(os: &[u8]) -> Self {
        let mut bbc = Bbc {
            cpu: Cpu::new(),
            bus: BbcBus::new(os),
            debug: Default::default(),
            typing: Default::default(),
            hold_frames: 0,
            state: TypistState::Idle,
        };
        bbc.reset();
        bbc
    }

    /// Choose which 6845 is fitted (default: the Hitachi HD6845).
    pub fn set_crtc_type(&mut self, kind: super::crtc6845::CrtcType) {
        self.bus.video.crtc.set_type(kind);
    }

    pub fn reset(&mut self) {
        self.cpu.reset(&mut self.bus);
    }

    /// The BREAK key: reset the CPU and the chips but keep RAM and the discs (so a program can
    /// survive it, and SHIFT-BREAK can boot the disc).
    pub fn break_reset(&mut self) {
        self.bus.sysvia = Via::new();
        self.bus.uservia = Via::new();
        self.bus.fdc.reset();
        self.bus.acia = Acia::new();
        self.bus.latch = 0;
        self.bus.rom_select = 0;
        self.bus.update_system_via_pins();
        self.typing.clear();
        self.state = TypistState::Idle;
        self.reset();
    }

    /// Run one instruction (or interrupt entry). Returns the CPU cycles it took.
    pub fn step(&mut self) -> u64 {
        self.cpu.step(&mut self.bus)
    }

    /// Run until at least `ticks` 2 MHz ticks have passed.
    pub fn run_ticks(&mut self, ticks: u64) {
        let target = self.bus.cycles + ticks;
        while self.bus.cycles < target {
            self.step();
        }
    }

    /// Run one video frame (until the 6845's vertical sync starts the next).
    pub fn run_frame(&mut self) {
        let start = self.bus.video.frames;
        let mut guard = 0u64;
        while self.bus.video.frames == start {
            self.step();
            guard += 1;
            if guard > 200_000 {
                // No video: fall back to a fixed frame length.
                self.run_ticks(TICKS_PER_FRAME);
                break;
            }
        }
        self.advance_typist();
    }

    pub fn run_frames(&mut self, frames: u32) {
        for _ in 0..frames {
            self.run_frame();
        }
    }

    // ---- Input ------------------------------------------------------------------------------

    pub fn key(&mut self, code: u8, pressed: bool) {
        self.bus.keyboard.set(code, pressed);
    }

    /// Queue text to be typed as key presses (newline = RETURN).
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            if let Some((code, shift)) = keyboard::ascii_to_key(c) {
                self.typing.push_back(Stroke {
                    code,
                    shift,
                    letter_upper: c.is_ascii_alphabetic().then(|| c.is_ascii_uppercase()),
                });
            }
        }
    }

    /// Is the typist still working through queued text?
    pub fn typing(&self) -> bool {
        !self.typing.is_empty() || self.state != TypistState::Idle
    }

    /// Run frames until all queued typing has been delivered (at most `limit` frames).
    pub fn run_until_typed(&mut self, limit: u32) {
        for _ in 0..limit {
            if !self.typing() {
                return;
            }
            self.run_frame();
        }
    }

    fn advance_typist(&mut self) {
        self.hold_frames += 1;
        match self.state {
            TypistState::Idle => {
                if let Some(s) = self.typing.front().copied() {
                    self.bus.keyboard.set(s.code, true);
                    // Caps lock is on while latch bit 6 is low: then SHIFT gives lower case.
                    let caps_on = self.bus.latch & 0x40 == 0;
                    let shift = match s.letter_upper {
                        Some(upper) => upper != caps_on,
                        None => s.shift,
                    };
                    self.bus.keyboard.set(keyboard::SHIFT, shift);
                    self.state = TypistState::Down(KEY_DOWN_FRAMES);
                }
            }
            TypistState::Down(n) => {
                if n <= 1 {
                    if let Some(s) = self.typing.pop_front() {
                        self.bus.keyboard.set(s.code, false);
                        self.bus.keyboard.set(keyboard::SHIFT, false);
                    }
                    self.state = TypistState::Up(KEY_UP_FRAMES);
                } else {
                    self.state = TypistState::Down(n - 1);
                }
            }
            TypistState::Up(n) => {
                self.state = if n <= 1 {
                    TypistState::Idle
                } else {
                    TypistState::Up(n - 1)
                };
            }
        }
    }

    /// Put a disc image in drive 0 or 1. `double_sided` is true for `.dsd` images.
    pub fn insert_disc(
        &mut self,
        drive: usize,
        bytes: Vec<u8>,
        double_sided: bool,
    ) -> Result<(), String> {
        let image = DiskImage::from_bytes(bytes, if double_sided { 2 } else { 1 })?;
        self.bus.fdc.drives[drive & 1] = Some(image);
        Ok(())
    }

    /// Put a cassette (`.uef`, optionally gzip-compressed) in the deck, rewound.
    pub fn insert_tape(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.bus.tape = Tape::from_uef(bytes)?;
        Ok(())
    }

    // ---- Inspection -------------------------------------------------------------------------

    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.peek(addr)
    }

    pub fn peek_word(&self, addr: u16) -> u16 {
        self.peek(addr) as u16 | (self.peek(addr.wrapping_add(1)) as u16) << 8
    }

    pub fn poke(&mut self, addr: u16, value: u8) {
        if (addr as usize) < RAM_SIZE {
            self.bus.ram[addr as usize] = value;
        }
    }

    /// The last completed video frame as `0x00RRGGBB` pixels, `CANVAS_W` wide.
    pub fn framebuffer(&self) -> &[u32] {
        self.bus.video.frame()
    }

    /// A 64-bit FNV-1a hash of the last frame, for golden-picture tests.
    pub fn frame_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for &p in self.framebuffer() {
            for b in p.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    /// The teletext (MODE 7) screen as 25 lines of 40 characters, read from RAM through the 6845's
    /// start address. Control codes show as spaces. Only meaningful in teletext mode.
    pub fn screen_text(&self) -> String {
        let regs = &self.bus.video.crtc.regs;
        let start = ((regs[12] as usize) << 8 | regs[13] as usize) & 0x3FF;
        let mut text = String::new();
        for row in 0..25 {
            let mut line = String::new();
            for col in 0..40 {
                let code = self.bus.ram[0x7C00 | ((start + row * 40 + col) & 0x3FF)] & 0x7F;
                line.push(if (0x20..0x7F).contains(&code) {
                    code as char
                } else {
                    ' '
                });
            }
            text.push_str(line.trim_end());
            text.push('\n');
        }
        text
    }

    /// Does the screen text contain `needle`? Case and runs of white space (including line breaks
    /// and teletext control codes) are ignored.
    pub fn screen_contains(&self, needle: &str) -> bool {
        fn normal(s: &str) -> String {
            s.to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        }
        normal(&self.screen_text()).contains(&normal(needle))
    }
}

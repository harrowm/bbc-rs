//! The cassette interface: a 6850 ACIA at `FE08`, the serial ULA at `FE10` and a tape deck that
//! plays `.uef` files.
//!
//! The BBC records 1200 baud data (8 data bits, no parity, 1 stop bit = 10 bit times, 8.33 ms per
//! byte) as 1200/2400 Hz tones, with a carrier of 2400 Hz before and between blocks. The ACIA's
//! "data carrier detect" input is how the MOS notices the carrier. The deck here works on the
//! decoded level (a UEF file is already a list of carrier, gap and data chunks), so what the ACIA
//! sees is: carrier present or not, and a byte arriving every 8.33 ms.
//!
//! * Serial ULA `FE10` (write only): bit 7 motor on, bit 6 selects RS423 (1) or cassette (0); bits
//!   0-5 are the transmit and receive baud rates (the MOS writes `64` at reset: RS423, motor off).
//! * ACIA `FE08` status/control, `FE09` data. Status: bit 0 receive data full, bit 1 transmit empty,
//!   bit 2 /DCD (set when there is *no* carrier), bit 4 framing error, bit 5 overrun, bit 7 IRQ.
//!
//! UEF chunks understood: `0100`/`0104` data, `0110` carrier, `0111` carrier with dummy byte,
//! `0112` and `0116` gaps. Others are skipped. Files may be gzip compressed.

use std::io::Read;

use serde::{Deserialize, Serialize};

/// 2 MHz ticks to receive one byte at 1200 baud (10 bits).
pub const TICKS_PER_BYTE: u64 = 2_000_000 * 10 / 1200;
/// Ticks per carrier "cycle" of UEF's `0110` chunk (one cycle of 2400 Hz).
const TICKS_PER_CYCLE: u64 = 2_000_000 / 2400;
/// Silence before the first chunk: a quarter of a second.
const LEAD_IN_TICKS: u64 = 500_000;
/// Spin-up time after the motor is switched on: 2 ms.
const SPIN_UP_TICKS: u64 = 4_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Chunk {
    Carrier(u64),
    Gap(u64),
    Byte(u8),
}

/// A tape and the deck that plays it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tape {
    chunks: Vec<Chunk>,
    position: usize,
    remaining: u64,
    pub motor: bool,
    carrier: bool,
    was_motor: bool,
    /// Ticks of motor spin-up left: the carrier detector sees noise, so the ACIA gets a clean
    /// carrier-lost edge when the real signal starts.
    spin_up: u64,
}

impl Tape {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load a `.uef` (plain or gzip-compressed).
    pub fn from_uef(bytes: &[u8]) -> Result<Self, String> {
        let data = if bytes.starts_with(&[0x1F, 0x8B]) {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(bytes)
                .read_to_end(&mut out)
                .map_err(|e| format!("bad gzip: {e}"))?;
            out
        } else {
            bytes.to_vec()
        };
        if !data.starts_with(b"UEF File!\0") || data.len() < 12 {
            return Err("not a UEF file".into());
        }
        // The MOS waits to see *no* carrier before it looks for carrier, so a tape that starts
        // straight into tone would never be found: give every tape a short silent lead-in, as
        // the motor spinning up would.
        let mut chunks = vec![Chunk::Gap(LEAD_IN_TICKS)];
        let mut at = 12;
        while at + 6 <= data.len() {
            let id = u16::from_le_bytes([data[at], data[at + 1]]);
            let len = u32::from_le_bytes([data[at + 2], data[at + 3], data[at + 4], data[at + 5]])
                as usize;
            at += 6;
            if at + len > data.len() {
                return Err("truncated UEF chunk".into());
            }
            let body = &data[at..at + len];
            at += len;
            match id {
                0x0100 => chunks.extend(body.iter().map(|&b| Chunk::Byte(b))),
                0x0104 if len > 3 => chunks.extend(body[3..].iter().map(|&b| Chunk::Byte(b))),
                0x0110 if len >= 2 => chunks.push(Chunk::Carrier(
                    u16::from_le_bytes([body[0], body[1]]) as u64 * TICKS_PER_CYCLE,
                )),
                0x0111 if len >= 4 => {
                    chunks.push(Chunk::Carrier(
                        u16::from_le_bytes([body[0], body[1]]) as u64 * TICKS_PER_CYCLE,
                    ));
                    chunks.push(Chunk::Byte(0xAA));
                    chunks.push(Chunk::Carrier(
                        u16::from_le_bytes([body[2], body[3]]) as u64 * TICKS_PER_CYCLE,
                    ));
                }
                0x0112 if len >= 2 => chunks.push(Chunk::Gap(
                    u16::from_le_bytes([body[0], body[1]]) as u64 * TICKS_PER_CYCLE,
                )),
                0x0116 if len >= 4 => {
                    let secs =
                        f32::from_le_bytes([body[0], body[1], body[2], body[3]]).max(0.0) as f64;
                    chunks.push(Chunk::Gap((secs * 2_000_000.0) as u64));
                }
                _ => {}
            }
        }
        Ok(Tape::from_chunks(chunks))
    }

    pub fn from_chunks(chunks: Vec<Chunk>) -> Self {
        let mut tape = Tape {
            chunks,
            ..Default::default()
        };
        tape.rewind();
        tape
    }

    pub fn rewind(&mut self) {
        self.position = 0;
        self.carrier = false;
        self.remaining = 0;
        self.load_chunk();
    }

    pub fn is_loaded(&self) -> bool {
        !self.chunks.is_empty()
    }

    pub fn at_end(&self) -> bool {
        self.position >= self.chunks.len()
    }

    /// Chunks played so far, for progress display.
    pub fn position(&self) -> (usize, usize) {
        (self.position, self.chunks.len())
    }

    /// Is there carrier tone on the tape right now?
    pub fn carrier(&self) -> bool {
        self.motor && (self.spin_up > 0 || self.carrier)
    }

    fn load_chunk(&mut self) {
        match self.chunks.get(self.position) {
            Some(Chunk::Carrier(t)) => {
                self.carrier = true;
                self.remaining = *t;
            }
            Some(Chunk::Gap(t)) => {
                self.carrier = false;
                self.remaining = *t;
            }
            Some(Chunk::Byte(_)) => {
                self.carrier = true; // data is on top of the carrier as far as DCD goes
                self.remaining = TICKS_PER_BYTE;
            }
            None => {
                self.carrier = false;
                self.remaining = 0;
            }
        }
    }

    /// Advance one 2 MHz tick. Returns a byte when one has just finished arriving.
    pub fn tick(&mut self) -> Option<u8> {
        if !self.motor {
            self.was_motor = false;
            return None;
        }
        if !self.was_motor {
            self.was_motor = true;
            self.spin_up = SPIN_UP_TICKS;
        }
        if self.spin_up > 0 {
            self.spin_up -= 1;
            return None;
        }
        if self.at_end() {
            return None;
        }
        self.remaining = self.remaining.saturating_sub(1);
        if self.remaining > 0 {
            return None;
        }
        let finished = self.chunks[self.position];
        self.position += 1;
        self.load_chunk();
        match finished {
            Chunk::Byte(b) => Some(b),
            _ => None,
        }
    }
}

/// The 6850 ACIA.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Acia {
    control: u8,
    rx_data: u8,
    rx_full: bool,
    overrun: bool,
    /// /DCD input: true when there is no carrier.
    dcd_high: bool,
    dcd_irq: bool,
    status_read_since_dcd: bool,
    /// The serial ULA control register.
    pub serial_ula: u8,
}

impl Default for Acia {
    fn default() -> Self {
        Self::new()
    }
}

impl Acia {
    pub fn new() -> Self {
        Acia {
            control: 0,
            rx_data: 0,
            rx_full: false,
            overrun: false,
            dcd_high: true,
            dcd_irq: false,
            status_read_since_dcd: false,
            serial_ula: 0,
        }
    }

    /// Is the cassette motor on and the deck connected (rather than RS423)?
    pub fn tape_selected(&self) -> bool {
        self.serial_ula & 0x40 == 0
    }

    pub fn motor_on(&self) -> bool {
        self.serial_ula & 0x80 != 0
    }

    fn rx_irq_enabled(&self) -> bool {
        self.control & 0x80 != 0
    }

    pub fn irq(&self) -> bool {
        self.rx_irq_enabled() && (self.rx_full || self.overrun || self.dcd_irq)
    }

    /// The tape deck tells the ACIA whether it sees carrier.
    pub fn set_carrier(&mut self, carrier: bool) {
        let high = !carrier;
        if high && !self.dcd_high {
            self.dcd_irq = true;
            self.status_read_since_dcd = false;
        }
        self.dcd_high = high;
    }

    /// A byte arrives from the tape.
    pub fn receive(&mut self, byte: u8) {
        if self.control & 3 == 3 {
            return; // held in master reset
        }
        if self.rx_full {
            self.overrun = true;
        } else {
            self.rx_data = byte;
            self.rx_full = true;
        }
    }

    pub fn read(&mut self, addr: u16) -> u8 {
        if addr & 1 == 0 {
            let mut s = 0x02; // transmitter always empty
            if self.rx_full {
                s |= 0x01;
            }
            if self.dcd_high {
                s |= 0x04;
            }
            if self.overrun {
                s |= 0x20;
            }
            if self.irq() {
                s |= 0x80;
            }
            self.status_read_since_dcd = true;
            s
        } else {
            let v = self.rx_data;
            self.rx_full = false;
            self.overrun = false;
            if self.status_read_since_dcd {
                self.dcd_irq = false;
            }
            v
        }
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        if addr & 1 == 0 {
            self.control = value;
            if value & 3 == 3 {
                self.rx_full = false;
                self.overrun = false;
                self.dcd_irq = false;
            }
        }
        // Writes to the data register (transmit) go nowhere: we have no recording deck.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uef(chunks: &[(u16, Vec<u8>)]) -> Vec<u8> {
        let mut v = b"UEF File!\0".to_vec();
        v.extend([10, 0]);
        for (id, body) in chunks {
            v.extend(id.to_le_bytes());
            v.extend((body.len() as u32).to_le_bytes());
            v.extend(body);
        }
        v
    }

    #[test]
    fn uef_chunks_become_carrier_gap_and_bytes() {
        let file = uef(&[
            (0x0110, vec![0x10, 0x00]),
            (0x0100, vec![1, 2, 3]),
            (0x0112, vec![0x20, 0x00]),
            (0x0116, vec![0, 0, 0x80, 0x3F]), // 1.0 s
            (0x0111, vec![1, 0, 2, 0]),
            (0x0104, vec![8, b'N', 1, 9]),
            (0x9999, vec![1, 2]),
        ]);
        let t = Tape::from_uef(&file).unwrap();
        assert_eq!(t.chunks[0], Chunk::Gap(LEAD_IN_TICKS));
        assert_eq!(t.chunks[1], Chunk::Carrier(16 * TICKS_PER_CYCLE));
        assert_eq!(
            &t.chunks[2..5],
            &[Chunk::Byte(1), Chunk::Byte(2), Chunk::Byte(3)]
        );
        assert_eq!(t.chunks[5], Chunk::Gap(32 * TICKS_PER_CYCLE));
        assert_eq!(t.chunks[6], Chunk::Gap(2_000_000));
        assert_eq!(t.chunks[8], Chunk::Byte(0xAA));
        assert_eq!(t.chunks[10], Chunk::Byte(9));
        assert_eq!(t.chunks.len(), 11);
    }

    #[test]
    fn bad_uef_files_are_rejected() {
        assert!(Tape::from_uef(b"nonsense").is_err());
        let mut f = uef(&[(0x0100, vec![1, 2, 3])]);
        f.truncate(f.len() - 1);
        assert!(Tape::from_uef(&f).is_err());
        assert!(Tape::from_uef(&[0x1F, 0x8B, 0, 0]).is_err());
    }

    #[test]
    fn gzip_compressed_uefs_load() {
        use std::io::Write;
        let file = uef(&[(0x0100, vec![7])]);
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&file).unwrap();
        let t = Tape::from_uef(&enc.finish().unwrap()).unwrap();
        assert_eq!(t.chunks, vec![Chunk::Gap(LEAD_IN_TICKS), Chunk::Byte(7)]);
    }

    #[test]
    fn the_deck_delivers_a_byte_every_833_microseconds_only_with_the_motor_on() {
        let mut t = Tape::from_chunks(vec![Chunk::Byte(0x42), Chunk::Byte(0x43)]);
        for _ in 0..1000 {
            assert_eq!(t.tick(), None, "motor off");
        }
        t.motor = true;
        let mut got = vec![];
        let mut ticks = 0;
        for _ in 0..SPIN_UP_TICKS {
            assert_eq!(t.tick(), None);
        }
        while got.len() < 2 {
            ticks += 1;
            if let Some(b) = t.tick() {
                got.push((ticks, b));
            }
        }
        assert_eq!(got[0], (TICKS_PER_BYTE, 0x42));
        assert_eq!(got[1], (2 * TICKS_PER_BYTE, 0x43));
        assert!(t.at_end());
        assert!(!t.carrier());
    }

    #[test]
    fn carrier_is_reported_during_carrier_and_data_but_not_gaps() {
        let mut t = Tape::from_chunks(vec![Chunk::Gap(10), Chunk::Carrier(10), Chunk::Byte(1)]);
        t.motor = true;
        t.tick();
        assert!(t.carrier(), "spin-up noise looks like carrier");
        for _ in 0..SPIN_UP_TICKS + 5 {
            t.tick();
        }
        assert!(!t.carrier(), "then the gap");
        for _ in 0..10 {
            t.tick();
        }
        assert!(t.carrier());
        t.rewind();
        assert!(!t.carrier());
        assert_eq!(t.position(), (0, 3));
    }

    #[test]
    fn acia_status_and_data_registers() {
        let mut a = Acia::new();
        assert_eq!(
            a.read(0) & 0x07,
            0x06,
            "TDRE and no carrier, nothing received"
        );
        a.write(0, 0x16); // 8N1, divide 64, no interrupts
        a.set_carrier(true);
        assert_eq!(a.read(0) & 0x04, 0);
        a.receive(0x55);
        assert_eq!(a.read(0) & 1, 1);
        assert_eq!(a.read(1), 0x55);
        assert_eq!(a.read(0) & 1, 0);
    }

    #[test]
    fn acia_overrun_when_a_byte_is_not_read_in_time() {
        let mut a = Acia::new();
        a.write(0, 0x16);
        a.receive(1);
        a.receive(2);
        assert_ne!(a.read(0) & 0x20, 0);
        assert_eq!(a.read(1), 1, "the first byte is kept");
        assert_eq!(a.read(0) & 0x20, 0, "reading the data clears the overrun");
    }

    #[test]
    fn acia_interrupts_follow_the_enable_bit_and_master_reset() {
        let mut a = Acia::new();
        a.write(0, 0x16);
        a.receive(9);
        assert!(!a.irq(), "receive interrupts not enabled");
        a.write(0, 0x96);
        assert!(a.irq());
        assert_eq!(a.read(0) & 0x80, 0x80);
        a.write(0, 0x03);
        assert!(!a.irq(), "master reset clears the flags");
        a.receive(5);
        assert_eq!(a.read(0) & 1, 0, "nothing is received while in reset");
    }

    #[test]
    fn losing_carrier_interrupts_until_status_and_data_are_read() {
        let mut a = Acia::new();
        a.write(0, 0x96);
        a.set_carrier(true);
        assert!(!a.irq());
        a.set_carrier(false);
        assert!(a.irq());
        a.read(0);
        a.read(1);
        assert!(!a.irq());
    }

    #[test]
    fn serial_ula_bits() {
        let mut a = Acia::new();
        assert!(a.tape_selected() && !a.motor_on());
        a.serial_ula = 0x80;
        assert!(a.motor_on());
        a.serial_ula = 0x64;
        assert!(!a.tape_selected() && !a.motor_on(), "the MOS's reset value");
    }
}

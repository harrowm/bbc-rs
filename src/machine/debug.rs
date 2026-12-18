//! Debugging aids for headless runs: disassembly, breakpoints, an instruction trace and a register
//! dump. None of it costs anything unless used (the trace is off by default).

use std::collections::{HashSet, VecDeque};

use m6502::disasm::disassemble;

use super::Bbc;

/// One traced instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceEntry {
    pub pc: u16,
    pub text: String,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub p: u8,
    /// The sideways ROM paged in at the time (code at `8000-BFFF` depends on it).
    pub rom: u8,
}

/// Breakpoints and the trace ring buffer.
#[derive(Clone, Debug, Default)]
pub struct Debugger {
    pub breakpoints: HashSet<u16>,
    /// `Some(capacity)` while tracing.
    trace_capacity: Option<usize>,
    trace: VecDeque<TraceEntry>,
}

impl Debugger {
    pub fn trace_on(&mut self, capacity: usize) {
        self.trace_capacity = Some(capacity.max(1));
        self.trace.clear();
    }
    pub fn trace_off(&mut self) {
        self.trace_capacity = None;
    }
    pub fn trace(&self) -> impl Iterator<Item = &TraceEntry> {
        self.trace.iter()
    }
}

impl Bbc {
    /// Disassemble the instruction at `addr` (reading memory without side effects).
    /// Returns its text and length in bytes.
    pub fn disassemble(&self, addr: u16) -> (String, u16) {
        let i = disassemble(addr, |a| self.bus.peek(a));
        (i.text, i.length)
    }

    /// A one-line register dump: `PC=E4E1 A=00 X=00 Y=00 SP=FD P=24 [nv-bdIzc]`.
    pub fn registers_text(&self) -> String {
        let r = &self.cpu.regs;
        let flags: String = "NV-BDIZC"
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if r.p & (0x80 >> i) != 0 {
                    c
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        format!(
            "PC={:04X} A={:02X} X={:02X} Y={:02X} SP={:02X} P={:02X} [{flags}]",
            r.pc, r.a, r.x, r.y, r.sp, r.p
        )
    }

    /// Hex dump of `len` bytes from `addr`, 16 per line.
    pub fn hexdump(&self, addr: u16, len: usize) -> String {
        let mut out = String::new();
        for row in (0..len).step_by(16) {
            let base = addr.wrapping_add(row as u16);
            out.push_str(&format!("{base:04X}:"));
            for i in 0..16.min(len - row) {
                out.push_str(&format!(" {:02X}", self.peek(base.wrapping_add(i as u16))));
            }
            out.push('\n');
        }
        out
    }

    /// Execute one instruction, recording it in the trace if tracing, and report whether the next
    /// instruction is at a breakpoint.
    pub fn step_debug(&mut self) -> bool {
        if let Some(cap) = self.debug.trace_capacity {
            let (text, _) = self.disassemble(self.cpu.regs.pc);
            let r = &self.cpu.regs;
            if self.debug.trace.len() >= cap {
                self.debug.trace.pop_front();
            }
            self.debug.trace.push_back(TraceEntry {
                pc: r.pc,
                text,
                a: r.a,
                x: r.x,
                y: r.y,
                sp: r.sp,
                p: r.p,
                rom: self.bus.rom_select,
            });
        }
        self.step();
        self.debug.breakpoints.contains(&self.cpu.regs.pc)
    }

    /// Run until the PC reaches a breakpoint or `max_ticks` have passed. Returns the breakpoint
    /// address, if one was hit.
    pub fn run_to_breakpoint(&mut self, max_ticks: u64) -> Option<u16> {
        let limit = self.bus.cycles + max_ticks;
        while self.bus.cycles < limit {
            if self.step_debug() {
                return Some(self.cpu.regs.pc);
            }
        }
        None
    }

    /// Run until the PC equals `pc` (or `max_ticks` pass). Returns whether it got there.
    pub fn run_to_pc(&mut self, pc: u16, max_ticks: u64) -> bool {
        let had = self.debug.breakpoints.contains(&pc);
        self.debug.breakpoints.insert(pc);
        let hit = self.run_to_breakpoint(max_ticks).is_some();
        if !had {
            self.debug.breakpoints.remove(&pc);
        }
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> Bbc {
        // C000: LDA #$12 ; STA $10 ; INC $10 ; JMP $C007(loop)
        let mut os = vec![0xEA; 0x4000];
        os[..9].copy_from_slice(&[0xA9, 0x12, 0x85, 0x10, 0xE6, 0x10, 0x4C, 0x04, 0xC0]);
        os[0x3FFC] = 0x00;
        os[0x3FFD] = 0xC0;
        Bbc::new(&os)
    }

    #[test]
    fn disassembles_without_side_effects() {
        let bbc = machine();
        assert_eq!(bbc.disassemble(0xC000), ("LDA #$12".to_string(), 2));
        assert_eq!(bbc.disassemble(0xC006), ("JMP $C004".to_string(), 3));
        assert_eq!(bbc.bus.cycles, 7, "only the reset sequence has run");
    }

    #[test]
    fn breakpoints_stop_the_run() {
        let mut bbc = machine();
        bbc.debug.breakpoints.insert(0xC004);
        assert_eq!(bbc.run_to_breakpoint(1000), Some(0xC004));
        assert_eq!(bbc.cpu.regs.a, 0x12);
        assert_eq!(bbc.peek(0x10), 0x12);
        assert_eq!(
            bbc.run_to_breakpoint(1000),
            Some(0xC004),
            "and again after one loop"
        );
        assert_eq!(bbc.peek(0x10), 0x13);
    }

    #[test]
    fn run_to_pc_leaves_no_breakpoint_behind() {
        let mut bbc = machine();
        assert!(bbc.run_to_pc(0xC006, 1000));
        assert!(bbc.debug.breakpoints.is_empty());
        assert!(!bbc.run_to_pc(0x1234, 100));
    }

    #[test]
    fn the_trace_keeps_the_most_recent_instructions() {
        let mut bbc = machine();
        bbc.debug.trace_on(3);
        for _ in 0..10 {
            bbc.step_debug();
        }
        let t: Vec<_> = bbc.debug.trace().collect();
        assert_eq!(t.len(), 3);
        assert!(t[2].pc != t[1].pc);
        bbc.debug.trace_off();
        bbc.step_debug();
        assert_eq!(bbc.debug.trace().count(), 3);
    }

    #[test]
    fn registers_and_memory_dump_are_readable() {
        let mut bbc = machine();
        bbc.step();
        assert!(bbc.registers_text().starts_with("PC=C002 A=12"));
        assert!(
            bbc.registers_text().contains("[nv-bdIzc]"),
            "{}",
            bbc.registers_text()
        );
        bbc.poke(0x20, 0xAB);
        let dump = bbc.hexdump(0x20, 20);
        assert!(dump.starts_with("0020: AB 00"));
        assert_eq!(dump.lines().count(), 2);
    }
}

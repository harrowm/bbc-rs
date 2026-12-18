//! Shared helpers: finding the ROMs and games, and skipping tests when they are absent.
#![allow(dead_code)]
use std::path::PathBuf;

use bbc_rs::machine::Bbc;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Find a file in `dir` whose lower-case name contains every word of `words` (and ends with `ext`).
pub fn find(dir: &str, words: &[&str], ext: &[&str]) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root().join(dir))
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
            words.iter().all(|w| n.contains(w)) && ext.iter().any(|e| n.ends_with(e))
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

pub fn require() -> bool {
    std::env::var("REQUIRE_TEST_DATA").is_ok()
}

/// Print SKIPPED, or fail if the data is required.
pub fn skip(what: &str) {
    if require() {
        panic!("required test data missing: {what}");
    }
    eprintln!("SKIPPED: {what} not found");
}

pub fn os() -> Option<Vec<u8>> {
    std::fs::read(find("roms", &["os"], &[".rom"])?).ok()
}

pub fn basic() -> Option<Vec<u8>> {
    std::fs::read(find("roms", &["basic"], &[".rom"])?).ok()
}

pub fn dfs() -> Option<Vec<u8>> {
    std::fs::read(find("roms", &["dfs"], &[".rom"])?).ok()
}

pub fn disc(words: &[&str]) -> Option<Vec<u8>> {
    std::fs::read(find("disks", words, &[".ssd", ".dsd"])?).ok()
}

/// A Model B with MOS and BASIC (and DFS if present), or None when the ROMs are missing.
pub fn machine() -> Option<Bbc> {
    let os = os()?;
    let mut bbc = Bbc::new(&os);
    bbc.bus.load_rom(15, &basic()?);
    if let Some(d) = dfs() {
        bbc.bus.load_rom(14, &d);
    }
    bbc.reset();
    Some(bbc)
}

/// Run frames until `cond` holds, at most `limit` frames. Returns whether it did.
pub fn run_until(bbc: &mut Bbc, limit: u32, mut cond: impl FnMut(&Bbc) -> bool) -> bool {
    for _ in 0..limit {
        if cond(bbc) {
            return true;
        }
        bbc.run_frame();
    }
    cond(bbc)
}

/// A machine with MOS, BASIC, DFS and the disc in drive 0, or None if anything is missing.
pub fn machine_with_disc(words: &[&str]) -> Option<Bbc> {
    let mut bbc = machine()?;
    let image = disc(words)?;
    bbc.insert_disc(0, image, false).ok()?;
    bbc.run_frames(150);
    Some(bbc)
}

/// Type a line and wait until it has been delivered.
pub fn type_line(bbc: &mut Bbc, text: &str) {
    bbc.type_text(text);
    bbc.run_until_typed(2000);
}

/// Is the picture a graphics mode (not teletext)?
pub fn graphics(bbc: &Bbc) -> bool {
    !bbc.bus.video.ula.teletext()
}

/// Number of pixels of `colour` in the last frame.
pub fn count_colour(bbc: &Bbc, colour: u32) -> usize {
    bbc.framebuffer().iter().filter(|&&p| p == colour).count()
}

/// A very small 6502 assembler for hand-written test ROMs (no labels: use `here()` and `branch_to`).
pub struct Asm {
    pub origin: u16,
    pub code: Vec<u8>,
}

impl Asm {
    pub fn new(origin: u16) -> Self {
        Asm {
            origin,
            code: Vec::new(),
        }
    }
    pub fn here(&self) -> u16 {
        self.origin + self.code.len() as u16
    }
    fn b(&mut self, bytes: &[u8]) -> &mut Self {
        self.code.extend_from_slice(bytes);
        self
    }
    pub fn lda_imm(&mut self, v: u8) -> &mut Self {
        self.b(&[0xA9, v])
    }
    pub fn ldx_imm(&mut self, v: u8) -> &mut Self {
        self.b(&[0xA2, v])
    }
    pub fn lda_abs(&mut self, a: u16) -> &mut Self {
        self.b(&[0xAD, a as u8, (a >> 8) as u8])
    }
    pub fn sta_abs(&mut self, a: u16) -> &mut Self {
        self.b(&[0x8D, a as u8, (a >> 8) as u8])
    }
    pub fn sta_zp(&mut self, a: u8) -> &mut Self {
        self.b(&[0x85, a])
    }
    pub fn inc_zp(&mut self, a: u8) -> &mut Self {
        self.b(&[0xE6, a])
    }
    pub fn jmp(&mut self, a: u16) -> &mut Self {
        self.b(&[0x4C, a as u8, (a >> 8) as u8])
    }
    pub fn sei(&mut self) -> &mut Self {
        self.b(&[0x78])
    }
    pub fn cli(&mut self) -> &mut Self {
        self.b(&[0x58])
    }
    pub fn rti(&mut self) -> &mut Self {
        self.b(&[0x40])
    }
    pub fn nop(&mut self) -> &mut Self {
        self.b(&[0xEA])
    }
    /// `BNE target` (target must be within range).
    pub fn bne(&mut self, target: u16) -> &mut Self {
        let off = target as i32 - (self.here() as i32 + 2);
        self.b(&[0xD0, off as i8 as u8])
    }
    /// An endless `JMP *`.
    pub fn halt(&mut self) -> &mut Self {
        let h = self.here();
        self.jmp(h)
    }
}

/// Build a 16 KB MOS image: `main` at `C000`, `irq` handler at `C800`, reset/IRQ/NMI vectors set.
pub fn test_os(main: &Asm, irq: Option<&Asm>) -> Vec<u8> {
    let mut os = vec![0xEA; 0x4000];
    os[..main.code.len()].copy_from_slice(&main.code);
    if let Some(i) = irq {
        os[0x800..0x800 + i.code.len()].copy_from_slice(&i.code);
    }
    for (addr, target) in [(0x3FFA, 0xC800u16), (0x3FFC, 0xC000), (0x3FFE, 0xC800)] {
        os[addr] = target as u8;
        os[addr + 1] = (target >> 8) as u8;
    }
    os
}

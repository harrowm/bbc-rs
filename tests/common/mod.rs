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

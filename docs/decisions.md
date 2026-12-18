# Decisions
- D1: Licence MIT OR Apache-2.0 (owner's preference for Rust projects). **Open before any publish:** these files began as
  copies from `~/atom-rs` (GPL-2.0-only, "parts adapted from Atomulator"): `machine/via6522.rs` (since heavily
  rewritten), `machine/fdc8271.rs`, `machine/disk.rs` and
  `ui/audio.rs` (the old 6847 `font.rs` has been replaced by CC0 glyph data from Bedstead). They may be relicensed only if they are wholly the owner's own code. Either the owner confirms that,
  or these get clean-room rewrites (8271 from the datasheet; a fresh font). Until then do not publish or tag a release.
  `~/electron-rs` is GPL-3.0-or-later and is read for ideas only; no code copied from it.
- D2: Hardware facts come from the Advanced User Guide and chip datasheets; ROMs are used as oracles. From the
  jsbeeb phase on (2026-12), jsbeeb's source (`cpu.js`, `video.js`, `teletext.js`, its tests and READMEs) was read to
  learn what behaviour its hardware-derived tests expect, and some of our VIA, CRTC and SAA5050 behaviour follows what
  was learnt there; no code was copied. jsbeeb is GPL-3.0, so this is another thing to weigh before going public.
- D3: Tests needing ROMs/games SKIP unless `REQUIRE_TEST_DATA=1`.

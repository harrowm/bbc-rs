# Decisions
- D1: Licence MIT OR Apache-2.0 (owner's preference for Rust projects). Four files began as copies from `~/atom-rs`
  (GPL-2.0-only, "parts adapted from Atomulator"): `machine/via6522.rs`, `machine/fdc8271.rs`, `machine/disk.rs`,
  `ui/audio.rs`. **Resolved 2026-12-19 by rewriting all four** (the old 6847 `font.rs` was replaced earlier by CC0 glyph
  data from Bedstead). Method: each was written afresh from the chip data sheets, the Advanced User Guide, the DFS
  catalogue format and the `cpal` API, with the same public function names where the rest of the code needed them; the
  VIA's finer timing was then tuned against the hardware-derived tests (Seddon, dp111, scarybeasts, TestTimings,
  Irq-Timing). A mechanical check (identical substantive lines against every file in `~/atom-rs`, comments and imports
  ignored) went from 100% / 100% / 100% / 35% to 6% / 20% / 15% / 7%; what remains is function signatures the callers
  need, field names such as `write_protected`, and `cpal` calls. **Limits of this:** the rewriter had seen the old code
  earlier in the same project, so this is a rewrite, not a clean-room in the strict (two-person) sense; and the
  8271 data sheet was not available when it was written; it was supplied afterwards and the code was checked against it
  (verify.md lists what that fixed and what it cannot confirm). If a
  strict clean room matters, have someone who has not seen `atom-rs` re-implement `fdc8271.rs` from the data sheet.
  `~/electron-rs` is GPL-3.0-or-later and is read for ideas only; no code copied.
- D2: Hardware facts come from the Advanced User Guide and chip datasheets; ROMs are used as oracles. From the
  jsbeeb phase on (2026-12), jsbeeb's source (`cpu.js`, `video.js`, `teletext.js`, its tests and READMEs) was read to
  learn what behaviour its hardware-derived tests expect, and some of our VIA, CRTC and SAA5050 behaviour follows what
  was learnt there; no code was copied. jsbeeb is GPL-3.0, so this is another thing to weigh before going public.
- D3: Tests needing ROMs/games SKIP unless `REQUIRE_TEST_DATA=1`.

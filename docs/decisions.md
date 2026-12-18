# Decisions
- D1: Licence GPL-2.0-only, because `via6522.rs` and `fdc8271.rs` are adapted from `~/atom-rs` (GPL-2.0-only).
  `~/electron-rs` is GPL-3.0-or-later and is read for ideas only; no code copied from it.
- D2: Hardware facts come from the Advanced User Guide and chip datasheets; ROMs are used as oracles. No other
  emulator's source is read.
- D3: Tests needing ROMs/games SKIP unless `REQUIRE_TEST_DATA=1`.

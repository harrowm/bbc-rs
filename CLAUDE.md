# bbc-rs: notes for Claude

Cycle-accurate BBC Micro Model B emulator, headless-first. Licence MIT OR Apache-2.0. The files that began as copies from `~/atom-rs` (GPL-2.0-only) were rewritten from specifications (decisions D1); never copy code from `~/atom-rs`, `~/electron-rs` or jsbeeb.
CPU is `m6502` (crates.io; local `~/m6502`), never put CPU code here. Layering: `ui` -> `machine` -> `m6502`.
Plan: `plan.md`. Decisions: `docs/decisions.md`. Unverified facts: `docs/verify.md`. Open work: `docs/todo.md`.

## Commands
cargo is not on PATH: `export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"`
```sh
cargo test --release                       # ~190 tests; ones needing roms/disks print SKIPPED (REQUIRE_TEST_DATA=1 fails them)
cargo fmt --all --check && cargo clippy --all-targets -- -D warnings   # also with --no-default-features (CI)
cargo run --release --bin bbc -- --disc disks/X.ssd --run '*EXEC !BOOT\n'
cargo run --release --example play -- DISC 'TEXT' FRAMES out.ppm       # headless run + PPM screenshot
./scripts/fetch_testdata.sh            # public timing discs into testdata/ext (tests/timing.rs)
./scripts/check_coverage.sh                # per-module floors in coverage-floors.txt (uses the fast tests only)
```
ROMs in `roms/` (`Os12.rom`, `basic2.rom`, `DFS-0.9.rom`), discs in `disks/`, tapes in `tapes/`: all git-ignored.

## Layout
`src/machine/bbc.rs` is the heart: `BbcBus` implements `m6502::Bus` and ticks every chip on every CPU bus cycle (one tick = 2 MHz);
`Bbc` = CPU + bus + typist. One small documented module per chip. `src/snapshot.rs`, `src/ui/` (feature `gui`), `src/bin/bbc.rs`.
Tests: `tests/hardware.rs` (hand-assembled programs, no ROMs), `boot`, `software`, `tape`, `api`, `games` (the three titles).

## Things that were easy to get wrong
- **Keyboard**: the MOS finds keys with a column-at-a-time scan reported through CA2, not only by reading PA7 (see `keyboard.rs`).
  Row 0 (SHIFT, CTRL, links) is excluded from CA2. CAPS LOCK is on at power-up, so the typist uses SHIFT for lower case.
- **Tape**: the MOS must see *no* carrier before carrier; the deck adds a silent lead-in and motor spin-up (see `tape.rs`).
  Serial ULA: bit 7 motor, bit 6 RS423.
- **Video** is drawn per 6845 character clock with the beam position (x from hsync, y from vsync), so Elite's mid-frame
  mode 4 / mode 5 switch works. MODE 7 needs R8 interlace (RA steps by 2) to be 312 lines.
- Game tests need many frames: wait for text with `run_until(...)` rather than fixed counts; Elite's pages need a SPACE each.
- Typing with a key held (e.g. INKEY tests) garbles the typed line through matrix ghosting: type first, then hold.
- `examples/zz_*.rs` are throwaway and git-ignored; delete them before running clippy.

## Working agreements with the owner
- Commit locally as you go; push/tag/publish only when asked. No `cargo publish` without an explicit go-ahead.
- End commits with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`; write messages with `git commit -F file`.
- They/them for people with unstated pronouns. Scratch work in the session scratchpad.

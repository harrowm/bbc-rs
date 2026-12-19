# bbc-rs

A cycle-accurate **BBC Micro Model B** emulator in Rust, built on the [`m6502`](https://crates.io/crates/m6502)
CPU crate. It is **headless first**: the whole machine is a library you can build from ROM bytes, step, type
into and inspect (framebuffer, screen text, memory, CPU, audio samples), which is how it is tested. A window
(`bbc`, egui + cpal) sits on top as an optional feature.

Runs, in the tests: **Elite** (including its mid-frame mode 4 / mode 5 split screen), **Bomber Scramble** and
**Galactic Firebird**, from `.ssd` discs; BASIC programs; saving and loading on disc; loading from `.uef` tape.

## What is emulated

| Part | Notes |
|------|-------|
| 6502 | `m6502` (`Nmos`), every bus cycle ticks the rest of the machine |
| Memory | 32 KB RAM, MOS 1.20, 16 sideways ROM slots, 1 MHz bus wait states for `FC00-FEFF` |
| 6522 VIA x2 | timers, control lines, latching, handshake, shift register; system VIA wires the keyboard, sound, addressable latch, vsync, ADC |
| 6845 CRTC + Video ULA | beam-accurate: pixels are drawn as the beam passes, so mid-frame palette and mode changes land on the right scanline |
| SAA5050 teletext | mode 7: real glyph shapes (Bedstead, CC0) with the chip's diagonal smoothing, all control codes |
| SN76489 | 3 tones + noise, audio samples |
| 8271 FDC | `.ssd` / `.dsd`; read, write, verify, read ID, format, seek; NMI-driven byte transfers at 64 us a byte; a 300 rpm disc, so finding a sector costs the wait for it |
| 6850 ACIA + serial ULA | cassette, `.uef` (plain or gzip) playback |
| uPD7002 ADC | joystick channels and fire buttons |
| Keyboard | full matrix, auto-scan CA2 interrupt, typist (`type_text`) |
| Extras | snapshots (`postcard`), disassembler, breakpoints, instruction trace |

Not emulated: Tube, Econet, speech, light pen, printer/RS423 serial, Model B+/Master, sideways RAM, disc
write timing/protection tricks beyond what the 8271 model does. See `docs/verify.md` for facts taken from memory
that still need checking against hardware.

## Files you need (not included, never published)

| Put in | File |
|--------|------|
| `roms/` | `Os12.rom` (MOS 1.20, 16 KB), `basic2.rom` (BASIC II, 16 KB), `DFS-0.9.rom` (Acorn DFS, 8 KB or 16 KB) |
| `disks/` | `.ssd` / `.dsd` images (the tests look for names containing `elite`, `bomber`, `firebird`) |
| `tapes/` | `.uef` images (optional) |

ROM files are found by name: `os*.rom`, `basic*.rom`, `dfs*.rom`. Tests that need a missing file print
`SKIPPED` and pass; `REQUIRE_TEST_DATA=1` makes them fail.

## Using it

```sh
cargo run --release --bin bbc -- --disc disks/Disc021-EliteD.ssd --run '*EXEC !BOOT\n'
cargo run --release --example boot            # headless boot, prints the screen
cargo run --release --example play -- DISC 'TEXT' FRAMES out.ppm      # headless run + screenshot
cargo run --release --example bench           # speed (about 7x real time on an Apple M-series)
cargo test --release
```

```rust
use bbc_rs::machine::Bbc;
let mut bbc = Bbc::new(&std::fs::read("roms/Os12.rom")?);
bbc.bus.load_rom(15, &std::fs::read("roms/basic2.rom")?);
bbc.reset();
bbc.run_frames(150);
bbc.type_text("PRINT 2+2\n");
bbc.run_until_typed(400);
bbc.run_frames(30);
assert!(bbc.screen_contains("4"));
```

Keys in the window: F1-F10 = f0-f9, F12/Pause = BREAK, End = COPY, Backspace = DELETE; Ctrl/Cmd+O disc,
+T tape, +S PNG screenshot, +P pause, F11 snapshot, Ctrl/Cmd+L load snapshot. Letters and function keys map by
physical position; symbols are typed by what they say.

The menu bar has: **File** (open disc/tape, snapshots, screenshots), **Run** (BREAK, SHIFT+BREAK, power off and
on, pause, speed 0.25x-8x), **Disc** (per drive: insert, new blank, catalogue, write protect, save, eject),
**Tape** (insert, rewind, eject, position), **Sound** (mute), **View** (integer scaling, full screen) and **Help**.
A status bar shows each drive's head track, whether a disc has unsaved changes, the tape position and motor.
Drop a `.ssd`/`.dsd`, `.uef` or `.snap` on the window to load it. The 6845 variant is a command-line option
(`--crtc hd|vl`), not a menu item.

## Testing

Everything runs headlessly. `cargo test --release` runs about 230 tests; those that need ROMs, games or the
public test discs print `SKIPPED` and pass unless `REQUIRE_TEST_DATA=1` is set.

```sh
./scripts/fetch_testdata.sh        # public timing discs into testdata/ext/ (git-ignored, GPL, not redistributed)
REQUIRE_TEST_DATA=1 cargo test --release
```

Against other people's tests (all in `tests/timing.rs` and `tests/teletext.rs`):

| Suite | Result |
|-------|--------|
| Tom Seddon 6502 timing (81 cases, validated on hardware by its author) | all pass |
| dp111 `6502timing`, `6502timing1M` | pass |
| scarybeasts VIA tests (22, labelled real BBC), parsed out of jsbeeb's `via.js` | all pass |
| Talbot-Watkins `TestTimings` against jsbeeb's expected output | 26 of 26 rows (agreement with jsbeeb, not proof about hardware) |
| `RmwX`, `bcdtest` | match jsbeeb |
| jsbeeb teletext hardware disc, T1-T7 (rows 2-23, every column) against real Master 128 captures, plus the 64-field flash cycle | all match; T8 (MODE 4) not asserted |
| jsbeeb CRTC interlace-restarts disc | 13 of 16 rows; the three "gap 1" rows differ from jsbeeb and beebjit (no hardware result exists) |
| `Irq-Timing` (interrupts taken during a fixed loop) | 1069-1070; a real BBC gives about 1068 and jsbeeb 1069-1070 |
| Tom Seddon's 6845-tests (`third_party/6845-tests`, built with `make ssds`), on both chips | `r1=255`, `r1=0`, `r6=0` match his photographs of the HD6845 and VL6845; the other 16 discs run and draw but have no pass/fail rule to check (see below) |

**6845 chip type.** The Hitachi HD6845 is the default; `--crtc vl` (or `Bbc::set_crtc_type`) selects the VLSI
VL6845. They differ in: R1 = 0 (VL shows a column), R1 > R0 (HD hides the last column and neither advances the row
address), R6 = 0 (HD shows one scanline), R4 (VL reads it only in row 0) and the cursor flash counter (HD counts at
R6, VL at R4). Not modelled: the VL cursor oddity in the final column (the author's own logic is still "TBC").

Our own tests: hand-assembled 6502 programs for each chip, MOS boot, BASIC, disc save/load, tape, and the three
games (waiting for on-screen text, then checking the picture). Known deviations are in `docs/verify.md`;
open work is in `docs/todo.md`.

## Layout

```
src/machine/   bbc (bus + Bbc), via6522, crtc6845, videoula, video, saa5050, sn76489, fdc8271, disk,
               tape (ACIA + UEF), adc, keyboard, debug
src/snapshot.rs, src/ui/ (window), src/bin/bbc.rs
tests/         boot, hardware (hand-assembled programs), software, games, tape, api, timing, teletext, crtc_6845
third_party/   6845-tests (GPL-3.0, Python 3 port of its build scripts); see its README
```

## Licence

MIT OR Apache-2.0, at your option (`LICENSE-MIT`, `LICENSE-APACHE`).

**Provenance.** Four files (`via6522.rs`, `fdc8271.rs`, `disk.rs`, `ui/audio.rs`) began as copies from the author's
earlier `atom-rs`, which is GPL-2.0-only. Before release they were rewritten from the chip data sheets, the Advanced
User Guide and the timing test programs (not from the old code) and checked against it for copied lines; see
`docs/decisions.md` D1. Behaviour that the hardware-derived test programs expect was learnt from jsbeeb's tests
(D2); no jsbeeb code is used. `third_party/6845-tests` is Tom Seddon's GPL-3.0 test suite and is not part of the
published crate. The ROMs, discs and tapes you supply are your own.

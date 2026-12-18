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
| 8271 FDC | `.ssd` / `.dsd`, reads, writes, seeks, NMI-driven transfers (adapted from `atom-rs`) |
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
+T tape, +P pause, F11 snapshot, Ctrl/Cmd+L load snapshot. Mapping is by physical key position.

## Layout

```
src/machine/   bbc (bus + Bbc), via6522, crtc6845, videoula, video, saa5050, sn76489, fdc8271, disk,
               tape (ACIA + UEF), adc, keyboard, debug
src/snapshot.rs, src/ui/ (window), src/bin/bbc.rs
tests/         boot, hardware (hand-assembled programs), software, games, tape, api
```

## Licence

MIT OR Apache-2.0, at your option (`LICENSE-MIT`, `LICENSE-APACHE`).

**Provenance caveat before publishing:** `via6522.rs`, `fdc8271.rs`, `disk.rs` and `ui/audio.rs` started as
copies from the owner's `atom-rs`, which is GPL-2.0-only and says parts were adapted from Atomulator. See
`docs/decisions.md` D1.

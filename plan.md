# BBC Micro Emulator in Rust: Plan

> **Status (2026-12-18): M0-M10 are done.** Elite (loads, launches, flies, split screen), Bomber Scramble and
> Galactic Firebird run from the supplied `.ssd` images; tape loading from `.uef` works; the window, snapshots and
> debugger exist. Open items are in `docs/verify.md` (facts to check against hardware) and `docs/todo.md`.

Headless-first, cycle-accurate BBC Micro Model B on the `m6502` crate. Must run Elite, Galactic Firebird
and Galactic Bomber. Readability over cleverness; every module has a doc comment naming the hardware it models.

## Requirements
- Core library has no GUI/audio/filesystem dependency: build a machine from bytes, step it, inspect framebuffer,
  memory, CPU state, audio samples. GUI (eframe/cpal) is an optional feature added last.
- Model B: 32K RAM, 2 MHz 6502 (`m6502::Nmos`), MOS 1.20, BASIC II, DFS + 8271 FDC.
- Every CPU bus cycle ticks the rest of the machine (the `m6502::Bus` read/write hooks).
- Licence MIT OR Apache-2.0 (see `docs/decisions.md` D1 for how the files that began in `atom-rs` were replaced).

## Architecture
```
src/lib.rs
src/machine/  mod, bus (decode + per-cycle tick), memory, via6522 (x2), crtc6845, videoula, video,
              saa5050 (teletext), sn76489, fdc8271, disk, keyboard, adc, tape (acia6850), typist, debug
src/snapshot.rs   serde + postcard
src/bin/bbc.rs    GUI (feature "gui")
examples/         headless runners; tests/ integration tests
```
Layering: `ui` -> `machine` -> `m6502`. Timing: one tick = one 2 MHz CPU cycle; 1 MHz devices are clocked every
other tick and stretch the CPU cycle to an even boundary.

## Milestones
| M | Deliverable | Proof |
|---|---|---|
| M0 | Skeleton, CLAUDE.md, scripts, tests green | `cargo test` |
| M1 | Memory map, MOS boots on a bare bus | "BBC Computer 32K" banner in RAM |
| M2 | Two 6522 VIAs, keyboard matrix, 100 Hz tick | BASIC `PRINT 2+2` typed via keys |
| M3 | 6845 CRTC + Video ULA, framebuffer modes 0-6 | golden hashes, split-screen timing tests |
| M4 | SAA5050 teletext (mode 7) | boot screen render |
| M5 | 8271 FDC, SSD/DSD, DFS | `*CAT`, `*RUN` from disc |
| M6 | SN76489 sound, ADC (joystick) | audio buffer tests |
| M7 | Galactic Firebird, Galactic Bomber | game tests |
| M8 | Elite | title, launch, cockpit with mode4/5 split |
| M9 | GUI, snapshots, debugger | playable |
| M10 | Tape / UEF (and maybe B+/Master) | optional |

## Testing
Unit tests per chip from datasheets; headless integration tests (boot, type, screen text, framebuffer hashes);
timing test programs; per-game tests that SKIP when media are absent (`REQUIRE_TEST_DATA=1` makes them fail);
coverage floors per module. Where no real ROM exists, tests use tiny hand-assembled 6502 programs as ROMs.

## Where files go
`roms/os120.rom`, `roms/basic2.rom`, `roms/dfs*.rom`; `disks/*.ssd|dsd`; `tapes/*.uef`; see the README in each.

## Risks
1. Mid-frame mode switching (Elite): needs exact VIA/CRTC phase; video is modelled per cycle from M3.
2. 8271 behaviour used by game loaders. 3. Copy protection / odd loaders. 4. Speed: benchmark early.

## Decisions log
See `docs/decisions.md`.

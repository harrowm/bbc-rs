# Open work

- Interlace: alternate odd/even fields (frames are exactly 312 lines; real mode 7 is 312.5).
- Cursor: the Video ULA's cursor width/segment scheme.
- Tape: recording (SAVE to a `.uef`), UEF chunk types 0113/0114, baud rate other than 1200.
- Disc: write timing and copy-protection tricks; `.dsd` side selection tests with a real double sided image.
- Model B+ / Master 128 (sideways RAM, 65C02 via `m6502::Wdc65C02`).
- Tube, Econet, speech.
- Window: debugger panes, screenshot button, keyboard map editor (see `atom-rs`/`electron-rs` for ideas).
- Speed: about 7x real time headless on Apple silicon; profile the per-tick path if more is wanted.


## jsbeeb's hardware-derived tests (status 2026-12-18)

Run by `tests/timing.rs` (data from `scripts/fetch_testdata.sh`; jsbeeb and dp111 are GPL, fetched, never committed).

| Test | Result |
|---|---|
| Tom Seddon 6502 timing (81 cases) | pass |
| dp111 6502timing, 6502timing1M | pass |
| RmwX, bcdtest | pass |
| scarybeasts VIA tests (22, real-BBC values) | pass (22 of 22) |
| TestTimings (jsbeeb's own expectations) | pass (26 of 26 rows) |
| Irq-Timing | 1069-1070 against ~1068: passes |
| Elite split (our test) | a few us early (no hack any more) |

Next:
1. Elite's split (~3 us early, then half a line per field with interlace): see verify.md. Not to be bodged
   for Elite; the interleaved canvas below is the principled fix.
2. Not applicable, checked 2026-12-18: via.js's "matches beebjit's timing ROM" has no such file at the pinned
   jsbeeb commit; `dram-refresh`, `pixel-grid` and `screen-address` test jsbeeb's own features, not hardware discs.
3. 6845-tests (builds with 64tass + Python 3, run on both chips in CI): only `r1=255`, `r1=0`, `r6=0` have
   photographs to compare; the other 16 discs are smoke tests until someone reads their expected screens.

## CRTC and teletext hardware discs (2026-12-18)
- `interlace-restarts.ssd`: passes except the "gap 1" rows (see verify.md). `tests/timing.rs::crtc_interlace_restarts_field_lengths`.
- `teletext-tests.ssd` T1-T4 pass against the real-Master reference images; T5-T8 unchecked, T2 flashing rows
  depend on flash phase. `tests/teletext.rs`.
- Idea: an interleaved 624-row canvas (field 1 on even rows, field 2 on odd) would reproduce hardware's
  half-line field offset (Elite split, MODE 7 interlace) but changes every y coordinate the tests use.

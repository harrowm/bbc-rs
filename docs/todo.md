# Open work

- Interlace: alternate odd/even fields (frames are exactly 312 lines; real mode 7 is 312.5).
- Cursor: the Video ULA's cursor width/segment scheme.
- Tape: recording (SAVE to a `.uef`), UEF chunk types 0113/0114, baud rate other than 1200.
- Disc: write timing and copy-protection tricks; `.dsd` side selection tests with a real double sided image.
- Model B+ / Master 128 (sideways RAM, 65C02 via `m6502::Wdc65C02`).
- Tube, Econet, speech.
- Window: debugger panes, screenshot button, keyboard map editor (see `atom-rs`/`electron-rs` for ideas).
- Speed: about 7x real time headless on Apple silicon; profile the per-tick path if more is wanted.


## Passing jsbeeb's hardware-derived tests (plan, 2026-12-18)

Status against the Model B tests in jsbeeb's suite (jsbeeb is GPL: fetch, never commit):

| Test | Result |
|---|---|
| Tom Seddon 6502 timing (81 cases) | pass |
| dp111 6502timing and 6502timing1M (DFS discs from dp111/6502Timing) | pass (0 failures) |
| RmwX (`*TIMINGS`, bytes at &100) | pass, exact |
| bcdtest | pass |
| scarybeasts VIA tests (22 BASIC programs in jsbeeb `tests/integration/via.js`, results stated as "REAL BBC") | 17 pass; fail: AC1, AC3, AC6, T23, T.VIA.PB6 |
| TestTimings (`TestTimingsResults`) | 24 of 26 rows; rows 0, 1 fail |
| Irq-Timing (no assertion in jsbeeb; README says ~1068) | ~1200 |
| Elite split (our own test) | a few us early, hidden before by a hack |

Not applicable (Master/65C12/Tube/WD1770/Atom) or not Model B: nops.js, Master variants, tube, wd-fdc.
Not assessed yet: via.js "matches beebjit's timing ROM", `dram-refresh`, `pixel-grid`, `screen-address`
(jsbeeb APIs, would need our own equivalents), `tests/hardware/{crtc-interlace,teletext}` (hardware
reference captures), Dormann functional tests (belong to the m6502 crate), `protection.js` (needs game discs).

Key finding: AC1 passes only if the T1 interrupt flag appears at N+2 clocks (as the real chip shows it to
a register read), yet TestTimings rows needed the flag one clock later. The two disagree, so the extra
flag delay I added compensates for something else: most likely **where the CPU samples the IRQ line
relative to the bus cycle and the VIA tick** (we tick the VIAs on even ticks, before the access; m6502
polls before the last cycle).

Plan:
1. Remove the extra T1 flag delay and make AC1 pass. Then fix the interrupt-sampling model (VIA output
   to CPU poll, within the cycle) until TestTimings rows 0 and 1 pass as well. Check each step against
   AC1-AC7, I1, I2, TestTimings, Seddon, dp111, and Irq-Timing.
2. AC3/AC6: ACR writes at the instant of T1 expiry (the "justhit" case): decide the same-clock
   ordering from the AC tests, which have real-BBC expectations, instead of guessing.
3. T23 and T.VIA.PB6: T2 when frozen and restarted, and PB6 pulse counting (our T2 ignores manually
   induced PB6 pulses wrongly: we never count down by 1 per 2 pulses).
4. Irq-Timing (~18 us per interrupt too slow) and Elite's split (~3 us early) may share a cause with 1;
   re-measure both after 1 and only then decide whether anything is left.
5. Bring everything into `tests/timing.rs`: extend `scripts/fetch_testdata.sh` to fetch dp111's discs and
   `via.js`, and to extract the 22 BASIC programs and expected bytes into `testdata/ext/via/`;
   RmwX, bcdtest and dp111 as plain tests. Known failures are listed so a regression is visible.
6. Later: the beebjit timing ROM check, CRTC interlace and teletext hardware discs.

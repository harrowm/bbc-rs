# Facts to verify against hardware or documentation

Taken from memory of the Advanced User Guide and checked only by the MOS and the three games running.

- Screen size latch bits 4-5: 00 = 20K, 01 = 16K, 10 = 10K, 11 = 8K.
- Teletext addressing is `0x7C00 | (MA & 0x3FF)` regardless of MA13.
- CA1 receives the 6845's vsync directly and the MOS programs PCR=4 (falling edge), so the vsync interrupt
  fires at the *end* of the vsync pulse (2 lines after it starts for Elite). Start-of-vsync made Elite's
  mode 4/5 split 2 lines early (text row corrupted). With the end edge the split is right to within about
  a line: the top border line of the dashboard is drawn white instead of yellow because Elite's palette
  loop (12 writes, about 1.3 lines) finishes a little late. Cause unknown; the T1 value is Elite's 14622.
- `VSYNC_IRQ_DELAY` (26 ticks, `bbc.rs`) is a **calibration**, not a hardware figure: CA1 is raised that
  long after vsync ends so Elite's mode change lands in the blanking after viewport line 231 (needs
  231.5-232.0 lines after vsync start; it was at 231.37). About 1 frame in 500 still glitches by a line.
  The real cause (probably a latency we model slightly short) is unknown.
- The CRTC cursor is drawn as a full inverted character cell when any of ULA bits 5-7 is set; the real
  ULA has a width/segment scheme.
- Interlace (R8 bits 0-1) is approximated: sync-and-video steps RA by 2, but odd/even fields are not
  alternated (frames are exactly 312 lines, not 312.5).
- The keyboard CA2 interrupt: auto-scan reports any key in rows 1-7; manual column scan reports any key in
  rows 1-7 of the column in PA0-3.
- SN76489 noise taps (bits 0 and 3 for white noise) and the 15-bit shift register.
- The 1 MHz bus: an access waits for an even 2 MHz tick then lasts two ticks.
- ADC conversion times (4 ms for 8 bits, 40 ms for 12 bits).
- Tape: the MOS needs to see *no* carrier before carrier (see `tape.rs`); a quarter second of silence and
  2 ms of motor spin-up noise are added to every tape.
- Serial ULA: bit 7 motor, bit 6 RS423 select (the MOS writes `64` at reset).
- 8271 timing is that of the Atom model in `atom-rs`: fixed seek and sector start delays, 64 us per byte.
- Teletext glyphs are Bedstead's SAA5050 bitmaps (CC0) with the chip's diagonal smoothing; the two interlaced
  fields are shown as a 50% blend on one canvas line rather than as real interlace.
- Elite's split ragged at launch: pressing f0 loads the flight code from disc (about 18 KB, frames 30-90 of the
  launch). Each byte raises an NMI every 128 ticks (64 us) and DFS 0.90's NMI handler at `&0D00` runs 20
  instructions (about 72 ticks, over half the CPU), so the vsync and timer interrupts are delayed by up to ~125
  ticks each and the mode change lands anywhere from line 231.8 to 234 instead of a steady 231.8. Checked: one
  NMI and one FE84 read per byte, 128 ticks apart. We believe a real BBC does the same with this DFS, but have
  not compared with hardware. A faster NMI handler (DFS 1.20?) would reduce it.

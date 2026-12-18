# Facts to verify against hardware or documentation

Taken from memory of the Advanced User Guide and checked only by the MOS and the three games running.

- Screen size latch bits 4-5: 00 = 20K, 01 = 16K, 10 = 10K, 11 = 8K.
- Teletext addressing is `0x7C00 | (MA & 0x3FF)` regardless of MA13.
- CA1 receives the 6845's vsync directly and the MOS programs PCR=4 (falling edge), so the vsync interrupt
  fires at the *end* of the vsync pulse (2 lines after it starts for Elite). Start-of-vsync made Elite's
  mode 4/5 split 2 lines early (text row corrupted). With the end edge the split is right to within about
  a line: the top border line of the dashboard is drawn white instead of yellow because Elite's palette
  loop (12 writes, about 1.3 lines) finishes a little late. Cause unknown; the T1 value is Elite's 14622.
- **Elite's split is a few microseconds early.** There is no calibration delay any more (the old
  `VSYNC_IRQ_DELAY` of 26 ticks was removed as a hack). CA1 is simply sampled on the system VIA's 1 MHz
  clock. After the VIA timer fixes below, the mode 4 -> 5 change lands about 3 us (6 ticks) before the
  blanking after viewport line 231: the right border pixels of line 231 and the last few characters of
  separator line 232 are drawn in mode 5 colours. Needing exactly >= 6 ticks of extra latency to look
  right (and 0 ticks being qualitatively wrong) says a real latency is still missing somewhere; not found.
- **VIA timers were checked against jsbeeb's TestTimings expectations** (its own regression data, not
  confirmed as hardware captures) **and Tom Seddon's timing tests** (validated on hardware per their README). Changes that made them pass: after a T1C-H/T2C-H write the counter holds one clock; the T1
  interrupt flag appears one clock after the counter underflows; T1 reloads from its latch on every
  underflow even in one-shot mode; the ADC status bit 6 means "conversion complete" (the MOS 100 Hz
  routine never read results before); only the CRTC, ACIA, serial ULA, STATID, VIAs, ADC and FRED/JIM
  are 1 MHz devices (the video ULA, ROMSEL and 8271 are not stretched).
  Remaining: TestTimings rows 0 and 1 (an interrupt whose flag is set in the same clock as the first
  write of an RMW to T1C-H) and Irq-Timing (we get ~1200 where jsbeeb's README says "a real Beeb gives 1068, 1066, 1072 ish";
  that is ~18 us too much time per interrupt, cause unknown).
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

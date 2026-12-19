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
  Searched 2026-12-19 for a hardware reference and found none for a Model B. The Stardot-derived notes in the
  LLM-compiled "llm-beeb-wiki" (field-timing, beeb-port-kit-hardware-facts, emulators; check against their
  primary sources) say palette, `&FE20` and R8 writes also land *early* on a real Master: about one MODE 2 pixel by
  one owner's eye, a whole character by the jsbeeb maintainer's Master (jsbeeb #1868), and the entry is marked
  unresolved. Those are Master measurements by eye on a CRT, not cycle counts. So the edge Elite depends on is
  not pinned down even for jsbeeb; do not tune ours until a measured Model B (or cycle-exact Master) result exists.
- **VIA timing** is checked against hardware-derived tests: Tom Seddon's 6502 timing tests (81 cases) and
  dp111's 6502timing / 6502timing1M (both validated on hardware per their READMEs), and scarybeasts'
  22 VIA tests (BASIC programs whose real-BBC results are stated in jsbeeb's `via.js`); all pass. What they
  fixed: after a T1C-H/T2C-H write the counter holds one clock; the T1 flag sets N+2 clocks after the
  write; the IRQ output reaches the CPU a clock after the flag but drops at once when it is cleared; a
  access in the same clock the flag sets cannot clear it; switching ACR to one-shot in
  that clock makes that timeout the one shot; T1 reloads from its latch on every underflow even in
  one-shot mode; a change to T2's pulse-counting bit takes effect a clock late; PB6 as the T2 pulse
  counter sees it is our own output when DDRB makes it one; ADC status bit 6 means "conversion
  complete"; only the CRTC, ACIA, serial ULA, STATID, VIAs, ADC and FRED/JIM are 1 MHz devices.
- jsbeeb's **TestTimings** (its own regression data; not shown to be hardware captures) now matches in all
  26 rows, together with all 22 hardware-labelled VIA tests. Two more rules were needed for that: a read of
  T1C-L (as well as a write) cannot clear a T1 flag set in the immediately preceding clock, and the CPU
  takes an interrupt that was asserted at any point in its polling cycle even if a write in that same cycle
  then clears the flag (the dummy write of a DEC on a timer register).
- **Fixed 2026-12-18:** Irq-Timing now gives 1069-1070 (a real Beeb: "1068, 1066, 1072 ish"; jsbeeb 1069-1070). It was
  1200 because of three modelling errors found by tracing the MOS IRQ handler against jsbeeb used as a reference tool:
  ACIA DCD was set whenever there was no carrier (really: a remembered blip after 0.174 s of tone), TDRE was not
  inhibited with RS423 selected and nothing connected (CTS high), and a 12-bit ADC conversion took 40 ms (10 ms).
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
- **8271, checked against the Intel data sheet on 2026-12-19** (the `D8271.pdf` scan, AFN-00223B; the pages were read as images).
  *Confirmed by the data sheet:* every opcode (read `13`, read+deleted `17`, write `0B`, write deleted `0F`, verify `1F`,
  scan `00`/`04`, read ID `1B`, format `23`, seek `29`, read drive status `2C`, specify `35`, write/read special `3A`/`3D`) and
  its parameters; the status register (busy 7, command full 6, parameter full 5, result full 4, INT 3, non-DMA request 2); the
  result byte (completion type bits 4-3, code bits 2-1: late data `0A`, not ready `10`, write protect `12`, sector not found
  `18`); standard versus immediate results; the special-register addresses (`06 12 13 14 17 1A 22 23`, bad tracks `10 11 18 19`);
  the track layout (3125 bytes a track; gap 1 22 bytes, then 310 per sector: ID 7, gap 2 17, data field 259, gap 3 27, gap 4 30)
  at 64 us a byte; E5 as the format fill; "sector not found" after one revolution; the specify step rate and settle time doubled for
  mini-floppies.
  *Fixed by that check:* the Read Drive Status bits (track 0 is bit 1, write protect bit 3; ready 0 bit 2, ready 1 bit 6, as before);
  the search limit (one revolution, not two); the sector positions (first ID 22 bytes after the index, data 25 bytes after its ID).
  *Not in the data sheet, so still unverified:* that the BBC wires drive select to command bits 6 and 7 as drive 0 = `40`,
  drive 1 = `80` (the data sheet only names the SEL1/SEL0 lines) and uses output-port bit 5 (the "optional output") as the side
  select (both follow the DFS, not a document we hold); the head-load, step and settle delays the chip adds itself; that the
  not-ready bits latch until a drive-status read (we report them live); the index pulse (bit 4) and write fault (bit 5), not
  modelled. *Not modelled at all:* scan commands (we return `1E`, a code the data sheet leaves undefined), record lengths
  other than 256 bytes, the 128-byte single-record opcodes (`12 16 0A 0E 1E`), CRC errors, bad tracks (the specify and special
  registers store the values only) and the extra step the chip makes when an ID's track does not match.
- Teletext glyphs are Bedstead's SAA5050 bitmaps (CC0) with the chip's diagonal smoothing; the two interlaced
  fields are shown as a 50% blend on one canvas line rather than as real interlace.
- Elite's split ragged at launch: pressing f0 loads the flight code from disc (about 18 KB, frames 30-90 of the
  launch). Each byte raises an NMI every 128 ticks (64 us) and DFS 0.90's NMI handler at `&0D00` runs 20
  instructions (about 72 ticks, over half the CPU), so the vsync and timer interrupts are delayed by up to ~125
  ticks each and the mode change lands anywhere from line 231.8 to 234 instead of a steady 231.8. Checked: one
  NMI and one FE84 read per byte, 128 ticks apart. We believe a real BBC does the same with this DFS, but have
  not compared with hardware. A faster NMI handler (DFS 1.20?) would reduce it.

## Interlace sync and the Elite split (2026-12-18)

The MOS programs R8 = &01 in modes 0-6 and Elite keeps it, so every mode is in interlace sync: 312.5 lines
per field, 50.00 Hz exactly. We model it as the 6845 datasheet and jsbeeb do: a dummy raster after the frame
that ends on an odd field, and the vsync that starts on an even field half a scanline late at both ends.
Field lengths are now 20000 us (they were 19968). jsbeeb's `crtc-interlace` disc agrees for R8 = 0 and for
R8 = 1 with N = 0 or gap 2 (625 / 626 / 627 / 629 lines per pair of fields). Its "gap 1" rows give 628 in
jsbeeb and beebjit because they count fields from the dummy raster as row R4 + 1; we give 626 / 627 / 629.
Nobody has run that disc on hardware.

Consequence for Elite: its split is timed from the vsync interrupt, which is half a line later in every
second field. On a real TV the second field is also drawn half a line lower, so the split looks the same.
Our canvas has one row per scan line and no half-line offset (the dummy raster is not counted in the
beam's y), so the split lands about half a line earlier in those fields, and the separator or the right
border pixel of the line above can flicker at 25 Hz. A canvas with both fields interleaved (624 rows) would
show it as hardware does; not done.

The teletext hardware disc (`teletext-tests.ssd`, T1-T4) now matches jsbeeb's real-Master reference images
(see `tests/teletext.rs`): Hold Graphics repeats the held mosaic in its own separated/contiguous style,
set-at versus set-after codes, double-height pairs blank normal-height cells on the lower row, and a size
change forgets the held mosaic. T5-T8 are not asserted (glyph shapes, flash phase, row edges, MODE 4 start).

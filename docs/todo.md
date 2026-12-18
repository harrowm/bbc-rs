# Open work

- Interlace: alternate odd/even fields (frames are exactly 312 lines; real mode 7 is 312.5).
- Teletext: real SAA5050 glyph shapes (needs the character ROM, which we do not have); lower case.
- Cursor: the Video ULA's cursor width/segment scheme.
- Tape: recording (SAVE to a `.uef`), UEF chunk types 0113/0114, baud rate other than 1200.
- Disc: write timing and copy-protection tricks; `.dsd` side selection tests with a real double sided image.
- Model B+ / Master 128 (sideways RAM, 65C02 via `m6502::Wdc65C02`).
- Tube, Econet, speech.
- Window: debugger panes, screenshot button, keyboard map editor (see `atom-rs`/`electron-rs` for ideas).
- Speed: about 7x real time headless on Apple silicon; profile the per-tick path if more is wanted.

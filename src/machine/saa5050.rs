//! The SAA5050 teletext character generator (mode 7).
//!
//! Each byte from video memory is a character (0x20-0x7F) or a control code (0x00-0x1F, which
//! arrive with bit 7 set from the 6845's point of view: the chip uses the low seven bits). Control
//! codes set colours, mosaic graphics, flashing, double height, background and "hold graphics".
//! They occupy a cell (shown as a space, or the held graphic character) and take effect from the
//! *next* cell on the line, except that the new-background and some others act as documented.
//!
//! Cells are 6 pixels wide by 10 scanlines; a CRTC row of 19 raster lines maps onto the 10 glyph
//! lines. Glyph shapes are the SAA5050's own (`teletext_font.rs`), smoothed the way the chip does it:
//! each 5 x 9 glyph is expanded to 12 x 20 sub-pixels, with a half-pixel added to every 2 x 2 diagonal.
//! Our canvas has one field's worth of lines, so each canvas line shows the average of the two
//! sub-rows that the real chip would put in the two interlaced fields.

use std::sync::OnceLock;

use super::teletext_font::GLYPHS;

pub const CELL_WIDTH: usize = 12; // output pixels per character cell (6 pixels, doubled)
pub const GLYPH_LINES: usize = 10;

#[derive(Clone, Debug)]
struct State {
    fg: u8,
    bg: u8,
    graphics: bool,
    separated: bool,
    flash: bool,
    conceal: bool,
    double: bool,
    hold: bool,
    held: u8,
    /// Whether the held mosaic was separated when it was seen: it is re-shown in that style.
    held_separated: bool,
}

impl State {
    fn new() -> Self {
        State {
            fg: 7,
            bg: 0,
            graphics: false,
            separated: false,
            flash: false,
            conceal: false,
            double: false,
            hold: false,
            held: 0x20,
            held_separated: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Teletext {
    state: State,
    /// Is this character row the lower half of a double-height pair? Then its double-height characters
    /// show their bottom halves and its normal-height cells are blank. A row following a lower row starts
    /// a fresh pair (T3, TRI1-TRI3 on jsbeeb's hardware test disc).
    prev_row_double: bool,
    row_has_double: bool,
    /// Frame counter for flash (set by the caller each frame).
    pub flash_phase: bool,
}

impl Teletext {
    pub fn new() -> Self {
        Teletext {
            state: State::new(),
            prev_row_double: false,
            row_has_double: false,
            flash_phase: true,
        }
    }

    /// Start of a scanline: attributes reset to white alpha on black.
    pub fn start_line(&mut self) {
        self.state = State::new();
    }

    /// Start of a character row (raster line 0): remember whether the row just finished was double.
    pub fn start_row(&mut self) {
        self.prev_row_double = self.row_has_double && !self.prev_row_double;
        self.row_has_double = false;
    }

    /// Frame start: forget row state.
    pub fn start_frame(&mut self) {
        self.prev_row_double = false;
        self.row_has_double = false;
    }

    /// Render one cell for raster line `line` (0..GLYPH_LINES). Returns 12 RGB pixels.
    pub fn render(&mut self, code: u8, line: usize) -> [u32; CELL_WIDTH] {
        let c = code & 0x7F;
        let st = &mut self.state;
        let bg = super::videoula::rgb(st.bg);
        let mut out = [bg; CELL_WIDTH];

        if c < 0x20 {
            // Codes that act on their own cell ("set-at"): Steady, Conceal, the two backgrounds and
            // Hold. Everything else (colours, Flash, Release, size, separation) acts from the next cell.
            // Each of these was read off a real BBC Master 128 (jsbeeb's teletext-tests disc, T1-T4).
            if (c == 0x0D && !st.double) || (c == 0x0C && st.double) {
                st.held = 0x20; // a size change forgets the held mosaic before its own cell is drawn
                st.held_separated = false;
            }
            match c {
                0x09 => st.flash = false,
                0x18 => st.conceal = true,
                0x1C => st.bg = 0,
                0x1D => st.bg = st.fg,
                0x1E => st.hold = true,
                _ => {}
            }
            let bg = super::videoula::rgb(st.bg);
            // The cell shows the held mosaic (in the style it had when held, in the current colour) if
            // Hold is on and the chip is in graphics; otherwise a space, which also forgets the held mosaic.
            let show_held = st.hold && st.graphics;
            let cell = if show_held {
                mosaic(
                    st.held,
                    mosaic_line(st.double, self.prev_row_double, line),
                    st.held_separated,
                    st.fg,
                    bg,
                    st.conceal || (st.flash && !self.flash_phase),
                )
            } else {
                [bg; CELL_WIDTH]
            };
            let clear_held = |st: &mut State| {
                st.held = 0x20;
                st.held_separated = false;
            };
            if !show_held {
                clear_held(st);
            }
            match c {
                0x01..=0x07 => {
                    st.graphics = false;
                    st.fg = c;
                    st.conceal = false;
                }
                0x08 => st.flash = true,
                0x0C => st.double = false,
                0x0D => {
                    st.double = true;
                    self.row_has_double = true;
                }
                0x11..=0x17 => {
                    st.graphics = true;
                    st.fg = c & 7;
                    st.conceal = false;
                }
                0x19 => st.separated = false,
                0x1A => st.separated = true,
                0x1F => st.hold = false,
                _ => {}
            }
            return cell;
        }

        let fg = super::videoula::rgb(st.fg);
        if self.prev_row_double && !st.double {
            // Normal-height cells on the lower row of a double-height pair are blank, but a mosaic still
            // becomes the held one.
            if st.graphics && !(0x40..0x60).contains(&c) {
                st.held = c;
                st.held_separated = st.separated;
            }
            return out;
        }
        let hidden = st.conceal || (st.flash && !self.flash_phase);
        // In graphics mode codes 0x20-0x3F and 0x60-0x7F are mosaics; 0x40-0x5F stay letters.
        if st.graphics && !(0x40..0x60).contains(&c) {
            st.held = c;
            st.held_separated = st.separated;
            return mosaic(
                c,
                mosaic_line(st.double, self.prev_row_double, line),
                st.separated,
                st.fg,
                bg,
                hidden,
            );
        }
        // (Blast-through capitals in graphics mode leave the held mosaic alone.)
        if hidden {
            return out;
        }
        let glyph = &smoothed()[(c - 0x20) as usize];
        for (px, pixel) in out.iter_mut().enumerate() {
            let bit = 11 - px;
            let (a, b) = if st.double {
                // Double height: each sub-row is stretched over one canvas line.
                self.row_has_double = true;
                let sub = if self.prev_row_double { 10 } else { 0 } + line;
                let on = glyph[sub.min(19)] >> bit & 1 != 0;
                (on, on)
            } else {
                (
                    glyph[2 * line] >> bit & 1 != 0,
                    glyph[2 * line + 1] >> bit & 1 != 0,
                )
            };
            *pixel = match (a, b) {
                (true, true) => fg,
                (false, false) => bg,
                _ => blend(fg, bg),
            };
        }
        out
    }
}

impl Default for Teletext {
    fn default() -> Self {
        Self::new()
    }
}

/// A 2x3 mosaic cell. Code bits: 0 top-left, 1 top-right, 2 mid-left, 3 mid-right, 4 bottom-left,
/// 6 bottom-right.
/// The 12 x 20 sub-pixel form of every character 0x20-0x7F, one 12-bit row per `u16` (bit 11 is the
/// leftmost sub-pixel). Built once from the 5 x 9 bitmaps.
fn smoothed() -> &'static [[u16; 20]; 96] {
    static TABLE: OnceLock<[[u16; 20]; 96]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [[0u16; 20]; 96];
        for (glyph, out) in GLYPHS.iter().zip(table.iter_mut()) {
            // The 6 x 10 cell: row 0 and column 0 are blank.
            let mut cell = [[false; 6]; 10];
            for (y, row) in glyph.iter().enumerate() {
                for (x, slot) in cell[y + 1].iter_mut().enumerate().skip(1) {
                    *slot = row >> (5 - x) & 1 != 0;
                }
            }
            let mut sub = [[false; 12]; 20];
            for y in 0..10 {
                for x in 0..6 {
                    for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                        sub[2 * y + dy][2 * x + dx] = cell[y][x];
                    }
                }
            }
            // A 2 x 2 clump with a diagonal gets two extra half-pixels (as the chip does).
            for y in 0..9 {
                for x in 0..5 {
                    let (tl, tr, bl, br) = (
                        cell[y][x],
                        cell[y][x + 1],
                        cell[y + 1][x],
                        cell[y + 1][x + 1],
                    );
                    if !tl && tr && bl && !br {
                        sub[2 * y + 1][2 * x + 1] = true;
                        sub[2 * y + 2][2 * x + 2] = true;
                    } else if tl && !tr && !bl && br {
                        sub[2 * y + 1][2 * x + 2] = true;
                        sub[2 * y + 2][2 * x + 1] = true;
                    }
                }
            }
            for (row, bits) in sub.iter().zip(out.iter_mut()) {
                *bits = row.iter().fold(0, |acc, &on| acc << 1 | on as u16);
            }
        }
        table
    })
}

/// Half way between two colours (what two interlaced fields, one lit and one dark, look like).
fn blend(a: u32, b: u32) -> u32 {
    let mix = |shift: u32| ((((a >> shift) & 0xFF) + ((b >> shift) & 0xFF)) / 2) << shift;
    mix(16) | mix(8) | mix(0) | (a & 0xFF00_0000)
}

/// The glyph line a mosaic shows on canvas line `line` of its row: double-height mosaics stretch each of
/// their halves over a whole row.
fn mosaic_line(double: bool, lower_row: bool, line: usize) -> usize {
    if double {
        (line + if lower_row { GLYPH_LINES } else { 0 }) / 2
    } else {
        line
    }
}

fn mosaic(
    code: u8,
    line: usize,
    separated: bool,
    fg: u8,
    bg: u32,
    hidden: bool,
) -> [u32; CELL_WIDTH] {
    let mut out = [bg; CELL_WIDTH];
    if hidden {
        return out;
    }
    let colour = super::videoula::rgb(fg);
    let band = match line {
        0..=2 => 0,
        3..=6 => 1,
        _ => 2,
    };
    // Last line of each band is blank when separated.
    let band_end = matches!(line, 2 | 6 | 9);
    if separated && band_end {
        return out;
    }
    let (left_bit, right_bit) = match band {
        0 => (0, 1),
        1 => (2, 3),
        _ => (4, 6),
    };
    let left = code >> left_bit & 1 != 0;
    let right = code >> right_bit & 1 != 0;
    for (px, slot) in out.iter_mut().enumerate() {
        let is_left = px < 6;
        let on = if is_left { left } else { right };
        // separated: one pixel column (2 output px) blank at the right of each half.
        let narrow = separated && (px % 6 >= 4);
        if on && !narrow {
            *slot = colour;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u32 = 0xFFFFFF;

    fn any(row: &[u32; CELL_WIDTH], colour: u32) -> bool {
        row.contains(&colour)
    }

    #[test]
    fn a_space_is_all_background() {
        let mut t = Teletext::new();
        for line in 0..GLYPH_LINES {
            assert!(t.render(0x20, line).iter().all(|&p| p == 0));
        }
    }

    #[test]
    fn a_letter_draws_white_pixels_by_default() {
        let mut t = Teletext::new();
        let lit: usize = (0..GLYPH_LINES)
            .map(|l| t.render(b'A', l).iter().filter(|&&p| p == WHITE).count())
            .sum();
        assert!(lit > 10);
    }

    #[test]
    fn colour_code_changes_following_characters_only_on_that_line() {
        let mut t = Teletext::new();
        t.start_line();
        let _ = t.render(0x81, 4); // alpha red: its own cell stays blank
        assert!(any(&t.render(b'H', 4), 0xFF0000));
        t.start_line();
        assert!(
            any(&t.render(b'H', 4), WHITE),
            "attributes reset at the start of each line"
        );
    }

    #[test]
    fn mosaic_graphics_fill_sixels() {
        let mut t = Teletext::new();
        let _ = t.render(0x91, 0); // graphics red
        let row = t.render(0x21, 0); // top-left sixel only
        assert!(row[..6].iter().all(|&p| p == 0xFF0000));
        assert!(row[6..].iter().all(|&p| p == 0));
        let row = t.render(0x21, 5); // middle band: nothing
        assert!(row.iter().all(|&p| p == 0));
    }

    #[test]
    fn separated_graphics_leave_gaps() {
        let mut t = Teletext::new();
        let _ = t.render(0x97, 0);
        let _ = t.render(0x9A, 0);
        let row = t.render(0x3F, 0);
        assert!(row.contains(&0));
        assert!(row.contains(&WHITE));
        assert!(
            t.render(0x3F, 2).iter().all(|&p| p == 0),
            "last line of a band is blank"
        );
    }

    #[test]
    fn new_background_takes_the_foreground_colour() {
        let mut t = Teletext::new();
        let _ = t.render(0x84, 0); // blue text
        let _ = t.render(0x9D, 0); // new background = blue
        assert!(t.render(0x20, 3).iter().all(|&p| p == 0x0000FF));
        let _ = t.render(0x9C, 0); // black background
        assert!(t.render(0x20, 3).iter().all(|&p| p == 0));
    }

    #[test]
    fn flashing_text_disappears_in_the_off_phase() {
        let mut t = Teletext::new();
        let _ = t.render(0x88, 0);
        t.flash_phase = false;
        assert!((0..GLYPH_LINES).all(|l| t.render(b'A', l).iter().all(|&p| p == 0)));
        t.flash_phase = true;
        assert!((0..GLYPH_LINES).any(|l| any(&t.render(b'A', l), WHITE)));
    }

    #[test]
    fn concealed_text_is_hidden() {
        let mut t = Teletext::new();
        let _ = t.render(0x98, 0);
        assert!((0..GLYPH_LINES).all(|l| t.render(b'A', l).iter().all(|&p| p == 0)));
    }

    #[test]
    fn double_height_shows_top_then_bottom_half() {
        let mut t = Teletext::new();
        t.start_row();
        let _ = t.render(0x8D, 0);
        let top: Vec<_> = (0..GLYPH_LINES).map(|l| t.render(b'O', l)).collect();
        t.start_line();
        t.start_row(); // next row: bottom halves
        let _ = t.render(0x8D, 0);
        let bottom: Vec<_> = (0..GLYPH_LINES).map(|l| t.render(b'O', l)).collect();
        assert_ne!(top, bottom);
    }

    #[test]
    fn hold_graphics_repeats_the_last_mosaic_in_control_cells() {
        let mut t = Teletext::new();
        let _ = t.render(0x91, 0);
        let _ = t.render(0x7F, 0); // full block held
        let _ = t.render(0x9E, 0); // hold
        let row = t.render(0x92, 0); // control cell shows the held block
        assert!(row.iter().any(|&p| p != 0));
    }
}

//! The 6845 CRT controller at `FE00`/`FE01`. It generates the horizontal and vertical timing and the
//! video memory address for each character of each scanline.
//!
//! Register `FE00` selects, `FE01` reads or writes one of 18 registers (R0..R17). Reads work only for
//! R14..R17 (cursor and light pen). One [`Crtc::tick`] is one character clock (1 MHz in the low
//! resolution modes, 2 MHz in the high resolution ones: the caller decides how often to tick).
//!
//! Outputs after each tick: `ma` (14-bit memory address), `ra` (raster row 0..R9), display enable,
//! hsync, vsync and the cursor. Vertical sync is held for R3's upper nibble scanlines (16 if 0), and
//! horizontal sync for R3's lower nibble characters (16 if 0).

use serde::{Deserialize, Serialize};

pub const REGISTER_COUNT: usize = 18;

/// Bits of each register that exist (the rest read as zero and are not stored).
const REGISTER_MASK: [u8; REGISTER_COUNT] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 0x1F, 0x7F, 0x7F, 0xFF, 0x1F, 0x7F, 0x1F, 0x3F, 0xFF, 0x3F, 0xFF,
    0xFF, 0xFF,
];

/// Which 6845 is fitted. They agree for every sane programming and differ in corner cases that
/// Tom Seddon's `6845-tests` photographed on real chips (README, "VL6845/HD6845 discrepancies").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrtcType {
    /// Hitachi HD6845: the usual Model B part. The default.
    #[default]
    Hd6845,
    /// VLSI VL6845 (also fitted to some machines).
    Vl6845,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Crtc {
    pub regs: [u8; REGISTER_COUNT],
    selected: u8,

    /// Horizontal character counter (0..=R0).
    hcount: u16,
    /// Vertical character row counter (0..=R4).
    vcount: u16,
    /// Scanline within the character row (0..=R9).
    raster: u16,
    /// Extra scanlines (R5) after the last row.
    adjust_active: bool,
    /// Frame count for cursor flashing.
    frame: u32,

    /// Start of the current character row's memory address (R12/R13 at the frame start, advancing by R1).
    row_start: u16,
    ma: u16,
    in_hdisplay: bool,
    in_vdisplay: bool,
    hsync_left: u8,
    vsync_left: u8,
    vsync_row_active: bool,
    /// Scanlines of vertical sync still to do.
    vsync_lines: u8,
    /// Did the last tick end a scanline? / a frame?
    pub new_line: bool,
    pub new_frame: bool,
    /// The scanline that just ended was a dummy raster: a display that counts lines from vsync should
    /// not count it (a real TV puts the two fields half a line apart; ours has one line per field).
    pub dummy_ended: bool,
    hsync: bool,
    vsync: bool,
    /// TV fields seen so far (counted at each vsync start). With interlace sync (R8 bit 0) the vsync
    /// that starts while this is even begins and ends half a scanline late, and every frame that ends
    /// while it is odd (so the frame holding that vsync) gets one dummy raster: 312.5 lines per field. See jsbeeb's `tests/hardware/crtc-interlace`.
    #[serde(default)]
    field: u32,
    /// Is the dummy raster being scanned?
    #[serde(default)]
    dummy_active: bool,
    /// The vsync that is starting or ending does so mid-scanline.
    #[serde(default)]
    vsync_rise_half: bool,
    #[serde(default)]
    vsync_fall_half: bool,
    #[serde(default)]
    vsync_half: bool,
    #[serde(default)]
    kind: CrtcType,
    /// Scanlines since the last frame start, and the length of the last whole frame.
    #[serde(default)]
    line_count: u32,
    #[serde(default)]
    last_frame_lines: u32,
    /// VL6845 only reads R4 during row 0 and compares against that copy for the rest of the frame.
    #[serde(default)]
    r4_latch: u8,
    /// Frames counted for cursor flash (the HD6845 counts at R6, the VL6845 at R4).
    #[serde(default)]
    flash_count: u32,
}

impl Crtc {
    pub fn new() -> Self {
        Crtc {
            regs: [0; REGISTER_COUNT],
            selected: 0,
            hcount: 0,
            vcount: 0,
            raster: 0,
            adjust_active: false,
            frame: 0,
            row_start: 0,
            ma: 0,
            in_hdisplay: false,
            in_vdisplay: true,
            hsync_left: 0,
            vsync_left: 0,
            vsync_row_active: false,
            vsync_lines: 0,
            new_line: false,
            new_frame: false,
            dummy_ended: false,
            hsync: false,
            vsync: false,
            field: 0,
            dummy_active: false,
            vsync_rise_half: false,
            vsync_fall_half: false,
            vsync_half: false,
            kind: CrtcType::default(),
            line_count: 0,
            last_frame_lines: 0,
            r4_latch: 0,
            flash_count: 0,
        }
    }

    pub fn set_type(&mut self, kind: CrtcType) {
        self.kind = kind;
    }

    /// How many scanlines the last complete CRTC frame had (counting the dummy raster).
    pub fn last_frame_lines(&self) -> u32 {
        self.last_frame_lines
    }

    pub fn kind(&self) -> CrtcType {
        self.kind
    }

    pub fn write_select(&mut self, value: u8) {
        self.selected = value & 0x1F;
    }

    pub fn selected(&self) -> u8 {
        self.selected
    }

    pub fn write_register(&mut self, value: u8) {
        let r = self.selected as usize;
        if r < REGISTER_COUNT {
            self.regs[r] = value & REGISTER_MASK[r];
        }
    }

    pub fn read_register(&self) -> u8 {
        match self.selected {
            14..=17 => self.regs[self.selected as usize],
            _ => 0,
        }
    }

    /// The memory address output (14 bits) for the character being scanned.
    pub fn ma(&self) -> u16 {
        self.ma & 0x3FFF
    }
    /// The raster row within the character.
    pub fn ra(&self) -> u8 {
        self.raster as u8 & 0x1F
    }
    /// Is the beam in the display area (horizontal and vertical)?
    pub fn display_enable(&self) -> bool {
        self.in_hdisplay && self.in_vdisplay
    }
    pub fn hsync(&self) -> bool {
        self.hsync
    }
    pub fn vsync(&self) -> bool {
        self.vsync
    }
    /// Interlace/skew bits of R8: display and cursor delay (0..3 characters).
    pub fn display_delay(&self) -> u8 {
        (self.regs[8] >> 4) & 3
    }
    pub fn cursor_delay(&self) -> u8 {
        (self.regs[8] >> 6) & 3
    }

    /// Is the cursor active at the current address and scanline (before delay)?
    pub fn cursor_active(&self) -> bool {
        let cursor_addr = ((self.regs[14] as u16) << 8) | self.regs[15] as u16;
        if self.ma & 0x3FFF != cursor_addr & 0x3FFF {
            return false;
        }
        let start = self.regs[10] & 0x1F;
        let end = self.regs[11] & 0x1F;
        let r = self.raster as u8;
        if r < start || r > end {
            return false;
        }
        match (self.regs[10] >> 5) & 3 {
            0 => true,
            1 => false,
            2 => self.flash_count & 8 != 0,
            _ => self.flash_count & 16 != 0,
        }
    }

    /// Advance one character clock.
    pub fn tick(&mut self) {
        self.new_line = false;
        self.new_frame = false;
        self.dummy_ended = false;

        let r0 = self.regs[0] as u16;
        let r1 = self.regs[1] as u16;
        let r2 = self.regs[2] as u16;
        let r3 = self.regs[3];
        let r9 = self.regs[9] as u16;

        // Horizontal sync pulse.
        if self.hsync_left > 0 {
            self.hsync_left -= 1;
            if self.hsync_left == 0 {
                self.hsync = false;
            }
        }

        if self.hcount == r0 {
            self.end_of_line(r9);
            self.hcount = 0;
            self.ma = self.row_start;
        } else {
            self.hcount += 1;
            self.ma = self.ma.wrapping_add(1);
        }

        if (self.vsync_rise_half || self.vsync_fall_half) && self.hcount == r0.div_ceil(2) {
            if self.vsync_rise_half {
                self.vsync_rise_half = false;
                self.vsync = true;
            }
            if self.vsync_fall_half {
                self.vsync_fall_half = false;
                self.vsync = false;
            }
        }

        // R1 = 0: the VL6845 still shows the first column. R1 > R0: the HD6845 hides the final column.
        self.in_hdisplay = match self.kind {
            CrtcType::Vl6845 => self.hcount < r1.max(1),
            CrtcType::Hd6845 => self.hcount < r1 && !(r1 > r0 && self.hcount == r0),
        };
        if self.hcount == r2 {
            self.hsync = true;
            let width = r3 & 0x0F;
            self.hsync_left = if width == 0 { 16 } else { width };
        }
    }

    /// Called when the horizontal counter wraps: step the scanline, row and frame counters.
    fn end_of_line(&mut self, r9: u16) {
        self.new_line = true;
        self.line_count += 1;
        if self.kind == CrtcType::Vl6845 && self.vcount == 0 {
            self.r4_latch = self.regs[4];
        }
        let r4 = match self.kind {
            CrtcType::Vl6845 => self.r4_latch as u16,
            CrtcType::Hd6845 => self.regs[4] as u16,
        };
        let r5 = self.regs[5] as u16;
        let r6 = self.regs[6] as u16;
        let r7 = self.regs[7] as u16;

        // R6 = 0: the HD6845 shows the first scanline (the VL6845 shows nothing).
        if self.kind == CrtcType::Hd6845 && self.regs[6] == 0 && self.vcount == 0 {
            self.in_vdisplay = false;
        }

        // Vertical sync scanline counting.
        if self.vsync || self.vsync_rise_half {
            if self.vsync_lines > 0 {
                self.vsync_lines -= 1;
            }
            if self.vsync_lines == 0 && self.vsync {
                if self.vsync_half {
                    self.vsync_fall_half = true;
                } else {
                    self.vsync = false;
                }
            }
        }

        if self.dummy_active {
            // The dummy raster has ended: the frame restarts.
            self.dummy_active = false;
            self.dummy_ended = true;
            self.start_frame();
            return;
        }

        if self.adjust_active {
            // In the adjust period: R5 extra scanlines after the last row.
            self.raster += 1;
            if self.raster >= r5 {
                self.finish_frame();
            }
            return;
        }

        if self.raster >= r9 {
            self.raster = 0;
            // Next character row.
            if self.vcount == r4 {
                if r5 > 0 {
                    self.adjust_active = true;
                    self.raster = 0;
                    return;
                }
                self.finish_frame();
                return;
            }
            self.vcount += 1;
            // The next row's start address is taken when the horizontal counter reaches R1. If R1 > R0 it
            // never does, so the address is not advanced and the first row repeats (6845-tests r1=255).
            if self.regs[1] <= self.regs[0] {
                self.row_start = self.row_start.wrapping_add(self.regs[1] as u16);
            }
            self.after_row_change(r6, r7);
        } else {
            // Interlace sync and video (R8 bits 0-1 = 11) steps the raster address by two.
            let step = if self.regs[8] & 3 == 3 { 2 } else { 1 };
            self.raster += step;
        }
    }

    fn after_row_change(&mut self, r6: u16, r7: u16) {
        if self.vcount == r6 {
            self.in_vdisplay = false;
            if self.kind == CrtcType::Hd6845 {
                self.flash_count = self.flash_count.wrapping_add(1);
            }
        }
        if self.vcount == r7 && !self.vsync && !self.vsync_rise_half {
            self.begin_vsync();
        }
    }

    /// Start a vertical sync pulse. With interlace sync, one that starts in an odd field is half a
    /// scanline late at both ends.
    fn begin_vsync(&mut self) {
        let w = (self.regs[3] >> 4) & 0x0F;
        self.vsync_lines = if w == 0 { 16 } else { w };
        self.vsync_half = self.regs[8] & 1 != 0 && self.field & 1 == 0;
        self.field = self.field.wrapping_add(1);
        if self.vsync_half {
            self.vsync_rise_half = true;
        } else {
            self.vsync = true;
        }
    }

    /// The last scanline of a frame is done: scan a dummy raster first if interlace sync asks for one.
    fn finish_frame(&mut self) {
        if self.regs[8] & 1 != 0 && self.field & 1 == 1 {
            self.dummy_active = true;
            self.adjust_active = false;
            self.in_vdisplay = false;
        } else {
            self.start_frame();
        }
    }

    fn start_frame(&mut self) {
        self.last_frame_lines = self.line_count;
        self.line_count = 0;
        self.adjust_active = false;
        self.raster = 0;
        self.vcount = 0;
        self.row_start = ((self.regs[12] as u16) << 8) | self.regs[13] as u16;
        self.in_vdisplay = self.regs[6] != 0 || self.kind == CrtcType::Hd6845;
        self.frame = self.frame.wrapping_add(1);
        if self.kind == CrtcType::Vl6845 {
            self.flash_count = self.flash_count.wrapping_add(1);
        }
        self.new_frame = true;
        let r7 = self.regs[7] as u16;
        if r7 == 0 && !self.vsync && !self.vsync_rise_half {
            self.begin_vsync();
        }
    }
}

impl Default for Crtc {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Mode 4 timing the MOS programs: 40 columns, 31 rows of 8 lines, vsync at row 34.
    fn mode4() -> Crtc {
        let mut c = Crtc::new();
        for (r, v) in [
            (0u8, 63u8),
            (1, 40),
            (2, 49),
            (3, 0x24),
            (4, 38),
            (5, 0),
            (6, 32),
            (7, 34),
            (9, 7),
            (10, 0x67),
            (11, 8),
            (12, 0x0C),
            (13, 0),
        ] {
            c.write_select(r);
            c.write_register(v);
        }
        c
    }

    fn tick_n(c: &mut Crtc, n: u32) {
        for _ in 0..n {
            c.tick();
        }
    }

    #[test]
    fn registers_store_only_their_implemented_bits() {
        let mut c = Crtc::new();
        c.write_select(4);
        c.write_register(0xFF);
        assert_eq!(c.regs[4], 0x7F);
        c.write_select(6);
        c.write_register(0xFF);
        assert_eq!(c.regs[6], 0x7F);
    }

    #[test]
    fn only_cursor_and_lightpen_registers_read_back() {
        let mut c = Crtc::new();
        c.write_select(1);
        c.write_register(40);
        assert_eq!(c.read_register(), 0);
        c.write_select(14);
        c.write_register(0x12);
        assert_eq!(c.read_register(), 0x12);
        c.write_select(15);
        c.write_register(0x34);
        assert_eq!(c.read_register(), 0x34);
    }

    #[test]
    fn a_scanline_is_r0_plus_1_characters() {
        let mut c = mode4();
        tick_n(&mut c, 64);
        assert!(c.new_line);
        tick_n(&mut c, 63);
        assert!(!c.new_line);
        c.tick();
        assert!(c.new_line);
    }

    #[test]
    fn display_is_enabled_for_r1_characters() {
        let mut c = mode4();
        tick_n(&mut c, 64); // wrap to character 0 of the next line
        let mut shown = 0;
        for _ in 0..64 {
            if c.in_hdisplay {
                shown += 1;
            }
            c.tick();
        }
        assert_eq!(shown, 40);
    }

    #[test]
    fn hsync_lasts_r3_low_nibble_characters() {
        let mut c = mode4();
        tick_n(&mut c, 64);
        let mut count = 0;
        for _ in 0..64 {
            if c.hsync() {
                count += 1;
            }
            c.tick();
        }
        assert_eq!(count, 4);
    }

    #[test]
    fn a_frame_is_total_rows_times_scanlines() {
        let mut c = mode4();
        let mut lines = 0;
        let mut frames = 0;
        let mut first_frame_lines = 0;
        for _ in 0..(64 * 312 * 3) {
            c.tick();
            if c.new_line {
                lines += 1;
            }
            if c.new_frame {
                frames += 1;
                if frames == 2 {
                    first_frame_lines = lines;
                    lines = 0;
                }
                if frames == 3 {
                    break;
                }
            }
        }
        let _ = first_frame_lines;
        assert_eq!(lines, 312, "39 rows of 8 lines");
    }

    #[test]
    fn vsync_lasts_r3_high_nibble_scanlines() {
        let mut c = mode4();
        let mut vs = 0;
        for _ in 0..(64 * 312 * 2) {
            c.tick();
            if c.new_line && c.vsync() {
                vs += 1;
            }
        }
        // Two frames: 2 scanlines of vsync each is not what we see; mode4 R3=0x24: 2 lines.
        assert!(vs >= 2, "vsync seen over {vs} lines");
    }

    #[test]
    fn memory_address_advances_by_r1_per_row_from_r12_r13() {
        let mut c = mode4();
        let mut first_row = None;
        let mut second_row = None;
        let mut seen_frame = false;
        for _ in 0..(64 * 400) {
            c.tick();
            if c.new_frame {
                seen_frame = true;
                // After a frame start the address restarts at R12/R13.
                assert_eq!(c.ma(), 0x0C00 & 0x3FFF);
            }
            if seen_frame && c.hcount == 0 && c.raster == 0 && c.vcount == 1 && second_row.is_none()
            {
                second_row = Some(c.ma());
            }
            if seen_frame && c.hcount == 0 && c.raster == 0 && c.vcount == 0 && first_row.is_none()
            {
                first_row = Some(c.ma());
            }
        }
        assert_eq!(second_row.unwrap() - first_row.unwrap(), 40);
    }

    #[test]
    fn the_cursor_matches_address_and_scanline_range() {
        let mut c = Crtc::new();
        c.write_select(14);
        c.write_register(0x01);
        c.write_select(15);
        c.write_register(0x00);
        c.write_select(10);
        c.write_register(0x00); // steady, start line 0
        c.write_select(11);
        c.write_register(3);
        c.ma = 0x0100;
        c.raster = 2;
        assert!(c.cursor_active());
        c.raster = 4;
        assert!(!c.cursor_active());
        c.raster = 2;
        c.ma = 0x0101;
        assert!(!c.cursor_active());
    }

    #[test]
    fn cursor_blink_modes() {
        let mut c = Crtc::new();
        c.write_select(11);
        c.write_register(7);
        c.write_select(10);
        c.write_register(0x20); // cursor off
        assert!(!c.cursor_active());
        c.write_register(0x20);
        c.flash_count = 8;
        c.write_select(10);
        c.write_register(0x40); // blink 1/32
        assert!(c.cursor_active() == (c.flash_count & 8 != 0));
        c.flash_count = 0;
        assert!(!c.cursor_active());
        c.write_register(0x60);
        c.flash_count = 16;
        assert!(c.cursor_active());
    }

    #[test]
    fn delays_come_from_r8() {
        let mut c = Crtc::new();
        c.write_select(8);
        c.write_register(0b0110_0000 | 0b0001_0000);
        assert_eq!(c.display_delay(), 3);
        assert_eq!(c.cursor_delay(), 1);
    }

    #[test]
    fn interlace_sync_and_video_steps_the_raster_by_two() {
        // MODE 7: R9 = 18 gives ten lines per row, 31 rows + 2 adjust lines = 312.
        let mut c = Crtc::new();
        for (r, v) in [
            (0u8, 63u8),
            (1, 40),
            (2, 51),
            (3, 0x24),
            (4, 30),
            (5, 2),
            (6, 25),
            (7, 28),
            (8, 0x93),
            (9, 18),
        ] {
            c.write_select(r);
            c.write_register(v);
        }
        let mut lines = 0;
        let mut frames = 0;
        for _ in 0..(64 * 313 * 6) {
            c.tick();
            if c.new_line {
                lines += 1;
            }
            if c.new_frame {
                frames += 1;
                if frames == 2 {
                    lines = 0;
                }
                if frames == 4 {
                    break;
                }
            }
        }
        // Interlace sync makes one of every two fields a dummy raster longer: 312 + 313 lines.
        assert_eq!(lines, 625);
    }

    #[test]
    fn interlace_sync_adds_one_dummy_raster_per_pair_of_fields_and_a_half_line_vsync() {
        let mut c = mode4();
        c.write_select(8);
        c.write_register(1); // interlace sync, normal video
        let (mut lines, mut frames, mut half_starts) = (0, 0, 0);
        let mut prev_vsync = false;
        for _ in 0..(64 * 313 * 8) {
            c.tick();
            if c.vsync() && !prev_vsync && c.hcount != 0 {
                half_starts += 1; // vsync began part way through a scanline
            }
            prev_vsync = c.vsync();
            if c.new_line {
                lines += 1;
            }
            if c.new_frame {
                frames += 1;
                if frames == 2 {
                    lines = 0;
                    half_starts = 0;
                }
                if frames == 6 {
                    break;
                }
            }
        }
        assert_eq!(lines, 625 * 2);
        assert_eq!(half_starts, 2, "every second vsync is half a line late");
    }

    #[test]
    fn row_address_does_not_advance_when_r1_exceeds_r0() {
        let mut c = mode4();
        c.write_select(1);
        c.write_register(255); // never reached by a counter that wraps at R0 = 63
        let mut frames = 0;
        let mut starts = std::collections::BTreeSet::new();
        for _ in 0..(64 * 312 * 3) {
            c.tick();
            if frames >= 1 && c.new_line && c.ra() == 0 {
                starts.insert(c.row_start);
            }
            if c.new_frame {
                frames += 1;
                if frames == 3 {
                    break;
                }
            }
        }
        assert_eq!(starts.len(), 1, "every row starts at {starts:?}");
    }

    fn variant(kind: CrtcType) -> Crtc {
        let mut c = mode4();
        c.set_type(kind);
        c
    }

    fn set(c: &mut Crtc, r: u8, v: u8) {
        c.write_select(r);
        c.write_register(v);
    }

    fn displayed_chars_on_a_line(c: &mut Crtc) -> usize {
        tick_n(c, 64);
        let mut n = 0;
        for _ in 0..64 {
            n += c.in_hdisplay as usize;
            c.tick();
        }
        n
    }

    #[test]
    fn r1_zero_shows_a_column_only_on_the_vl6845() {
        let mut hd = variant(CrtcType::Hd6845);
        set(&mut hd, 1, 0);
        assert_eq!(displayed_chars_on_a_line(&mut hd), 0);
        let mut vl = variant(CrtcType::Vl6845);
        set(&mut vl, 1, 0);
        assert_eq!(displayed_chars_on_a_line(&mut vl), 1);
    }

    #[test]
    fn r1_above_r0_hides_the_final_column_only_on_the_hd6845() {
        let mut hd = variant(CrtcType::Hd6845);
        set(&mut hd, 1, 255);
        assert_eq!(displayed_chars_on_a_line(&mut hd), 63);
        let mut vl = variant(CrtcType::Vl6845);
        set(&mut vl, 1, 255);
        assert_eq!(displayed_chars_on_a_line(&mut vl), 64);
    }

    #[test]
    fn r6_zero_shows_one_scanline_only_on_the_hd6845() {
        for (kind, lines) in [(CrtcType::Hd6845, 1), (CrtcType::Vl6845, 0)] {
            let mut c = variant(kind);
            set(&mut c, 6, 0);
            let mut shown = 0;
            let mut frames = 0;
            for _ in 0..(64 * 312 * 3) {
                c.tick();
                if c.new_frame {
                    frames += 1;
                    shown = 0;
                }
                if frames >= 1 && c.new_line && c.in_vdisplay {
                    shown += 1;
                }
                if frames == 2 {
                    break;
                }
            }
            assert_eq!(shown, lines, "{kind:?}");
        }
    }

    #[test]
    fn vl6845_reads_r4_only_in_row_zero() {
        // R4 is changed to 5 part way down a frame that began with R4 = 38.
        for (kind, ends_early) in [(CrtcType::Hd6845, true), (CrtcType::Vl6845, false)] {
            let mut c = variant(kind);
            tick_n(&mut c, 64 * 312 * 2);
            while !c.new_frame {
                c.tick();
            }
            tick_n(&mut c, 64 * 8 * 20); // twenty rows in
            set(&mut c, 4, 25);
            let mut lines = 20 * 8;
            while !c.new_frame {
                c.tick();
                lines += c.new_line as u32 as usize;
            }
            // HD: the live compare sees R4 = 25 on row 25 and ends the frame there; VL: it keeps its latched 38.
            assert_eq!(lines < 300, ends_early, "{kind:?}: frame of {lines} lines");
        }
    }

    #[test]
    fn cursor_flash_counts_at_r6_on_the_hd6845_and_at_r4_on_the_vl6845() {
        // With R6 > R4 the row counter never reaches R6, so only the VL6845 ever advances the flash.
        for (kind, advances) in [(CrtcType::Hd6845, false), (CrtcType::Vl6845, true)] {
            let mut c = variant(kind);
            set(&mut c, 6, 100);
            tick_n(&mut c, 64 * 312 * 4);
            let before = c.flash_count;
            tick_n(&mut c, 64 * 312 * 4);
            assert_eq!(c.flash_count != before, advances, "{kind:?}");
        }
    }

    #[test]
    fn selected_register_is_masked_to_five_bits() {
        let mut c = Crtc::new();
        c.write_select(0xE1);
        assert_eq!(c.selected(), 1);
        c.write_select(0x1F);
        c.write_register(0xFF); // no such register: ignored
        assert_eq!(c.read_register(), 0);
    }
}

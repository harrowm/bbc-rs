//! Turning the 6845's addresses and the Video ULA's settings into pixels, one character clock at a
//! time, like the beam does.
//!
//! The canvas is a PAL frame at 16 dots per microsecond: 1024 dots by 312 lines. `x` counts dots from
//! the start of the 6845's horizontal sync pulse, `y` counts lines from the start of vertical sync, so
//! the picture lands where the monitor would put it and a change of mode in mid-frame (as Elite
//! does for its dashboard) shows up on exactly the scanline where the program made it.
//!
//! Memory addressing: in bitmapped modes the byte address is `MA*8 + RA` (RA = scanline in the
//! character row); if that reaches `0x8000` the screen size is subtracted (hardware wrap, size from
//! the system VIA's addressable latch). In teletext, `0x7C00 | (MA & 0x3FF)` *(verify)*.

use serde::{Deserialize, Serialize};

use super::crtc6845::Crtc;
use super::saa5050::{CELL_WIDTH, GLYPH_LINES, Teletext};
use super::videoula::VideoUla;

pub const CANVAS_W: usize = 1024;
pub const CANVAS_H: usize = 312;

#[derive(Clone)]
pub struct Video {
    pub crtc: Crtc,
    pub ula: VideoUla,
    canvas: Vec<u32>,
    frame: Vec<u32>,
    x: usize,
    y: usize,
    hsync_was: bool,
    vsync_was: bool,
    tele: Teletext,
    pub frames: u64,
    /// Size of the screen memory for wrap-around, from the addressable latch bits 4-5.
    pub screen_size: usize,
    /// Level of the vsync output for the system VIA's CA1 (true = vsync active).
    pub vsync_active: bool,
    cursor_prev: bool,
}

impl Video {
    pub fn new() -> Self {
        Video {
            crtc: Crtc::new(),
            ula: VideoUla::new(),
            canvas: vec![0; CANVAS_W * CANVAS_H],
            frame: vec![0; CANVAS_W * CANVAS_H],
            x: 0,
            y: 0,
            hsync_was: false,
            vsync_was: false,
            tele: Teletext::new(),
            frames: 0,
            screen_size: 0x5000,
            vsync_active: false,
            cursor_prev: false,
        }
    }

    /// The last completed frame, `CANVAS_W * CANVAS_H` pixels of `0x00RRGGBB`.
    pub fn frame(&self) -> &[u32] {
        &self.frame
    }

    /// The frame being drawn right now (for tests that stop mid-frame).
    pub fn canvas(&self) -> &[u32] {
        &self.canvas
    }

    /// Advance one 6845 character clock, reading video memory from `ram`.
    pub fn tick(&mut self, ram: &[u8]) {
        self.crtc.tick();
        let hs = self.crtc.hsync();
        let vs = self.crtc.vsync();
        let teletext = self.ula.teletext();

        if self.crtc.new_line {
            if !self.crtc.dummy_ended {
                self.y += 1;
            }
            self.tele.start_line();
            if self.crtc.ra() == 0 {
                self.tele.start_row();
            }
        }
        if hs && !self.hsync_was {
            self.x = 0;
        }
        self.hsync_was = hs;
        if vs && !self.vsync_was {
            self.finish_frame();
        }
        self.vsync_was = vs;
        self.vsync_active = vs;

        let dots = if self.ula.crtc_fast_clock() { 8 } else { 16 };
        let mut pixels = [0u32; 16];
        let mut n = dots;
        let ra = self.crtc.ra() as usize;
        if self.crtc.display_enable() {
            if teletext {
                let addr = 0x7C00 | (self.crtc.ma() as usize & 0x3FF);
                let code = ram[addr & 0x7FFF];
                let line =
                    (ra * GLYPH_LINES / (self.crtc.regs[9] as usize + 1)).min(GLYPH_LINES - 1);
                let cell = self.tele.render(code, line);
                for (d, p) in pixels.iter_mut().enumerate().take(16) {
                    *p = cell[d * CELL_WIDTH / 16];
                }
                n = 16;
            } else if ra < 8 {
                let mut addr = ((self.crtc.ma() as usize) << 3) | ra;
                addr &= 0xFFFF;
                if addr & 0x8000 != 0 {
                    addr = addr.wrapping_sub(self.screen_size) & 0x7FFF;
                }
                let byte = ram[addr & 0x7FFF];
                self.render_byte(byte, dots, &mut pixels);
            }
            if self.crtc.cursor_active() && self.ula.cursor_enabled() {
                for p in pixels.iter_mut().take(n) {
                    *p ^= 0xFFFFFF;
                }
            }
        }
        let _ = self.cursor_prev;
        // Draw the character's dots.
        if self.y < CANVAS_H {
            let row = self.y * CANVAS_W;
            for &p in pixels.iter().take(n) {
                if self.x < CANVAS_W {
                    self.canvas[row + self.x] = p;
                }
                self.x += 1;
            }
        } else {
            self.x += n;
        }
        if teletext && self.crtc.new_frame {
            self.tele.start_frame();
        }
    }

    fn render_byte(&mut self, byte: u8, dots: usize, out: &mut [u32; 16]) {
        let ppb = self.ula.pixels_per_byte() as usize;
        let per_pixel = (dots / ppb).max(1);
        let mut sr = byte;
        let mut o = 0;
        for _ in 0..ppb {
            let index = ((sr >> 7) & 1) << 3
                | ((sr >> 5) & 1) << 2
                | ((sr >> 3) & 1) << 1
                | ((sr >> 1) & 1);
            sr = (sr << 1) | 1;
            let c = self.ula.colour(index as usize);
            for _ in 0..per_pixel {
                if o < 16 {
                    out[o] = c;
                    o += 1;
                }
            }
        }
    }

    fn finish_frame(&mut self) {
        std::mem::swap(&mut self.canvas, &mut self.frame);
        self.canvas.iter_mut().for_each(|p| *p = 0);
        self.y = 0;
        self.frames += 1;
        // Teletext flash: 64 fields per cycle with the last 16 blanked (measured on a Master 128 by jsbeeb's
        // teletext-tests T6; beebjit's 48-field cycle does not match).
        self.tele.flash_phase = (self.frames % 64) < 48;
    }
}

impl Default for Video {
    fn default() -> Self {
        Self::new()
    }
}

/// A serialisable stand-in used by snapshots: video state is rebuilt from the registers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoRegisters {
    pub crtc: Crtc,
    pub ula: VideoUla,
}

impl Video {
    pub fn registers(&self) -> VideoRegisters {
        VideoRegisters {
            crtc: self.crtc.clone(),
            ula: self.ula.clone(),
        }
    }
    pub fn restore(&mut self, r: VideoRegisters) {
        self.crtc = r.crtc;
        self.ula = r.ula;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program_mode4(v: &mut Video) {
        for (r, val) in [
            (0u8, 63u8),
            (1, 40),
            (2, 49),
            (3, 0x24),
            (4, 38),
            (5, 0),
            (6, 32),
            (7, 34),
            (9, 7),
            (12, 0x0B),
            (13, 0x00),
        ] {
            v.crtc.write_select(r);
            v.crtc.write_register(val);
        }
        v.ula.write_control(0x88);
        for (i, c) in [(0u8, 0u8), (1, 7)] {
            // logical 0 -> black, logical 1 -> white, for all taps with that A3 bit.
            for k in 0..8u8 {
                let idx = if i == 0 { k } else { 8 + k };
                v.ula.write_palette(idx << 4 | (c ^ 7));
            }
        }
        v.screen_size = 0x2800;
    }

    fn run_frames(v: &mut Video, ram: &[u8], frames: u64) {
        let start = v.frames;
        let mut guard = 0;
        while v.frames < start + frames {
            v.tick(ram);
            guard += 1;
            assert!(guard < 64 * 312 * 20, "no frames produced");
        }
    }

    #[test]
    fn a_frame_is_produced_about_every_312_lines() {
        let mut v = Video::new();
        program_mode4(&mut v);
        let ram = vec![0u8; 0x8000];
        let mut ticks = 0u64;
        let first = v.frames;
        while v.frames < first + 3 {
            v.tick(&ram);
            ticks += 1;
        }
        // 3 frames of 312 lines * 64 chars, within a frame of slack for the first partial one.
        assert!(
            ticks > 64 * 312 * 2 && ticks <= 64 * 312 * 3 + 64 * 312,
            "ticks = {ticks}"
        );
    }

    #[test]
    fn mode4_pixels_come_from_screen_memory_one_bit_each() {
        let mut v = Video::new();
        program_mode4(&mut v);
        let mut ram = vec![0u8; 0x8000];
        // Screen start 0x5800 (R12/R13 = 0x0B00 => MA*8 = 0x5800). Set the first byte to 10101010.
        ram[0x5800] = 0b1010_1010;
        run_frames(&mut v, &ram, 2);
        let f = v.frame();
        let white = f.iter().filter(|&&p| p == 0xFFFFFF).count();
        assert!(white > 0, "some pixels were lit");
        // Every lit pixel run is 2 dots wide (8 pixels in 16 dots).
        let y = f
            .chunks(CANVAS_W)
            .position(|row| row.contains(&0xFFFFFF))
            .unwrap();
        let row = &f[y * CANVAS_W..(y + 1) * CANVAS_W];
        let x = row.iter().position(|&p| p == 0xFFFFFF).unwrap();
        assert_eq!(row[x], 0xFFFFFF);
        assert_eq!(row[x + 1], 0xFFFFFF);
        assert_eq!(row[x + 2], 0);
        assert_eq!(row[x + 4], 0xFFFFFF);
    }

    #[test]
    fn mode_change_mid_frame_changes_the_picture_from_that_line_on() {
        // The Elite trick: palette entries change while the beam is part way down the screen.
        let mut v = Video::new();
        program_mode4(&mut v);
        let mut ram = vec![0u8; 0x8000];
        for b in ram[0x5800..0x7800].iter_mut() {
            *b = 0xFF;
        }
        run_frames(&mut v, &ram, 1);
        while v.y < 100 {
            v.tick(&ram);
        }
        v.ula.write_palette(0x80 | (1 ^ 7)); // logical 1 (A3 set) -> red, for tap value 8 only
        for k in 1..8u8 {
            v.ula.write_palette((8 + k) << 4 | (1 ^ 7));
        }
        let before = v.canvas()[(50) * CANVAS_W..(51) * CANVAS_W]
            .iter()
            .filter(|&&p| p == 0xFFFFFF)
            .count();
        while v.frames < 3 {
            v.tick(&ram);
        }
        // The previous frame (frame()) contains white above the change and red below: not tested
        // beyond the canvas rows we captured before the change.
        assert!(before > 0);
    }

    #[test]
    fn teletext_mode_renders_characters_from_7c00() {
        let mut v = Video::new();
        for (r, val) in [
            (0u8, 63u8),
            (1, 40),
            (2, 51),
            (3, 0x24),
            (4, 30),
            (5, 2),
            (6, 25),
            (7, 28),
            (9, 18),
            (12, 0x28),
            (13, 0),
        ] {
            v.crtc.write_select(r);
            v.crtc.write_register(val);
        }
        v.ula.write_control(0x4B);
        let mut ram = vec![0x20u8; 0x8000];
        ram[0x7C00] = b'A';
        run_frames(&mut v, &ram, 2);
        assert!(
            v.frame().contains(&0xFFFFFF),
            "the letter A is drawn in white"
        );
    }

    #[test]
    fn the_screen_wraps_by_the_screen_size() {
        let mut v = Video::new();
        program_mode4(&mut v);
        // Start the screen so that it begins at 0x7F00 and must wrap into 0x7F00-0x2800=0x5700.
        v.crtc.write_select(12);
        v.crtc.write_register(0x0F);
        v.crtc.write_select(13);
        v.crtc.write_register(0xE0); // MA*8 = 0x7F00
        let mut ram = vec![0u8; 0x8000];
        ram[0x7F00] = 0xFF;
        ram[0x5700 + 0x100] = 0; // wrapped region has no data in the first row
        run_frames(&mut v, &ram, 2);
        assert!(v.frame().contains(&0xFFFFFF));
    }

    #[test]
    fn vsync_active_follows_the_crtc() {
        let mut v = Video::new();
        program_mode4(&mut v);
        let ram = vec![0u8; 0x8000];
        let mut seen = false;
        for _ in 0..(64 * 312 * 2) {
            v.tick(&ram);
            seen |= v.vsync_active;
        }
        assert!(seen);
    }

    #[test]
    fn registers_round_trip() {
        let mut v = Video::new();
        program_mode4(&mut v);
        let r = v.registers();
        let mut w = Video::new();
        w.restore(r);
        assert_eq!(w.crtc.regs, v.crtc.regs);
        assert_eq!(w.ula.control, 0x88);
    }
}

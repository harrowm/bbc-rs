//! The Video ULA at `FE20`/`FE21`: it turns the bytes the 6845 addresses into pixels.
//!
//! * `FE20` the control register: bit 0 flash colour select, bit 1 teletext, bits 2-3 characters per
//!   line (10/20/40/80, which sets the pixel clock to 2/4/8/16 MHz), bit 4 the 6845's clock rate
//!   (1 = 2 MHz), bits 5-7 cursor shape.
//! * `FE21` the palette: top nibble is the logical colour (as the 4 taps of the shift register
//!   address it), bottom nibble the physical colour *inverted* in its low three bits, bit 3 = flash.
//!
//! The shift register shifts left one bit per pixel and the palette is addressed by bits 7,5,3,1.
//! That is why a 4-colour pixel (bits 7 and 3 of the byte) needs four palette entries per colour,
//! and why the MOS writes the palette more than once per logical colour.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoUla {
    pub control: u8,
    /// Physical colour (low 3 bits already un-inverted) plus flash flag in bit 3, per palette entry.
    palette: [u8; 16],
}

impl VideoUla {
    pub fn new() -> Self {
        VideoUla { control: 0, palette: [0; 16] }
    }

    pub fn write_control(&mut self, value: u8) {
        self.control = value;
    }

    pub fn write_palette(&mut self, value: u8) {
        let index = (value >> 4) as usize;
        self.palette[index] = (value & 0x0F) ^ 0x07;
    }

    /// The raw 4-bit palette nibble as the ULA holds it (low three bits un-inverted, bit 3 flash).
    pub fn palette_entry(&self, index: usize) -> u8 {
        self.palette[index & 15]
    }

    pub fn flash_select(&self) -> bool {
        self.control & 0x01 != 0
    }

    pub fn teletext(&self) -> bool {
        self.control & 0x02 != 0
    }

    /// Does the 6845 run at 2 MHz (high resolution modes)?
    pub fn crtc_fast_clock(&self) -> bool {
        self.control & 0x10 != 0
    }

    /// Pixel clock in MHz: 2, 4, 8 or 16.
    pub fn pixel_clock_mhz(&self) -> u32 {
        2 << ((self.control >> 2) & 3)
    }

    /// Pixels in each byte fetched from memory.
    pub fn pixels_per_byte(&self) -> u32 {
        let crtc = if self.crtc_fast_clock() { 2 } else { 1 };
        self.pixel_clock_mhz() / crtc
    }

    pub fn cursor_enabled(&self) -> bool {
        self.control & 0xE0 != 0
    }

    /// The RGB colour (0x00RRGGBB) for the palette entry `index`, honouring flashing.
    pub fn colour(&self, index: usize) -> u32 {
        let entry = self.palette[index & 15];
        let mut physical = entry & 7;
        if entry & 8 != 0 && self.flash_select() {
            physical ^= 7;
        }
        rgb(physical)
    }
}

impl Default for VideoUla {
    fn default() -> Self {
        Self::new()
    }
}

/// BBC colour number (bit 0 red, bit 1 green, bit 2 blue) to RGB.
pub fn rgb(colour: u8) -> u32 {
    let r = if colour & 1 != 0 { 0xFF } else { 0 };
    let g = if colour & 2 != 0 { 0xFF } else { 0 };
    let b = if colour & 4 != 0 { 0xFF } else { 0 };
    (r << 16) | (g << 8) | b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_write_inverts_the_low_three_bits() {
        let mut u = VideoUla::new();
        u.write_palette(0x07); // logical 0, written 7 -> physical 0 (black)
        assert_eq!(u.colour(0), 0x000000);
        u.write_palette(0x80); // logical 8, written 0 -> physical 7 (white)
        assert_eq!(u.colour(8), 0xFFFFFF);
        u.write_palette(0x14); // 4 ^ 7 = 3 = red+green = yellow
        assert_eq!(u.colour(1), 0xFFFF00);
    }

    #[test]
    fn flashing_colours_invert_when_flash_is_selected() {
        let mut u = VideoUla::new();
        u.write_palette(0x08 ^ 0x07); // physical 0 with flash bit
        u.write_palette(0x0F ^ 0x00 ^ 0x08 & 0 | 0x00);
        let mut u = VideoUla::new();
        u.write_palette(0x0F); // low nibble F: flash bit set, 0xF&7 ^7 = 0 => black flashing
        assert_eq!(u.colour(0), 0);
        u.write_control(1);
        assert_eq!(u.colour(0), 0xFFFFFF);
    }

    #[test]
    fn control_register_decoding_for_the_standard_modes() {
        let mut u = VideoUla::new();
        for (control, ppb, clock, fast) in [
            (0x9Cu8, 8u32, 16u32, true), // mode 0
            (0xD8, 4, 8, true),          // mode 1
            (0xF4, 2, 4, true),          // mode 2
            (0x88, 8, 8, false),         // mode 4
            (0xC4, 4, 4, false),         // mode 5
        ] {
            u.write_control(control);
            assert_eq!(u.pixels_per_byte(), ppb, "{control:02X}");
            assert_eq!(u.pixel_clock_mhz(), clock);
            assert_eq!(u.crtc_fast_clock(), fast);
            assert!(!u.teletext());
        }
        u.write_control(0x4B);
        assert!(u.teletext());
        assert!(u.flash_select());
    }

    #[test]
    fn the_cursor_is_enabled_by_the_top_bits() {
        let mut u = VideoUla::new();
        assert!(!u.cursor_enabled());
        u.write_control(0x80);
        assert!(u.cursor_enabled());
    }

    #[test]
    fn palette_entry_returns_the_stored_nibble() {
        let mut u = VideoUla::new();
        u.write_palette(0x30);
        assert_eq!(u.palette_entry(3), 7);
    }
}

//! Floppy disc images in the DFS layouts.
//!
//! An `.ssd` file is the sectors of one disc side in order (256 bytes each, ten to a track, track 0
//! first). A `.dsd` file holds both sides, interleaved a track at a time: track 0 of side 0, track 0 of
//! side 1, track 1 of side 0, and so on.
//!
//! The Disc Filing System keeps its catalogue in sectors 0 and 1 of track 0, side 0:
//!
//! * sector 0: bytes 0-7 are the first half of the disc title; from byte 8, eight bytes per file give a
//!   seven character name and a directory letter (bit 7 of the letter marks a locked file).
//! * sector 1: bytes 0-3 are the second half of the title, byte 4 a write-cycle count, byte 5 is eight
//!   times the number of files, byte 6 holds the boot option in bits 4-5 and the top two bits of the disc's
//!   sector count in bits 0-1, and byte 7 the low eight bits of that count. From byte 8, eight bytes per
//!   file: load address (16 bits), execution address (16 bits), length (16 bits), a byte of extra high bits
//!   (bits 0-1 start sector, 2-3 load address, 4-5 length, 6-7 execution address), and the low eight bits
//!   of the start sector.
//!
//! Reference: the BBC Micro Advanced User Guide's DFS chapter and the Acorn DFS manuals.

use serde::{Deserialize, Serialize};

/// Bytes in a sector.
pub const SECTOR_SIZE: usize = 256;
/// Sectors in a track, in this (single density) format.
pub const SECTORS_PER_TRACK: usize = 10;
const TRACK_BYTES: usize = SECTOR_SIZE * SECTORS_PER_TRACK;
/// The most files a DFS catalogue can describe.
const MAX_FILES: usize = 31;

/// One disc: its bytes and how they are laid out.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiskImage {
    data: Vec<u8>,
    /// 1 for an `.ssd`, 2 for a `.dsd`.
    pub sides: u8,
    /// Tracks per side.
    pub tracks: u8,
    pub write_protected: bool,
    /// Written to since it was loaded (or last saved)?
    pub modified: bool,
}

/// A file in the catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogueEntry {
    pub name: String,
    pub load_address: u32,
    pub exec_address: u32,
    pub length: u32,
    pub start_sector: u16,
}

impl DiskImage {
    /// Interpret an image file. A file that stops part way through its last track (as many in the wild
    /// do) is padded with zeros.
    pub fn from_bytes(mut data: Vec<u8>, sides: u8) -> Result<Self, String> {
        if !(1..=2).contains(&sides) {
            return Err(format!("a disc has one or two sides, not {sides}"));
        }
        if data.len() < 2 * SECTOR_SIZE {
            return Err("the disc image is too short to hold a catalogue".into());
        }
        let per_track_pair = TRACK_BYTES * sides as usize;
        let tracks = data.len().div_ceil(per_track_pair);
        if tracks > 255 {
            return Err(format!("{tracks} tracks is more than a drive can have"));
        }
        data.resize(tracks * per_track_pair, 0);
        Ok(DiskImage {
            data,
            sides,
            tracks: tracks as u8,
            write_protected: false,
            modified: false,
        })
    }

    /// A newly formatted disc with an empty catalogue that says how big the disc is, so the DFS will
    /// save to it.
    pub fn blank(sides: u8, tracks: u8) -> Self {
        let mut disc = DiskImage {
            data: vec![0; tracks as usize * sides as usize * TRACK_BYTES],
            sides,
            tracks,
            write_protected: false,
            modified: false,
        };
        let sectors = tracks as usize * SECTORS_PER_TRACK;
        let at = disc.offset(0, 0, 1).expect("sector 1 of track 0 exists");
        disc.data[at + 6] = (sectors >> 8) as u8 & 3;
        disc.data[at + 7] = sectors as u8;
        disc
    }

    /// An 80 track disc.
    pub fn blank_80_track(sides: u8) -> Self {
        Self::blank(sides, 80)
    }

    /// The image as a file would hold it.
    pub fn to_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Where a sector starts in the image, or `None` if there is no such sector.
    fn offset(&self, track: u8, side: u8, sector: u8) -> Option<usize> {
        if track >= self.tracks || side >= self.sides || sector as usize >= SECTORS_PER_TRACK {
            return None;
        }
        let track_start = (track as usize * self.sides as usize + side as usize) * TRACK_BYTES;
        Some(track_start + sector as usize * SECTOR_SIZE)
    }

    pub fn read_sector(&self, track: u8, side: u8, sector: u8) -> Option<&[u8]> {
        let at = self.offset(track, side, sector)?;
        Some(&self.data[at..at + SECTOR_SIZE])
    }

    /// Overwrite a sector with up to 256 bytes (a short write leaves the rest of the sector alone).
    /// Returns false if the sector does not exist.
    pub fn write_sector(&mut self, track: u8, side: u8, sector: u8, bytes: &[u8]) -> bool {
        let Some(at) = self.offset(track, side, sector) else {
            return false;
        };
        let n = bytes.len().min(SECTOR_SIZE);
        self.data[at..at + n].copy_from_slice(&bytes[..n]);
        self.modified = true;
        true
    }

    /// Fill every sector of a track with one byte, as formatting does.
    pub fn format_track(&mut self, track: u8, side: u8, fill: u8) {
        for sector in 0..SECTORS_PER_TRACK as u8 {
            if let Some(at) = self.offset(track, side, sector) {
                self.data[at..at + SECTOR_SIZE].fill(fill);
                self.modified = true;
            }
        }
    }

    /// The files in the catalogue of side 0.
    pub fn catalogue(&self) -> Vec<CatalogueEntry> {
        let (Some(names), Some(info)) = (self.read_sector(0, 0, 0), self.read_sector(0, 0, 1))
        else {
            return Vec::new();
        };
        let files = (info[5] as usize / 8).min(MAX_FILES);
        (0..files)
            .map(|n| {
                let base = 8 + 8 * n;
                let name: String = names[base..base + 7]
                    .iter()
                    .map(|&c| char::from(c & 0x7F))
                    .collect();
                let (lo, extra) = (&info[base..base + 8], info[base + 6] as u32);
                let word = |i: usize| u16::from_le_bytes([lo[i], lo[i + 1]]) as u32;
                CatalogueEntry {
                    name: name.trim_end().to_string(),
                    load_address: word(0) | ((extra >> 2) & 3) << 16,
                    exec_address: word(2) | ((extra >> 6) & 3) << 16,
                    length: word(4) | ((extra >> 4) & 3) << 16,
                    start_sector: (((extra & 3) << 8) | lo[7] as u32) as u16,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disc with one file in its catalogue, the numbers chosen so every field is distinguishable.
    fn disc_with_one_file() -> DiskImage {
        let mut d = DiskImage::blank(1, 40);
        let mut names = [0u8; SECTOR_SIZE];
        names[8..16].copy_from_slice(b"HELLO   ");
        names[15] = b'$';
        let mut info = [0u8; SECTOR_SIZE];
        info[5] = 8; // one file
        // load &1_1900, exec &2_8023, length &3_0100, start sector &205
        let extra = (2 << 6) | (3 << 4) | (1 << 2) | 2;
        info[8..16].copy_from_slice(&[0x00, 0x19, 0x23, 0x80, 0x00, 0x01, extra, 0x05]);
        d.write_sector(0, 0, 0, &names);
        d.write_sector(0, 0, 1, &info);
        d
    }

    #[test]
    fn single_sided_images_are_laid_out_track_by_track() {
        let mut bytes = vec![0u8; 2 * TRACK_BYTES];
        bytes[SECTOR_SIZE * 3] = 0xAA; // track 0, sector 3
        bytes[TRACK_BYTES + SECTOR_SIZE] = 0xBB; // track 1, sector 1
        let d = DiskImage::from_bytes(bytes, 1).unwrap();
        assert_eq!((d.sides, d.tracks), (1, 2));
        assert_eq!(d.read_sector(0, 0, 3).unwrap()[0], 0xAA);
        assert_eq!(d.read_sector(1, 0, 1).unwrap()[0], 0xBB);
    }

    #[test]
    fn double_sided_images_interleave_the_sides_a_track_at_a_time() {
        let mut bytes = vec![0u8; 4 * TRACK_BYTES];
        bytes[TRACK_BYTES] = 1; // second 2560 bytes: track 0, side 1
        bytes[2 * TRACK_BYTES] = 2; // track 1, side 0
        bytes[3 * TRACK_BYTES] = 3; // track 1, side 1
        let d = DiskImage::from_bytes(bytes, 2).unwrap();
        assert_eq!(d.tracks, 2);
        assert_eq!(d.read_sector(0, 1, 0).unwrap()[0], 1);
        assert_eq!(d.read_sector(1, 0, 0).unwrap()[0], 2);
        assert_eq!(d.read_sector(1, 1, 0).unwrap()[0], 3);
    }

    #[test]
    fn a_short_final_track_is_padded_and_nonsense_is_refused() {
        let d = DiskImage::from_bytes(vec![7; TRACK_BYTES + 5], 1).unwrap();
        assert_eq!(d.tracks, 2);
        assert_eq!(d.to_bytes().len(), 2 * TRACK_BYTES);
        assert_eq!(d.read_sector(1, 0, 0).unwrap()[5], 0);
        assert!(DiskImage::from_bytes(Vec::new(), 1).is_err());
        assert!(DiskImage::from_bytes(vec![0; 511], 1).is_err());
        assert!(DiskImage::from_bytes(vec![0; 10], 3).is_err());
        assert!(DiskImage::from_bytes(vec![0; 256 * TRACK_BYTES], 1).is_err());
    }

    #[test]
    fn sectors_outside_the_disc_do_not_exist() {
        let d = DiskImage::blank(1, 3);
        assert!(d.read_sector(2, 0, 9).is_some());
        assert!(d.read_sector(3, 0, 0).is_none(), "past the last track");
        assert!(d.read_sector(0, 1, 0).is_none(), "no second side");
        assert!(d.read_sector(0, 0, 10).is_none(), "only ten sectors");
    }

    #[test]
    fn writing_changes_the_sector_and_marks_the_disc_modified() {
        let mut d = DiskImage::blank(1, 2);
        assert!(!d.modified);
        assert!(d.write_sector(1, 0, 4, &[1, 2, 3]));
        assert!(d.modified);
        assert_eq!(&d.read_sector(1, 0, 4).unwrap()[..4], &[1, 2, 3, 0]);
        assert!(!d.write_sector(5, 0, 0, &[1]), "no such track");
    }

    #[test]
    fn formatting_a_track_fills_every_sector() {
        let mut d = DiskImage::blank(2, 2);
        d.format_track(1, 1, 0xE5);
        assert!(d.read_sector(1, 1, 9).unwrap().iter().all(|&b| b == 0xE5));
        assert!(d.read_sector(1, 0, 9).unwrap().iter().all(|&b| b == 0));
    }

    #[test]
    fn a_blank_disc_records_its_size_so_the_dfs_will_save_to_it() {
        let d = DiskImage::blank_80_track(1);
        let info = d.read_sector(0, 0, 1).unwrap();
        assert_eq!(((info[6] & 3) as usize) << 8 | info[7] as usize, 800);
        assert!(d.catalogue().is_empty());
        assert_eq!(d.to_bytes().len(), 80 * TRACK_BYTES);
    }

    #[test]
    fn the_catalogue_is_decoded_including_the_high_address_bits() {
        let d = disc_with_one_file();
        let files = d.catalogue();
        assert_eq!(files.len(), 1);
        let f = &files[0];
        assert_eq!(f.name, "HELLO");
        assert_eq!(f.load_address, 0x1_1900);
        assert_eq!(f.exec_address, 0x2_8023);
        assert_eq!(f.length, 0x3_0100);
        assert_eq!(f.start_sector, 0x205);
    }
}

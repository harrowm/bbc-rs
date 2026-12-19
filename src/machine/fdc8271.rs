//! The Intel 8271 floppy disc controller of the BBC Micro Model B, with up to two single density drives.
//!
//! The CPU sees five things at `FE80`-`FE84`:
//!
//! | address | read             | write                       |
//! |---------|------------------|-----------------------------|
//! | `FE80`  | status           | command                     |
//! | `FE81`  | result           | parameter                   |
//! | `FE82`  | -                | reset (bit 0 holds it)      |
//! | `FE84`  | data             | data                        |
//!
//! **Status** bits: 7 command busy, 6 command register full, 5 parameter register full, 4 result register
//! full, 3 interrupt (INT), 2 non-DMA data request (NDRQ). The BBC wires INT to the 6502's NMI, so every
//! byte of a sector transfer and the end of every command raise an NMI; reading the data or the result
//! register lowers it again.
//!
//! **Commands** are written with the drive in bits 7-6 (`01` drive 0, `10` drive 1) and the operation in
//! bits 5-0, followed by the operation's parameters. Everything the Disc Filing System uses is here:
//! read, write and verify data, read ID, format, seek, read drive status, specify, and the special
//! registers. Scan commands are recognised and refused.
//!
//! **Time.** The chip runs at 1 MHz and is ticked at that rate. The disc turns at 300 rpm (200,000 ticks a
//! revolution) and a track holds ten 256 byte sectors, one every 20,000 ticks, with the data of a sector
//! arriving a byte every 64 ticks (64 us, 125 kbit/s). Finding a sector therefore costs the wait for it to
//! come round, and a multi-sector transfer of consecutive sectors streams at full speed, as on the real
//! machine. Head movement costs the specified step rate and settle time.
//!
//! Reference: Intel 8271 data sheet (the command, status, result, special-register and track-format pages; checked
//! against the code on 2026-12-19), the BBC Micro Advanced User Guide (the disc filing chapter) and the Acorn DFS
//! manuals. What the data sheet does not say (the BBC's wiring of drive select and side, the 8271's internal
//! delays) is listed in `docs/verify.md`.

use serde::{Deserialize, Serialize};

use super::disk::{DiskImage, SECTOR_SIZE, SECTORS_PER_TRACK};

/// Ticks (1 MHz) for the disc to turn once: the data sheet's mini-diskette track is 3125 bytes, and at 64 us a
/// byte that is the 200 ms of a 300 rpm turn.
const REVOLUTION: u32 = 3125 * BYTE_TICKS;
/// Ticks per data byte.
const BYTE_TICKS: u32 = 64;
/// Where the first ID field starts: after the index, gap 1 is 16 bytes of `FF` and 6 of sync.
const FIRST_ID: u32 = 22 * BYTE_TICKS;
/// Ticks one sector occupies: ID field (7 bytes), gap 2 (11 + 6), data field (mark, 256, 2 CRC = 259) and
/// gap 3 (21 + 6), 310 bytes in all.
const SLOT: u32 = 310 * BYTE_TICKS;
/// Ticks from the start of a sector's ID field to its first data byte: the ID field, gap 2 and the data mark.
const DATA_OFFSET: u32 = (7 + 17 + 1) * BYTE_TICKS;
const _: () = assert!(FIRST_ID + SECTORS_PER_TRACK as u32 * SLOT <= REVOLUTION);
/// Ticks the chip takes to start a command.
const START_TICKS: u32 = 100;
/// Revolutions the chip searches for a sector before giving up: "within one complete revolution of the
/// diskette (two index marks encountered)".
const SEARCH_REVOLUTIONS: u32 = 1;
/// What a formatted sector is filled with.
const FORMAT_FILL: u8 = 0xE5;

/// Status register bits.
mod status {
    pub const BUSY: u8 = 0x80;
    pub const RESULT_FULL: u8 = 0x10;
    pub const INT: u8 = 0x08;
    pub const NDRQ: u8 = 0x04;
}

/// Result codes (the "completion" byte).
mod code {
    pub const OK: u8 = 0x00;
    pub const LATE_DATA: u8 = 0x0A;
    pub const NOT_READY: u8 = 0x10;
    pub const WRITE_PROTECTED: u8 = 0x12;
    pub const NOT_FOUND: u8 = 0x18;
    pub const UNSUPPORTED: u8 = 0x1E;
}

/// Operations (the low six bits of a command).
mod op {
    pub const SCAN: u8 = 0x00;
    pub const SCAN_DELETED: u8 = 0x04;
    pub const WRITE: u8 = 0x0B;
    pub const WRITE_DELETED: u8 = 0x0F;
    pub const READ: u8 = 0x13;
    pub const READ_DELETED: u8 = 0x17;
    pub const READ_ID: u8 = 0x1B;
    pub const VERIFY: u8 = 0x1F;
    pub const FORMAT: u8 = 0x23;
    pub const SEEK: u8 = 0x29;
    pub const DRIVE_STATUS: u8 = 0x2C;
    pub const SPECIFY: u8 = 0x35;
    pub const WRITE_SPECIAL: u8 = 0x3A;
    pub const READ_SPECIAL: u8 = 0x3D;
}

/// Special register numbers.
mod reg {
    pub const TRACK0: u8 = 0x12;
    pub const MODE: u8 = 0x17;
    pub const TRACK1: u8 = 0x1A;
    pub const DRIVE_INPUT: u8 = 0x22;
    pub const DRIVE_OUTPUT: u8 = 0x23;
}

/// Bit of the drive output port that picks the side.
const OUTPUT_SIDE: u8 = 0x20;

/// What the chip is doing between ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Idle,
    /// Counting down to the start of the command proper.
    Starting,
    /// Stepping the head towards the wanted track.
    Seeking,
    /// Waiting for the wanted sector to come round to its data.
    Finding,
    /// Passing data bytes to or from the CPU, one every `BYTE_TICKS`.
    Transferring,
    /// Waiting out a revolution (a format) or the search for a missing sector.
    Spinning,
}

/// A sector operation in progress.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Job {
    op: u8,
    drive: usize,
    /// The track the command asked for.
    track: u8,
    /// The next sector to handle, and how many are left including it.
    sector: u8,
    left: u8,
    /// Bytes moved so far in this sector (or ID, when reading IDs; bytes of the current ID, in a format).
    done: usize,
    buffer: Vec<u8>,
    /// A byte has been requested from the CPU, or offered to it, and must be taken by the next byte time.
    pending: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fdc8271 {
    pub drives: [Option<DiskImage>; 2],
    status: u8,
    result: u8,
    data: u8,
    reset_held: bool,

    command: u8,
    params: Vec<u8>,
    wanted: usize,

    phase: Phase,
    timer: u32,
    /// Where the disc is in its turn, in ticks since the index hole.
    angle: u32,
    job: Option<Job>,

    /// The controller's own idea of where each head is, and where each head really is.
    track_register: [u8; 2],
    head: [u8; 2],
    mode: u8,
    drive_output: u8,
    /// Step rate and head settle time, in ticks per step and ticks.
    step_ticks: u32,
    settle_ticks: u32,
}

impl Default for Fdc8271 {
    fn default() -> Self {
        Self::new()
    }
}

/// How many parameters a command takes.
fn parameter_count(operation: u8) -> usize {
    match operation {
        op::SCAN | op::SCAN_DELETED => 5,
        op::WRITE | op::WRITE_DELETED | op::READ | op::READ_DELETED | op::VERIFY | op::READ_ID => 3,
        op::FORMAT => 5,
        op::SEEK | op::READ_SPECIAL => 1,
        op::SPECIFY => 4,
        op::WRITE_SPECIAL => 2,
        _ => 0,
    }
}

impl Fdc8271 {
    pub fn new() -> Self {
        Fdc8271 {
            drives: [None, None],
            status: 0,
            result: 0,
            data: 0,
            reset_held: false,
            command: 0,
            params: Vec::new(),
            wanted: 0,
            phase: Phase::Idle,
            timer: 0,
            angle: 0,
            job: None,
            track_register: [0; 2],
            head: [0; 2],
            mode: 0,
            drive_output: 0,
            step_ticks: 6_000,
            settle_ticks: 20_000,
        }
    }

    /// The reset pin: forget the command in progress and the controller's registers. The discs stay.
    pub fn reset(&mut self) {
        let drives = std::mem::take(&mut self.drives);
        let (head, angle) = (self.head, self.angle);
        *self = Fdc8271::new();
        self.drives = drives;
        self.head = head;
        self.angle = angle;
    }

    /// Is the NMI line low (the INT output high)?
    pub fn nmi_asserted(&self) -> bool {
        self.status & status::INT != 0
    }

    pub fn is_busy(&self) -> bool {
        self.status & status::BUSY != 0
    }

    pub fn status_byte(&self) -> u8 {
        self.status
    }

    /// Which track a drive's head is over.
    pub fn current_track(&self, drive: usize) -> u8 {
        self.head[drive & 1]
    }

    // ---- The CPU's side ----------------------------------------------------------------------

    pub fn read(&mut self, addr: u16) -> u8 {
        match addr & 7 {
            0 => self.status,
            1 => {
                self.status &= !(status::RESULT_FULL | status::INT);
                self.result
            }
            4..=7 => {
                self.status &= !(status::NDRQ | status::INT);
                self.data
            }
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, value: u8) {
        match addr & 7 {
            0 => self.write_command(value),
            1 => self.write_parameter(value),
            2 => {
                let hold = value & 1 != 0;
                if hold && !self.reset_held {
                    self.reset();
                }
                self.reset_held = hold;
            }
            4..=7 => {
                self.data = value;
                self.status &= !(status::NDRQ | status::INT);
            }
            _ => {}
        }
    }

    fn write_command(&mut self, value: u8) {
        if self.reset_held || self.is_busy() {
            return;
        }
        self.command = value;
        self.params.clear();
        self.wanted = parameter_count(value & 0x3F);
        self.status = (self.status & !(status::RESULT_FULL | status::INT)) | status::BUSY;
        if self.wanted == 0 {
            self.begin();
        }
    }

    fn write_parameter(&mut self, value: u8) {
        if !self.is_busy() || self.params.len() >= self.wanted || self.phase != Phase::Idle {
            return;
        }
        self.params.push(value);
        if self.params.len() == self.wanted {
            self.begin();
        }
    }

    // ---- Starting commands -------------------------------------------------------------------

    /// The drive a command selected, if it chose one.
    fn selected(&self) -> Option<usize> {
        match self.command >> 6 {
            1 => Some(0),
            2 => Some(1),
            _ => None,
        }
    }

    fn ready(&self, drive: usize) -> bool {
        self.drives[drive].is_some()
    }

    fn side(&self) -> u8 {
        u8::from(self.drive_output & OUTPUT_SIDE != 0)
    }

    /// Finish the command: the result code goes in the result register and INT is raised.
    fn finish(&mut self, code: u8) {
        self.result = code;
        self.status =
            (self.status & !(status::BUSY | status::NDRQ)) | status::RESULT_FULL | status::INT;
        self.phase = Phase::Idle;
        self.job = None;
    }

    /// Finish a command whose result is only read back, without an interrupt.
    fn finish_quietly(&mut self, value: u8) {
        self.result = value;
        self.status =
            (self.status & !(status::BUSY | status::NDRQ | status::INT)) | status::RESULT_FULL;
        self.phase = Phase::Idle;
    }

    fn finish_silently(&mut self) {
        self.status &= !(status::BUSY | status::NDRQ | status::INT);
        self.phase = Phase::Idle;
    }

    fn begin(&mut self) {
        let operation = self.command & 0x3F;
        let p = self.params.clone();
        match operation {
            op::DRIVE_STATUS => {
                let value = self.drive_status();
                self.finish_quietly(value);
            }
            op::SPECIFY => {
                match p[0] {
                    0x0D => {
                        self.step_ticks = u32::from(p[1]) * 2_000;
                        self.settle_ticks = u32::from(p[2]) * 2_000;
                    }
                    0x10 => self.track_register[0] = p[3],
                    0x18 => self.track_register[1] = p[3],
                    _ => {}
                }
                self.finish_silently();
            }
            op::WRITE_SPECIAL => {
                self.write_special(p[0], p[1]);
                self.finish_silently();
            }
            op::READ_SPECIAL => {
                let value = self.read_special(p[0]);
                self.finish_quietly(value);
            }
            op::SCAN | op::SCAN_DELETED => self.finish(code::UNSUPPORTED),
            op::SEEK
            | op::READ
            | op::READ_DELETED
            | op::VERIFY
            | op::WRITE
            | op::WRITE_DELETED
            | op::READ_ID
            | op::FORMAT => self.begin_disc_command(operation, &p),
            _ => self.finish(code::UNSUPPORTED),
        }
    }

    fn begin_disc_command(&mut self, operation: u8, p: &[u8]) {
        let Some(drive) = self.selected() else {
            return self.finish(code::NOT_READY);
        };
        // The chip drives the select lines itself, and leaves the other output bits alone.
        self.drive_output = (self.drive_output & 0x3F) | (self.command & 0xC0);
        if !self.ready(drive) {
            return self.finish(code::NOT_READY);
        }
        let writing = matches!(operation, op::WRITE | op::WRITE_DELETED | op::FORMAT);
        if writing
            && self.drives[drive]
                .as_ref()
                .is_some_and(|d| d.write_protected)
        {
            return self.finish(code::WRITE_PROTECTED);
        }
        let (sector, left) = match operation {
            op::SEEK => (0, 0),
            op::FORMAT => (0, p[2] & 0x1F),
            op::READ_ID => (0, p[2] & 0x1F),
            _ => {
                if p[2] >> 5 != 1 {
                    return self.finish(code::UNSUPPORTED); // only 256 byte sectors are modelled
                }
                (p[1], p[2] & 0x1F)
            }
        };
        self.job = Some(Job {
            op: operation,
            drive,
            track: p[0],
            sector,
            left,
            done: 0,
            buffer: Vec::new(),
            pending: false,
        });
        self.phase = Phase::Starting;
        self.timer = START_TICKS;
    }

    fn drive_status(&self) -> u8 {
        let mut value = 0;
        if self.ready(0) {
            value |= 0x04;
        }
        if self.ready(1) {
            value |= 0x40;
        }
        if let Some(d) = self.selected() {
            // From the data sheet: bit 1 track 0, bit 3 write protect (bit 4 is the index pulse, bit 5 write
            // fault, bit 0 the count/optional input; none of those is modelled).
            if self.head[d] == 0 {
                value |= 0x02;
            }
            if self.drives[d]
                .as_ref()
                .is_some_and(|disc| disc.write_protected)
            {
                value |= 0x08;
            }
        }
        value
    }

    fn write_special(&mut self, register: u8, value: u8) {
        match register {
            reg::TRACK0 => self.track_register[0] = value,
            reg::TRACK1 => self.track_register[1] = value,
            reg::MODE => self.mode = value,
            reg::DRIVE_OUTPUT => self.drive_output = value,
            _ => {}
        }
    }

    fn read_special(&self, register: u8) -> u8 {
        match register {
            reg::TRACK0 => self.track_register[0],
            reg::TRACK1 => self.track_register[1],
            reg::MODE => self.mode,
            reg::DRIVE_OUTPUT => self.drive_output,
            reg::DRIVE_INPUT => self.drive_status(),
            _ => 0xFF,
        }
    }

    // ---- Time --------------------------------------------------------------------------------

    /// One 1 MHz tick.
    pub fn tick(&mut self) {
        self.angle += 1;
        if self.angle == REVOLUTION {
            self.angle = 0;
        }
        if self.phase == Phase::Idle || self.timer == 0 {
            return;
        }
        self.timer -= 1;
        if self.timer == 0 {
            self.advance();
        }
    }

    /// Ticks until a sector's data begins passing under the head.
    fn wait_for_data(&self, sector: u8) -> u32 {
        let start = FIRST_ID + u32::from(sector) * SLOT + DATA_OFFSET;
        (start + REVOLUTION - self.angle) % REVOLUTION
    }

    fn advance(&mut self) {
        match self.phase {
            Phase::Idle => {}
            Phase::Starting => self.after_start(),
            Phase::Seeking => self.after_seek(),
            Phase::Finding => self.after_found(),
            Phase::Transferring => self.transfer_byte(),
            Phase::Spinning => self.after_spin(),
        }
    }

    fn job(&mut self) -> &mut Job {
        self.job.as_mut().expect("a disc command is running")
    }

    fn after_start(&mut self) {
        let (drive, track) = {
            let j = self.job();
            (j.drive, j.track)
        };
        let steps = u32::from(self.track_register[drive].abs_diff(track));
        // Seeking to track 0 recalibrates: the head steps until it reaches the stop.
        let steps = if track == 0 && self.head[drive] > 0 {
            steps.max(u32::from(self.head[drive]))
        } else {
            steps
        };
        if steps == 0 {
            return self.after_seek();
        }
        self.phase = Phase::Seeking;
        self.timer = steps * self.step_ticks + self.settle_ticks;
    }

    fn after_seek(&mut self) {
        let (drive, track, operation) = {
            let j = self.job();
            (j.drive, j.track, j.op)
        };
        let tracks = self.drives[drive].as_ref().map_or(0, |d| d.tracks);
        self.head[drive] = if track == 0 {
            0
        } else {
            track.min(tracks.saturating_sub(1))
        };
        self.track_register[drive] = track;
        match operation {
            op::SEEK => self.finish(code::OK),
            op::FORMAT => {
                // Formatting starts at the index hole.
                self.phase = Phase::Spinning;
                self.timer = (REVOLUTION - self.angle).max(1);
            }
            op::READ_ID => self.find_next_id(),
            _ => self.find_sector(),
        }
    }

    /// Does the sector the job wants exist on the track the head is on?
    fn sector_present(&self, drive: usize, sector: u8) -> bool {
        let Some(disc) = self.drives[drive].as_ref() else {
            return false;
        };
        let j = self.job.as_ref().expect("a job");
        // The IDs on the disc record the track they were formatted on, which is where they physically are.
        self.head[drive] == j.track
            && disc
                .read_sector(self.head[drive], self.side(), sector)
                .is_some()
    }

    fn find_sector(&mut self) {
        let (drive, sector) = {
            let j = self.job();
            (j.drive, j.sector)
        };
        if self.sector_present(drive, sector) {
            self.phase = Phase::Finding;
            self.timer = self.wait_for_data(sector).max(1);
        } else {
            self.phase = Phase::Spinning;
            self.timer = SEARCH_REVOLUTIONS * REVOLUTION;
        }
    }

    fn find_next_id(&mut self) {
        // The next ID field to pass under the head.
        // The first ID field that starts after the head's present position, or the first on the next turn.
        let (next, wait) = (0..SECTORS_PER_TRACK as u32)
            .map(|n| (n, FIRST_ID + n * SLOT))
            .find(|&(_, start)| start > self.angle)
            .map_or((0, REVOLUTION - self.angle + FIRST_ID), |(n, start)| {
                (n, start - self.angle)
            });
        let drive = self.job().drive;
        let (track, side) = (self.head[drive], self.side());
        let j = self.job();
        j.sector = next as u8;
        j.buffer = vec![track, side, next as u8, 1];
        j.done = 0;
        self.phase = Phase::Finding;
        self.timer = wait.max(1) + 7 * BYTE_TICKS;
    }

    fn after_spin(&mut self) {
        let operation = self.job().op;
        if operation == op::FORMAT {
            // A revolution has gone by: ask for the ID of each sector, one per slot.
            self.phase = Phase::Transferring;
            let j = self.job();
            (j.done, j.sector, j.pending) = (0, 0, false);
            self.transfer_byte();
        } else {
            self.finish(code::NOT_FOUND);
        }
    }

    fn after_found(&mut self) {
        self.job().done = 0;
        self.job().pending = false;
        let operation = self.job().op;
        match operation {
            op::READ | op::READ_DELETED => {
                let (drive, sector) = {
                    let j = self.job();
                    (j.drive, j.sector)
                };
                let side = self.side();
                let track = self.head[drive];
                let bytes = self.drives[drive]
                    .as_ref()
                    .and_then(|d| d.read_sector(track, side, sector))
                    .map(<[u8]>::to_vec)
                    .unwrap_or_default();
                self.job().buffer = bytes;
            }
            op::WRITE | op::WRITE_DELETED => self.job().buffer = vec![0; SECTOR_SIZE],
            op::VERIFY => self.job().buffer = vec![0; SECTOR_SIZE],
            _ => {}
        }
        self.phase = Phase::Transferring;
        // The first byte is ready (or wanted) straight away.
        self.transfer_byte();
    }

    /// One data byte time has come round.
    fn transfer_byte(&mut self) {
        let untaken = self.status & status::NDRQ != 0;
        let operation = self.job().op;
        match operation {
            op::READ | op::READ_DELETED | op::READ_ID => {
                if self.job().pending && untaken {
                    return self.finish(code::LATE_DATA); // the CPU never took the last byte
                }
                let data = {
                    let j = self.job();
                    if j.done == j.buffer.len() {
                        return self.end_of_unit();
                    }
                    j.done += 1;
                    j.pending = true;
                    j.buffer[j.done - 1]
                };
                self.data = data;
                self.request_byte();
                self.timer = BYTE_TICKS;
            }
            op::WRITE | op::WRITE_DELETED => {
                if self.job().pending {
                    if untaken {
                        return self.finish(code::LATE_DATA); // the CPU did not supply the byte in time
                    }
                    let byte = self.data;
                    let j = self.job();
                    j.buffer[j.done - 1] = byte;
                    j.pending = false;
                }
                if self.job().done == SECTOR_SIZE {
                    return self.end_of_unit();
                }
                let j = self.job();
                j.done += 1;
                j.pending = true;
                self.request_byte();
                self.timer = BYTE_TICKS;
            }
            op::VERIFY => {
                // Nothing moves, but a verify takes as long as a read.
                if self.job().done == SECTOR_SIZE {
                    return self.end_of_unit();
                }
                self.job().done += 1;
                self.timer = BYTE_TICKS;
            }
            op::FORMAT => {
                if self.job().pending {
                    if untaken {
                        return self.finish(code::LATE_DATA);
                    }
                    let j = self.job();
                    j.pending = false;
                    j.done += 1;
                    if j.done == 4 {
                        // That was a whole sector ID; the next one is a slot away.
                        j.done = 0;
                        j.sector += 1;
                        if j.sector >= j.left {
                            return self.end_of_unit();
                        }
                        self.timer = SLOT - 3 * BYTE_TICKS;
                        return;
                    }
                }
                self.job().pending = true;
                self.request_byte();
                self.timer = BYTE_TICKS;
            }
            _ => self.finish(code::UNSUPPORTED),
        }
    }

    fn request_byte(&mut self) {
        self.status |= status::NDRQ | status::INT;
    }

    /// A sector (or ID, or the format) is complete: store it and go on to the next, or finish.
    fn end_of_unit(&mut self) {
        let (operation, drive, sector, left) = {
            let j = self.job();
            (j.op, j.drive, j.sector, j.left)
        };
        let (track, side) = (self.head[drive], self.side());
        match operation {
            op::WRITE | op::WRITE_DELETED => {
                let bytes = self.job().buffer.clone();
                if let Some(d) = self.drives[drive].as_mut() {
                    d.write_sector(track, side, sector, &bytes);
                }
            }
            op::FORMAT => {
                if let Some(d) = self.drives[drive].as_mut() {
                    d.format_track(track, side, FORMAT_FILL);
                }
                return self.finish(code::OK);
            }
            _ => {}
        }
        if left > 1 {
            let j = self.job();
            j.left -= 1;
            j.sector += 1;
            j.done = 0;
            j.pending = false;
            if operation == op::READ_ID {
                return self.find_next_id();
            }
            if self.sector_present(drive, sector + 1) {
                self.phase = Phase::Finding;
                self.timer = self.wait_for_data(sector + 1).max(1);
            } else {
                self.phase = Phase::Spinning;
                self.timer = SEARCH_REVOLUTIONS * REVOLUTION;
            }
        } else {
            self.finish(code::OK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVE0: u8 = 0x40;
    const DRIVE1: u8 = 0x80;

    /// A disc whose sector `n` of track `t` starts with the bytes `t`, `n` then a counting pattern.
    fn patterned(tracks: u8) -> DiskImage {
        let mut d = DiskImage::blank(1, tracks);
        for t in 0..tracks {
            for s in 0..SECTORS_PER_TRACK as u8 {
                let bytes: Vec<u8> = (0..SECTOR_SIZE)
                    .map(|i| {
                        if i == 0 {
                            t
                        } else if i == 1 {
                            s
                        } else {
                            i as u8
                        }
                    })
                    .collect();
                d.write_sector(t, 0, s, &bytes);
            }
        }
        d.modified = false;
        d
    }

    fn controller() -> Fdc8271 {
        let mut f = Fdc8271::new();
        f.drives[0] = Some(patterned(10));
        f
    }

    fn command(f: &mut Fdc8271, bytes: &[u8]) {
        f.write(0, bytes[0]);
        for &p in &bytes[1..] {
            f.write(1, p);
        }
    }

    /// Run until the command ends, feeding or collecting data as the controller asks.
    /// Returns the bytes read and the result code.
    fn run(f: &mut Fdc8271, to_write: &[u8]) -> (Vec<u8>, u8) {
        let (mut got, mut fed) = (Vec::new(), 0);
        for _ in 0..5_000_000u32 {
            f.tick();
            let s = f.status_byte();
            if s & status::NDRQ != 0 {
                if f.job
                    .as_ref()
                    .is_some_and(|j| matches!(j.op, op::WRITE | op::FORMAT))
                {
                    f.write(4, *to_write.get(fed).unwrap_or(&0));
                    fed += 1;
                } else {
                    got.push(f.read(4));
                }
            } else if s & status::BUSY == 0 {
                break;
            }
        }
        assert_eq!(
            f.status_byte() & status::INT,
            status::INT,
            "ended with an interrupt"
        );
        let code = f.read(1);
        assert!(!f.nmi_asserted(), "reading the result lowers NMI");
        (got, code)
    }

    #[test]
    fn reading_a_sector_returns_its_256_bytes_and_a_good_result() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::READ, 3, 4, (1 << 5) | 1]);
        let (data, code) = run(&mut f, &[]);
        assert_eq!(code, code::OK);
        assert_eq!(data.len(), 256);
        assert_eq!(&data[..4], &[3, 4, 2, 3]);
    }

    #[test]
    fn reading_several_sectors_streams_them_in_order() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::READ, 0, 8, (1 << 5) | 2]);
        let (data, code) = run(&mut f, &[]);
        assert_eq!(code, code::OK);
        assert_eq!(data.len(), 512);
        assert_eq!(data[1], 8);
        assert_eq!(data[257], 9);
    }

    #[test]
    fn consecutive_sectors_arrive_without_losing_a_revolution() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::READ, 0, 0, (1 << 5) | 10]);
        let mut ticks = 0u32;
        while f.is_busy() {
            f.tick();
            ticks += 1;
            if f.status_byte() & status::NDRQ != 0 {
                f.read(4);
            }
        }
        // A whole track in one go takes about one turn of the disc plus the wait to start, not ten.
        assert!(ticks < 2 * REVOLUTION + 20_000, "{ticks} ticks");
    }

    #[test]
    fn the_head_steps_to_the_track_and_the_seek_takes_time() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::SEEK, 7]);
        let mut ticks = 0;
        while f.is_busy() {
            f.tick();
            ticks += 1;
        }
        assert!(ticks >= 7 * f.step_ticks, "{ticks}");
        assert_eq!(f.current_track(0), 7);
        assert_eq!(f.read(1), code::OK);
    }

    #[test]
    fn writing_a_sector_stores_it_and_marks_the_disc_modified() {
        let mut f = controller();
        let data: Vec<u8> = (0..=255).rev().collect();
        command(&mut f, &[DRIVE0 | op::WRITE, 2, 5, (1 << 5) | 1]);
        let (_, code) = run(&mut f, &data);
        assert_eq!(code, code::OK);
        let d = f.drives[0].as_ref().unwrap();
        assert_eq!(d.read_sector(2, 0, 5).unwrap(), &data[..]);
        assert!(d.modified);
        assert_eq!(
            d.read_sector(2, 0, 4).unwrap()[1],
            4,
            "the neighbour is untouched"
        );
    }

    #[test]
    fn a_write_protected_disc_refuses_writes_and_formats() {
        let mut f = controller();
        f.drives[0].as_mut().unwrap().write_protected = true;
        command(&mut f, &[DRIVE0 | op::WRITE, 0, 0, (1 << 5) | 1]);
        assert_eq!(f.read(1), code::WRITE_PROTECTED);
        command(&mut f, &[DRIVE0 | op::FORMAT, 0, 0x21, (1 << 5) | 10, 0, 0]);
        assert_eq!(f.read(1), code::WRITE_PROTECTED);
        assert!(!f.drives[0].as_ref().unwrap().modified);
    }

    #[test]
    fn a_missing_sector_or_disc_is_reported() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::READ, 3, 12, (1 << 5) | 1]);
        let (data, code) = run(&mut f, &[]);
        assert!(data.is_empty());
        assert_eq!(code, code::NOT_FOUND);
        command(&mut f, &[DRIVE1 | op::READ, 0, 0, (1 << 5) | 1]);
        assert_eq!(f.read(1), code::NOT_READY, "no disc in drive 1");
        command(&mut f, &[op::READ, 0, 0, (1 << 5) | 1]);
        assert_eq!(f.read(1), code::NOT_READY, "no drive selected");
        command(&mut f, &[DRIVE0 | op::READ, 40, 0, (1 << 5) | 1]);
        let (_, code) = run(&mut f, &[]);
        assert_eq!(code, code::NOT_FOUND, "past the last track");
    }

    #[test]
    fn a_byte_the_cpu_does_not_take_in_time_is_a_late_data_error() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::READ, 0, 0, (1 << 5) | 1]);
        for _ in 0..2 * REVOLUTION {
            f.tick();
            if !f.is_busy() {
                break;
            }
        }
        assert!(!f.is_busy(), "the transfer gave up");
        assert_eq!(f.read(1), code::LATE_DATA);
    }

    #[test]
    fn formatting_a_track_fills_it_with_the_fill_byte() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::FORMAT, 4, 0x21, (1 << 5) | 10, 0, 0]);
        let ids: Vec<u8> = (0..10u8).flat_map(|s| [4, 0, s, 1]).collect();
        let (_, code) = run(&mut f, &ids);
        assert_eq!(code, code::OK);
        let d = f.drives[0].as_ref().unwrap();
        assert!(
            d.read_sector(4, 0, 7)
                .unwrap()
                .iter()
                .all(|&b| b == FORMAT_FILL)
        );
        assert_eq!(
            d.read_sector(5, 0, 7).unwrap()[1],
            7,
            "other tracks are untouched"
        );
    }

    #[test]
    fn read_id_reports_track_side_sector_and_size() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::READ_ID, 0, 0, 2]);
        let (ids, code) = run(&mut f, &[]);
        assert_eq!(code, code::OK);
        assert_eq!(ids.len(), 8);
        assert_eq!((ids[0], ids[1], ids[3]), (0, 0, 1));
        assert_eq!(
            (ids[6] + 10 - ids[2]) % 10,
            1,
            "consecutive IDs follow each other"
        );
    }

    #[test]
    fn special_registers_hold_what_was_written() {
        let mut f = controller();
        command(&mut f, &[op::WRITE_SPECIAL, reg::TRACK0, 33]);
        command(&mut f, &[op::READ_SPECIAL, reg::TRACK0]);
        assert_eq!(f.read(1), 33);
        assert!(!f.is_busy());
        assert!(!f.nmi_asserted(), "reading a register raises no interrupt");
    }

    #[test]
    fn drive_status_shows_which_drives_hold_discs() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::DRIVE_STATUS]);
        let s = f.read(1);
        assert_eq!(s & 0x04, 0x04, "drive 0 ready");
        assert_eq!(s & 0x40, 0, "drive 1 not ready");
        assert_eq!(s & 0x02, 0x02, "head on track 0");
        assert_eq!(s & 0x08, 0, "not write protected");
        f.drives[1] = Some(patterned(2));
        command(&mut f, &[DRIVE0 | op::DRIVE_STATUS]);
        assert_eq!(f.read(1) & 0x40, 0x40);
    }

    #[test]
    fn drive_status_follows_the_data_sheet_bit_layout() {
        // Data sheet, Read Drive Status: D6 ready 1, D4 index, D3 write protect, D2 ready 0, D1 track 0.
        let mut f = controller();
        f.drives[0].as_mut().unwrap().write_protected = true;
        command(&mut f, &[DRIVE0 | op::DRIVE_STATUS]);
        assert_eq!(f.read(1), 0x04 | 0x02 | 0x08);
        command(&mut f, &[DRIVE0 | op::SEEK, 3]);
        run(&mut f, &[]);
        command(&mut f, &[DRIVE0 | op::DRIVE_STATUS]);
        assert_eq!(f.read(1), 0x04 | 0x08, "off track 0 the bit goes");
    }

    #[test]
    fn a_missing_sector_is_given_up_after_one_revolution() {
        // "within one complete revolution of the diskette (two index marks encountered)".
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::READ, 0, 200, 0x21]);
        let mut ticks = 0u32;
        while f.status_byte() & status::BUSY != 0 && ticks < 2 * REVOLUTION {
            f.tick();
            ticks += 1;
        }
        assert!(
            ticks > REVOLUTION - 1_000 && ticks < REVOLUTION + 5_000,
            "took {ticks} ticks"
        );
        assert_eq!(f.read(1), code::NOT_FOUND);
    }

    #[test]
    fn the_track_layout_is_the_data_sheets() {
        // 10 sectors of 256 bytes: gap 1 is 22 bytes, then a sector is 7 + 17 + 259 + 27 = 310 bytes.
        assert_eq!(FIRST_ID, 22 * 64);
        assert_eq!(SLOT, 310 * 64);
        assert_eq!(DATA_OFFSET, 25 * 64);
        // The last sector ends (before gap 4's 30 bytes) inside the 3125 byte track.
        assert_eq!(REVOLUTION, 3125 * 64);
        const { assert!(FIRST_ID + 9 * SLOT + 283 * 64 + 30 * 64 == REVOLUTION) };
    }

    #[test]
    fn the_side_bit_of_the_output_port_chooses_the_side() {
        let mut f = Fdc8271::new();
        let mut d = DiskImage::blank(2, 3);
        d.write_sector(1, 0, 2, &[0x11]);
        d.write_sector(1, 1, 2, &[0x22]);
        f.drives[0] = Some(d);
        command(&mut f, &[DRIVE0 | op::READ, 1, 2, (1 << 5) | 1]);
        assert_eq!(run(&mut f, &[]).0[0], 0x11);
        command(&mut f, &[op::WRITE_SPECIAL, reg::DRIVE_OUTPUT, OUTPUT_SIDE]);
        command(&mut f, &[DRIVE0 | op::READ, 1, 2, (1 << 5) | 1]);
        assert_eq!(run(&mut f, &[]).0[0], 0x22);
    }

    #[test]
    fn reset_abandons_the_command_but_keeps_the_discs() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::READ, 0, 0, (1 << 5) | 1]);
        assert!(f.is_busy());
        f.write(2, 1);
        f.write(2, 0);
        assert!(!f.is_busy());
        assert!(f.drives[0].is_some());
        command(&mut f, &[DRIVE0 | op::SEEK, 1]);
        assert!(f.is_busy(), "and it accepts commands again");
    }

    #[test]
    fn a_command_written_while_busy_is_ignored() {
        let mut f = controller();
        command(&mut f, &[DRIVE0 | op::SEEK, 5]);
        f.write(0, DRIVE0 | op::SEEK);
        f.write(1, 9);
        while f.is_busy() {
            f.tick();
        }
        assert_eq!(f.current_track(0), 5);
    }
}

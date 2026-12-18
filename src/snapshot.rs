//! Saving and restoring the whole machine (`postcard`-encoded).
//!
//! A snapshot holds the CPU, RAM, the chips' registers and the discs in the drives. The ROMs are not
//! saved (the restoring machine must have the same ones), and neither is the part of the video
//! renderer that is only the picture drawn so far: the next vertical sync starts a clean frame.

use serde::{Deserialize, Serialize};

use crate::machine::{
    Bbc,
    adc::Adc,
    fdc8271::Fdc8271,
    keyboard::Keyboard,
    sn76489::Sn76489,
    tape::{Acia, Tape},
    via6522::Via,
    video::VideoRegisters,
};
use m6502::Cpu;

#[derive(Serialize, Deserialize)]
struct State {
    version: u32,
    cpu: Cpu,
    ram: Vec<u8>,
    rom_select: u8,
    sysvia: Via,
    uservia: Via,
    video: VideoRegisters,
    sound: Sn76489,
    keyboard: Keyboard,
    adc: Adc,
    fdc: Fdc8271,
    acia: Acia,
    tape: Tape,
    latch: u8,
    fire: u8,
    cycles: u64,
}

const VERSION: u32 = 1;

impl Bbc {
    /// Serialise the machine.
    pub fn save_state(&self) -> Vec<u8> {
        let b = &self.bus;
        let state = State {
            version: VERSION,
            cpu: self.cpu.clone(),
            ram: b.ram.clone(),
            rom_select: b.rom_select,
            sysvia: b.sysvia.clone(),
            uservia: b.uservia.clone(),
            video: b.video.registers(),
            sound: b.sound.clone(),
            keyboard: b.keyboard.clone(),
            adc: b.adc.clone(),
            fdc: b.fdc.clone(),
            acia: b.acia.clone(),
            tape: b.tape.clone(),
            latch: b.latch,
            fire: b.fire,
            cycles: b.cycles,
        };
        postcard::to_stdvec(&state).expect("serialising a snapshot cannot fail")
    }

    /// Restore a snapshot made by [`Bbc::save_state`] on a machine with the same ROMs.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let state: State = postcard::from_bytes(bytes).map_err(|e| format!("bad snapshot: {e}"))?;
        if state.version != VERSION {
            return Err(format!("snapshot version {} not supported", state.version));
        }
        if state.ram.len() != self.bus.ram.len() {
            return Err("snapshot RAM size mismatch".into());
        }
        let b = &mut self.bus;
        self.cpu = state.cpu;
        b.ram = state.ram;
        b.rom_select = state.rom_select;
        b.sysvia = state.sysvia;
        b.uservia = state.uservia;
        b.video.restore(state.video);
        b.sound = state.sound;
        b.keyboard = state.keyboard;
        b.adc = state.adc;
        b.fdc = state.fdc;
        b.acia = state.acia;
        b.tape = state.tape;
        b.latch = state.latch;
        b.fire = state.fire;
        b.cycles = state.cycles;
        b.update_system_via_pins();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny machine: a ROM that increments RAM[0] forever.
    fn counter_machine() -> Bbc {
        let mut os = vec![0xEA; 0x4000];
        // 0xC000: INC $00 ; JMP $C000
        os[0] = 0xE6;
        os[1] = 0x00;
        os[2] = 0x4C;
        os[3] = 0x00;
        os[4] = 0xC0;
        os[0x3FFC] = 0x00;
        os[0x3FFD] = 0xC0;
        Bbc::new(&os)
    }

    #[test]
    fn a_restored_machine_continues_identically() {
        let mut a = counter_machine();
        a.run_ticks(10_000);
        let snap = a.save_state();
        a.run_ticks(5_000);
        let mut b = counter_machine();
        b.load_state(&snap).unwrap();
        b.run_ticks(5_000);
        assert_eq!(a.peek(0), b.peek(0));
        assert_eq!(a.cpu.regs.pc, b.cpu.regs.pc);
        assert_eq!(a.bus.cycles, b.bus.cycles);
    }

    #[test]
    fn bad_snapshots_are_rejected() {
        let mut a = counter_machine();
        assert!(a.load_state(&[1, 2, 3]).is_err());
        let mut snap = a.save_state();
        snap[0] = 99; // version byte
        assert!(a.load_state(&snap).is_err());
    }

    #[test]
    fn discs_travel_in_the_snapshot() {
        let mut a = counter_machine();
        let mut image = vec![0u8; 800 * 256];
        image[256 + 5] = 0;
        a.insert_disc(0, image, false).unwrap();
        let snap = a.save_state();
        let mut b = counter_machine();
        b.load_state(&snap).unwrap();
        assert!(b.bus.fdc.drives[0].is_some());
    }
}

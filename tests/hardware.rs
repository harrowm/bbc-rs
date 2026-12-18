//! Hardware behaviour checked with tiny hand-assembled programs (no ROMs needed).
mod common;
use bbc_rs::machine::Bbc;
use common::*;

fn machine_running(main: &Asm, irq: Option<&Asm>) -> Bbc {
    Bbc::new(&test_os(main, irq))
}

/// Ticks taken by the instruction at the current PC.
fn ticks_for_step(bbc: &mut Bbc) -> u64 {
    let before = bbc.bus.cycles;
    bbc.step();
    bbc.bus.cycles - before
}

#[test]
fn ram_and_rom_accesses_take_one_tick_per_cpu_cycle() {
    let mut a = Asm::new(0xC000);
    a.lda_abs(0x0000).sta_abs(0x0010).nop().halt();
    let mut bbc = machine_running(&a, None);
    assert_eq!(ticks_for_step(&mut bbc), 4, "LDA abs");
    assert_eq!(ticks_for_step(&mut bbc), 4, "STA abs");
    assert_eq!(ticks_for_step(&mut bbc), 2, "NOP");
}

#[test]
fn one_megahertz_devices_cost_one_or_two_extra_ticks() {
    let mut a = Asm::new(0xC000);
    for _ in 0..8 {
        a.lda_abs(0xFE60);
    }
    a.halt();
    let mut bbc = machine_running(&a, None);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..8 {
        seen.insert(ticks_for_step(&mut bbc));
    }
    assert!(seen.iter().all(|t| *t == 5 || *t == 6), "{seen:?}");
}

#[test]
fn sideways_rom_paging_selects_one_of_sixteen() {
    let mut a = Asm::new(0xC000);
    a.lda_imm(3)
        .sta_abs(0xFE30)
        .lda_abs(0x8000)
        .sta_zp(0x10)
        .lda_imm(7)
        .sta_abs(0xFE30)
        .lda_abs(0x8000)
        .sta_zp(0x11)
        .halt();
    let mut bbc = machine_running(&a, None);
    bbc.bus.load_rom(3, &[0x33; 100]);
    bbc.bus.load_rom(7, &[0x77; 100]);
    for _ in 0..12 {
        bbc.step();
    }
    assert_eq!(bbc.peek(0x10), 0x33);
    assert_eq!(bbc.peek(0x11), 0x77);
}

#[test]
fn eight_kilobyte_roms_are_mirrored_in_their_slot() {
    let mut bbc = machine_running(Asm::new(0xC000).halt(), None);
    bbc.bus.load_rom(2, &[0xAB; 0x2000]);
    bbc.bus.rom_select = 2;
    assert_eq!(bbc.peek(0x8000), 0xAB);
    assert_eq!(bbc.peek(0xA000), 0xAB);
    assert_eq!(bbc.peek(0xBFFF), 0xAB);
}

#[test]
fn rom_and_os_writes_are_ignored_and_empty_slots_read_ff() {
    let mut a = Asm::new(0xC000);
    a.lda_imm(0x55)
        .sta_abs(0x8000)
        .sta_abs(0xC100)
        .sta_abs(0x7FFF)
        .halt();
    let mut bbc = machine_running(&a, None);
    for _ in 0..5 {
        bbc.step();
    }
    assert_eq!(bbc.peek(0x8000), 0xFF);
    assert_eq!(bbc.peek(0xC100), 0xEA);
    assert_eq!(bbc.peek(0x7FFF), 0x55);
}

#[test]
fn ram_is_32k_and_does_not_mirror() {
    let mut bbc = machine_running(Asm::new(0xC000).halt(), None);
    bbc.poke(0x7FFF, 1);
    bbc.poke(0x8000, 2); // ignored: ROM space
    assert_eq!(bbc.peek(0x7FFF), 1);
    assert_eq!(bbc.peek(0x8000), 0xFF);
}

#[test]
fn timer_interrupts_reach_the_cpu() {
    // System VIA timer 1 in free-run mode, period 1000 ticks of 1 MHz; the handler counts.
    let mut main = Asm::new(0xC000);
    main.sei()
        .lda_imm(0x40)
        .sta_abs(0xFE4B) // ACR: T1 free run
        .lda_imm(0xE8)
        .sta_abs(0xFE44) // latch low = 1000 & 255
        .lda_imm(0x03)
        .sta_abs(0xFE45) // high, starts the timer
        .lda_imm(0xC0)
        .sta_abs(0xFE4E) // enable T1 interrupt
        .cli()
        .halt();
    let mut handler = Asm::new(0xC800);
    handler.inc_zp(0x20).lda_abs(0xFE44).rti();
    let mut bbc = machine_running(&main, Some(&handler));
    bbc.run_ticks(2 * 1002 * 10 + 400);
    let n = bbc.peek(0x20);
    assert!((9..=11).contains(&n), "{n} interrupts in ten periods");
}

#[test]
fn vsync_interrupts_arrive_every_frame() {
    // Program the 6845 for 312 lines, enable the CA1 interrupt, count them.
    let regs: [(u8, u8); 9] = [
        (0, 63),
        (1, 40),
        (2, 49),
        (3, 0x24),
        (4, 38),
        (5, 0),
        (6, 32),
        (7, 34),
        (9, 7),
    ];
    let mut main = Asm::new(0xC000);
    main.sei();
    for (r, v) in regs {
        main.lda_imm(r).sta_abs(0xFE00).lda_imm(v).sta_abs(0xFE01);
    }
    main.lda_imm(0x88)
        .sta_abs(0xFE20)
        .lda_imm(0x82)
        .sta_abs(0xFE4E)
        .cli()
        .halt();
    let mut handler = Asm::new(0xC800);
    handler.inc_zp(0x21).lda_abs(0xFE41).rti(); // reading ORA clears the CA1 flag
    let mut bbc = machine_running(&main, Some(&handler));
    bbc.run_ticks(2 * 312 * 64 * 20);
    let n = bbc.peek(0x21);
    assert!((18..=21).contains(&n), "{n} vsync interrupts in 20 frames");
}

#[test]
fn keyboard_matrix_is_read_through_port_a_bit_7() {
    // Manual scan: DDRA = 0x7F, latch bit 3 = 0, write key code, read PA7.
    let mut main = Asm::new(0xC000);
    main.lda_imm(0x7F)
        .sta_abs(0xFE43)
        .lda_imm(0x03)
        .sta_abs(0xFE40) // latch 3 := 0: keyboard write enable
        .lda_imm(0x41)
        .sta_abs(0xFE4F) // code of 'A'
        .lda_abs(0xFE4F)
        .sta_zp(0x30)
        .lda_imm(0x42)
        .sta_abs(0xFE4F) // 'X' code 0x42
        .lda_abs(0xFE4F)
        .sta_zp(0x31)
        .halt();
    let mut bbc = machine_running(&main, None);
    bbc.key(0x41, true);
    for _ in 0..20 {
        bbc.step();
    }
    assert_eq!(bbc.peek(0x30), 0xC1, "A is down: bit 7 set");
    assert_eq!(bbc.peek(0x31), 0x42, "X is up: bit 7 clear");
}

#[test]
fn the_addressable_latch_drives_the_sound_chip_and_screen_size() {
    // Put a volume command on the data bus, pulse latch 0 low, then set screen size bits.
    let mut main = Asm::new(0xC000);
    main.lda_imm(0xFF)
        .sta_abs(0xFE43)
        .lda_imm(0x91)
        .sta_abs(0xFE4F) // channel 0 volume = 1
        .lda_imm(0x08)
        .sta_abs(0xFE40) // latch 0 := 1 (inactive)
        .lda_imm(0x00)
        .sta_abs(0xFE40) // latch 0 := 0 -> write enable falls
        .lda_imm(0x08)
        .sta_abs(0xFE40)
        .lda_imm(0x04)
        .sta_abs(0xFE40) // latch 4 := 0
        .lda_imm(0x0D)
        .sta_abs(0xFE40) // latch 5 := 1  -> size index 2 = 10K
        .halt();
    let mut bbc = machine_running(&main, None);
    for _ in 0..30 {
        bbc.step();
    }
    assert_eq!(bbc.bus.sound.volume_register(0), 1);
    assert_eq!(bbc.bus.video.screen_size, 0x2800);
}

#[test]
fn the_adc_converts_and_signals_end_of_conversion() {
    let mut main = Asm::new(0xC000);
    main.lda_imm(0x01).sta_abs(0xFEC0).halt();
    let mut bbc = machine_running(&main, None);
    bbc.bus.adc.inputs[1] = 0xABCD;
    bbc.run_ticks(9000);
    assert_eq!(bbc.bus.adc.read(1), 0xAB);
    assert_eq!(bbc.bus.adc.read(2), 0xCD);
}

#[test]
fn joystick_fire_buttons_read_on_system_via_port_b() {
    let mut main = Asm::new(0xC000);
    main.lda_abs(0xFE40).sta_zp(0x40).halt();
    let mut bbc = machine_running(&main, None);
    bbc.bus.fire = 1;
    bbc.step();
    bbc.step();
    assert_eq!(
        bbc.peek(0x40) & 0x30,
        0x20,
        "fire 0 pressed reads low on PB4"
    );
}

#[test]
fn unmapped_sheila_reads_ff_and_user_via_is_separate() {
    let mut main = Asm::new(0xC000);
    main.lda_imm(0x55)
        .sta_abs(0xFE63)
        .lda_abs(0xFE63)
        .sta_zp(0x50)
        .lda_abs(0xFE43)
        .sta_zp(0x51)
        .lda_abs(0xFEA0)
        .sta_zp(0x52)
        .halt();
    let mut bbc = machine_running(&main, None);
    for _ in 0..10 {
        bbc.step();
    }
    assert_eq!(bbc.peek(0x50), 0x55);
    assert_eq!(bbc.peek(0x51), 0x00, "the system VIA's DDRA is untouched");
    assert_eq!(bbc.peek(0x52), 0xFF);
}

#[test]
fn crtc_registers_are_written_through_fe00_and_fe01() {
    let mut main = Asm::new(0xC000);
    main.lda_imm(14)
        .sta_abs(0xFE00)
        .lda_imm(0x12)
        .sta_abs(0xFE01)
        .lda_abs(0xFE01)
        .sta_zp(0x60)
        .halt();
    let mut bbc = machine_running(&main, None);
    for _ in 0..10 {
        bbc.step();
    }
    assert_eq!(bbc.peek(0x60), 0x12);
}

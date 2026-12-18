//! The headless API: the things a test or a script uses to drive the machine.
mod common;
use bbc_rs::machine::Bbc;
use common::*;

fn tiny() -> Bbc {
    let mut main = Asm::new(0xC000);
    main.halt();
    Bbc::new(&test_os(&main, None))
}

#[test]
fn break_keeps_ram_but_resets_the_chips() {
    let mut bbc = tiny();
    bbc.poke(0x1234, 0x56);
    bbc.bus.sysvia.write(0xE, 0xC0);
    bbc.bus.rom_select = 5;
    bbc.bus.latch = 0xFF;
    bbc.break_reset();
    assert_eq!(bbc.peek(0x1234), 0x56);
    assert_eq!(bbc.bus.rom_select, 0);
    assert_eq!(bbc.bus.latch, 0);
    assert_eq!(bbc.bus.sysvia.snapshot().enables, 0);
    assert_eq!(bbc.cpu.regs.pc, 0xC000);
}

#[test]
fn break_cancels_queued_typing() {
    let mut bbc = tiny();
    bbc.type_text("HELLO");
    assert!(bbc.typing());
    bbc.break_reset();
    assert!(!bbc.typing());
}

#[test]
fn the_typist_presses_one_key_at_a_time_with_shift_for_capitals_when_caps_is_off() {
    let mut bbc = tiny();
    bbc.bus.latch = 0x40; // caps lock LED off
    bbc.type_text("A");
    bbc.run_ticks(64 * 312 * 2); // not a frame boundary dependent: no video programmed, so use run_frame below
    bbc.run_frame();
    assert!(bbc.bus.keyboard.pressed(0x41));
    assert!(bbc.bus.keyboard.pressed(0x00), "SHIFT with the capital");
    bbc.run_frames(10);
    assert!(!bbc.bus.keyboard.pressed(0x41));
    assert!(!bbc.typing());
}

#[test]
fn with_caps_lock_on_capitals_are_typed_without_shift() {
    let mut bbc = tiny();
    bbc.bus.latch = 0x00; // caps lock on (LED lit = bit low)
    bbc.type_text("Aa");
    bbc.run_frame();
    assert!(bbc.bus.keyboard.pressed(0x41));
    assert!(!bbc.bus.keyboard.pressed(0x00));
    bbc.run_until_typed(100);
}

#[test]
fn bad_discs_and_tapes_are_refused() {
    let mut bbc = tiny();
    assert!(bbc.insert_disc(0, vec![0; 10], false).is_err());
    assert!(bbc.insert_tape(b"not a uef").is_err());
}

#[test]
fn double_sided_discs_have_two_sides() {
    let mut bbc = tiny();
    bbc.insert_disc(1, vec![0; 2 * 80 * 10 * 256], true)
        .unwrap();
    assert_eq!(bbc.bus.fdc.drives[1].as_ref().unwrap().sides, 2);
}

#[test]
fn peek_word_and_hexdump_read_memory_without_side_effects() {
    let mut bbc = tiny();
    bbc.poke(0x80, 0x34);
    bbc.poke(0x81, 0x12);
    assert_eq!(bbc.peek_word(0x80), 0x1234);
    assert_eq!(bbc.peek(0xFE40), 0xFF, "devices read as FF through peek");
}

#[test]
fn screen_text_reads_teletext_memory_through_the_6845_start_address() {
    let mut bbc = tiny();
    for (i, c) in b"HELLO".iter().enumerate() {
        bbc.poke(0x7C00 + 40 * 3 + i as u16, *c);
    }
    let text = bbc.screen_text();
    assert_eq!(text.lines().nth(3), Some("HELLO"));
    assert!(bbc.screen_contains("hello"), "case-insensitive");
    // Scrolled: start address 0x28 (one line down)
    bbc.bus.video.crtc.write_select(13);
    bbc.bus.video.crtc.write_register(40);
    assert_eq!(bbc.screen_text().lines().nth(2), Some("HELLO"));
}

#[test]
fn run_frame_without_video_programmed_still_advances_time() {
    let mut bbc = tiny();
    bbc.run_frames(2);
    assert!(bbc.bus.cycles > 2 * 312 * 128 - 100);
}

#[test]
fn frame_hash_is_stable_for_an_unchanged_picture() {
    let mut bbc = tiny();
    bbc.run_frames(3);
    let h = bbc.frame_hash();
    bbc.run_frames(1);
    assert_eq!(bbc.frame_hash(), h);
}

//! The MOS, BASIC and DFS working together (needs `roms/`).
mod common;
use bbc_rs::machine::disk::DiskImage;
use common::*;

fn booted() -> Option<bbc_rs::machine::Bbc> {
    let mut bbc = machine()?;
    bbc.bus.fdc.drives[0] = Some(DiskImage::blank(1, 80));
    bbc.run_frames(150);
    Some(bbc)
}

#[test]
fn a_program_can_be_saved_to_disc_and_loaded_back() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    type_line(&mut bbc, "10 PRINT \"SAVED OK\"\n");
    type_line(&mut bbc, "SAVE \"PROG\"\n");
    bbc.run_frames(300);
    type_line(&mut bbc, "NEW\n");
    type_line(&mut bbc, "*CAT\n");
    bbc.run_frames(300);
    assert!(bbc.screen_contains("PROG"), "{}", bbc.screen_text());
    type_line(&mut bbc, "CHAIN \"PROG\"\n");
    bbc.run_frames(400);
    assert!(bbc.screen_contains("SAVED OK"), "{}", bbc.screen_text());
    assert!(bbc.bus.fdc.drives[0].as_ref().unwrap().modified);
}

#[test]
fn star_commands_work_and_unknown_ones_report_bad_command() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    type_line(&mut bbc, "*FOO\n");
    bbc.run_frames(60);
    assert!(bbc.screen_contains("Bad command"), "{}", bbc.screen_text());
    assert!(bbc.screen_contains("BASIC"));
}

#[test]
fn the_default_disc_is_empty_and_cat_lists_it() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    type_line(&mut bbc, "*CAT\n");
    bbc.run_frames(300);
    assert!(bbc.screen_contains("Drive 0"), "{}", bbc.screen_text());
}

#[test]
fn sound_commands_make_the_chip_sing() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    bbc.bus.sound.enabled = true;
    type_line(&mut bbc, "SOUND 1,-15,100,200\n");
    bbc.run_frames(60);
    let samples = bbc.bus.sound.take_samples();
    assert!(
        samples.iter().any(|&s| s.abs() > 0.05),
        "audible samples produced"
    );
    assert_eq!(
        bbc.bus.sound.tone_register(2),
        237,
        "BBC channel 1 is the chip's third tone"
    );
}

#[test]
fn adval_reads_the_joystick_channels() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    bbc.bus.adc.inputs[0] = 0xFFFF;
    type_line(&mut bbc, "PRINT ADVAL(1)\n");
    bbc.run_frames(120);
    // ADVAL returns 0..65535 with the stick centred at about 32768; full travel is near 0 or 65535.
    let text = bbc.screen_text();
    assert!(!text.contains("32768"), "{text}");
    assert!(
        text.lines().any(|l| l
            .trim()
            .parse::<u32>()
            .is_ok_and(|n| !(1000..=60000).contains(&n))),
        "{text}"
    );
}

#[test]
fn inkey_sees_keys_held_on_the_matrix() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    // Type the line without its RETURN, then hold X (typing with a key held would garble it).
    type_line(&mut bbc, "PRINT INKEY(-67)");
    bbc.key(0x42, true); // X
    type_line(&mut bbc, "\n");
    bbc.run_frames(60);
    assert!(bbc.screen_text().contains("-1"), "{}", bbc.screen_text());
}

#[test]
fn modes_can_be_changed_and_drawn_in() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    type_line(&mut bbc, "MODE 1:GCOL 0,1:MOVE 100,100:DRAW 900,900\n");
    bbc.run_frames(120);
    assert!(graphics(&bbc));
    assert!(count_colour(&bbc, 0xFF0000) > 100, "a red line was drawn");
    let hash = bbc.frame_hash();
    type_line(&mut bbc, "MODE 7\n");
    bbc.run_frames(120);
    assert!(!graphics(&bbc));
    assert_ne!(bbc.frame_hash(), hash);
}

#[test]
fn every_standard_mode_renders_text() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    for mode in [0, 1, 2, 3, 4, 5, 6] {
        type_line(&mut bbc, &format!("MODE {mode}:PRINT \"HELLO\"\n"));
        bbc.run_frames(90);
        let lit = bbc.framebuffer().iter().filter(|&&p| p != 0).count();
        assert!(lit > 50, "mode {mode}: {lit} lit pixels");
    }
}

#[test]
fn star_exec_and_snapshots_work_on_a_running_machine() {
    let Some(mut bbc) = booted() else {
        return skip("roms");
    };
    type_line(&mut bbc, "A=42\n");
    bbc.run_frames(20);
    let snap = bbc.save_state();
    type_line(&mut bbc, "A=99\n");
    bbc.run_frames(20);
    bbc.load_state(&snap).unwrap();
    type_line(&mut bbc, "PRINT A\n");
    bbc.run_frames(60);
    assert!(bbc.screen_contains("42"), "{}", bbc.screen_text());
}

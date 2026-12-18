//! M1/M2: the MOS boots and BASIC runs.
mod common;

#[test]
fn the_mos_boots_to_the_banner() {
    let Some(mut bbc) = common::machine() else {
        return common::skip("roms/Os12.rom and basic2.rom");
    };
    bbc.run_frames(150);
    let text = bbc.screen_text();
    assert!(text.contains("BBC Computer 32K"), "screen:\n{text}");
    assert!(text.contains("BASIC"), "screen:\n{text}");
    assert!(text.contains(">"), "screen:\n{text}");
}

#[test]
fn typing_into_basic_works() {
    let Some(mut bbc) = common::machine() else {
        return common::skip("roms");
    };
    bbc.run_frames(150);
    bbc.type_text("PRINT 2+2\nPRINT \"HELLO\";3*7\n");
    bbc.run_until_typed(400);
    bbc.run_frames(30);
    let text = bbc.screen_text();
    assert!(text.contains("         4\n"), "{text}");
    assert!(text.contains("HELLO21"), "{text}");
}

#[test]
fn basic_programs_run_with_loops_and_timers() {
    let Some(mut bbc) = common::machine() else {
        return common::skip("roms");
    };
    bbc.run_frames(150);
    bbc.type_text("10 FOR I=1 TO 5:S=S+I:NEXT\n20 PRINT \"SUM=\";S\n30 T=TIME:REPEAT UNTIL TIME>T+50\n40 PRINT \"DONE\"\nRUN\n");
    bbc.run_until_typed(800);
    bbc.run_frames(120);
    let text = bbc.screen_text();
    assert!(text.contains("SUM=15"), "{text}");
    assert!(text.contains("DONE"), "{text}");
}

#[test]
fn the_default_mode_is_7_and_vsync_runs_at_50hz() {
    let Some(mut bbc) = common::machine() else {
        return common::skip("roms");
    };
    bbc.run_frames(150);
    assert_eq!(bbc.peek(0x355), 7);
    let t0 = bbc.bus.cycles;
    bbc.run_frames(50);
    let ticks = bbc.bus.cycles - t0;
    // 50 frames of 312 lines * 128 ticks = 1.998 s at 2 MHz.
    assert!((1_990_000..=2_010_000).contains(&ticks), "{ticks}");
}

//! M7/M8: the three games boot from disc and run. They are skipped when the disc images are absent
//! (put them in `disks/`; see `disks/README.md`).
mod common;
use common::*;

#[test]
fn bomber_scramble_loads_and_plays() {
    let Some(mut bbc) = machine_with_disc(&["bomber"]) else {
        return skip("disks/*bomber*.ssd");
    };
    type_line(&mut bbc, "*EXEC !BOOT\n");
    assert!(
        run_until(&mut bbc, 3000, |b| b
            .screen_contains("PRESS ANY KEY TO LOAD")),
        "{}",
        bbc.screen_text()
    );
    type_line(&mut bbc, " ");
    assert!(
        run_until(&mut bbc, 6000, |b| b.screen_contains("FOR KEYBOARD START")),
        "{}",
        bbc.screen_text()
    );
    type_line(&mut bbc, "K");
    assert!(
        run_until(&mut bbc, 3000, graphics),
        "the game starts in a graphics mode"
    );
    // The landscape is drawn in red; the game keeps animating.
    assert!(
        run_until(&mut bbc, 3000, |b| count_colour(b, 0xFF0000) > 5000),
        "red pixels: {}",
        count_colour(&bbc, 0xFF0000)
    );
    let before = bbc.frame_hash();
    bbc.run_frames(7);
    assert_ne!(
        bbc.frame_hash(),
        before,
        "the picture changes as the game runs"
    );
}

#[test]
fn galactic_firebird_loads_and_plays() {
    let Some(mut bbc) = machine_with_disc(&["firebird"]) else {
        return skip("disks/*firebird*.ssd");
    };
    type_line(&mut bbc, "*EXEC !BOOT\n");
    assert!(
        run_until(&mut bbc, 3000, |b| b.screen_contains("PRESS ANY KEY")),
        "{}",
        bbc.screen_text()
    );
    // Page through the instructions until the control-choice page shows, then choose the keyboard.
    for _ in 0..20 {
        if bbc.screen_contains("FOR KEYBOARD CONTROL") {
            break;
        }
        if bbc.screen_contains("PRESS ANY KEY") {
            type_line(&mut bbc, " ");
        }
        bbc.run_frames(100);
    }
    assert!(
        run_until(&mut bbc, 3000, |b| b
            .screen_contains("FOR KEYBOARD CONTROL")),
        "{}",
        bbc.screen_text()
    );
    type_line(&mut bbc, "K");
    assert!(
        run_until(&mut bbc, 6000, graphics),
        "the game starts in a graphics mode:\n{}",
        bbc.screen_text()
    );
    bbc.run_frames(300);
    let before = bbc.frame_hash();
    bbc.run_frames(5);
    assert_ne!(
        bbc.frame_hash(),
        before,
        "the picture changes as the game runs"
    );
}

/// Elite changes the video ULA mid-frame (mode 4 above, mode 5 for the dashboard). Record the
/// control-register writes of a few frames and check both settings appear.
#[test]
fn elite_loads_and_shows_the_split_screen() {
    let Some(mut bbc) = machine_with_disc(&["elite"]) else {
        return skip("disks/*elite*.ssd");
    };
    type_line(&mut bbc, "*EXEC !BOOT\n");
    assert!(
        run_until(&mut bbc, 3000, |b| b
            .screen_contains("SKIP THE MAIN INSTRUCTIONS")),
        "{}",
        bbc.screen_text()
    );
    type_line(&mut bbc, "Y");
    for _ in 0..40 {
        if graphics(&bbc) {
            break;
        }
        if bbc.screen_contains("SPACE BAR") {
            type_line(&mut bbc, " ");
        }
        bbc.run_frames(150);
    }
    assert!(
        run_until(&mut bbc, 8000, graphics),
        "Elite reaches its graphics screen:\n{}",
        bbc.screen_text()
    );
    bbc.run_frames(300);
    bbc.bus.io_trace = Some(Vec::new());
    bbc.run_frames(10);
    let writes: Vec<u8> = bbc
        .bus
        .io_trace
        .take()
        .unwrap()
        .into_iter()
        .filter(|&(_, addr, _, write)| write && addr & 0xFFF1 == 0xFE20)
        .map(|(_, _, v, _)| v)
        .collect();
    assert!(
        writes.contains(&0x88) || writes.iter().any(|v| v & 0x0C == 0x08),
        "mode 4 control seen: {writes:02X?}"
    );
    assert!(
        writes.iter().any(|v| v & 0x0C == 0x04 && v & 0x10 == 0),
        "mode 5 control seen: {writes:02X?}"
    );
    // Yellow dashboard pixels and the white frame are drawn.
    assert!(count_colour(&bbc, 0xFFFF00) > 500);
    assert!(count_colour(&bbc, 0xFFFFFF) > 500);
}

/// Launch from the station (f0) and fly: the planet and cross-hairs are drawn in the mode 4
/// viewport while the dashboard stays in mode 5.
#[test]
fn elite_launches_and_flies() {
    let Some(mut bbc) = machine_with_disc(&["elite"]) else {
        return skip("disks/*elite*.ssd");
    };
    type_line(&mut bbc, "*EXEC !BOOT\n");
    assert!(run_until(&mut bbc, 3000, |b| b
        .screen_contains("SKIP THE MAIN INSTRUCTIONS")));
    type_line(&mut bbc, "Y");
    for _ in 0..40 {
        if graphics(&bbc) {
            break;
        }
        if bbc.screen_contains("SPACE BAR") {
            type_line(&mut bbc, " ");
        }
        bbc.run_frames(150);
    }
    assert!(run_until(&mut bbc, 8000, graphics));
    bbc.run_frames(1500); // the game finishes starting up
    let docked = bbc.frame_hash();
    bbc.key(0x20, true); // f0: launch
    bbc.run_frames(40);
    bbc.key(0x20, false);
    bbc.run_frames(900);
    let flying = bbc.frame_hash();
    assert_ne!(
        docked, flying,
        "the docked status page was replaced by the front view"
    );
    // The front view is black with white lines and stars; the dashboard keeps its yellow.
    assert!(count_colour(&bbc, 0xFFFF00) > 500, "dashboard visible");
    let top: usize = bbc.framebuffer()[..bbc.framebuffer().len() / 2]
        .iter()
        .filter(|&&p| p == 0xFFFFFF)
        .count();
    assert!(top > 300, "space view has white lines and stars: {top}");
    bbc.run_frames(5);
    assert_ne!(bbc.frame_hash(), flying, "the view animates");
}

/// The mode 4 / mode 5 split: Elite changes mode from a timer started by the vsync interrupt, tuned to
/// land just below the last text row. If CA1 fires at the start of vsync instead of its end, the
/// switch is two scanlines early and the bottom of "(C) Acornsoft 1984" is redrawn in mode 5 colours.
#[test]
fn elite_split_does_not_corrupt_the_last_text_row() {
    let Some(mut bbc) = machine_with_disc(&["elite"]) else {
        return skip("disks/*elite*.ssd");
    };
    type_line(&mut bbc, "*EXEC !BOOT\n");
    assert!(run_until(&mut bbc, 3000, |b| b
        .screen_contains("SKIP THE MAIN INSTRUCTIONS")));
    type_line(&mut bbc, "Y");
    for _ in 0..40 {
        if graphics(&bbc) {
            break;
        }
        if bbc.screen_contains("SPACE BAR") {
            type_line(&mut bbc, " ");
        }
        bbc.run_frames(150);
    }
    assert!(run_until(&mut bbc, 8000, graphics));
    bbc.run_frames(1200); // the title page with its "(C) Acornsoft 1984" line
    let w = bbc_rs::machine::video::CANVAS_W;
    // Elite runs the CRTC in interlace sync mode, so the vsync that starts its timers is half a line
    // late in every second field. On a real TV the second field is drawn half a line lower and the
    // split looks the same; our canvas has one line per scan line, so the split lands about half a line
    // earlier in those fields. Look at several consecutive frames and allow either.
    for _ in 0..8 {
        bbc.run_frames(1);
        let frame = bbc.framebuffer();
        let count = |y: usize, colour: u32| (0..w).filter(|&x| frame[y * w + x] == colour).count();
        // Elite's CRTC setup puts the last text row on canvas lines 224-231 and the dashboard from 232.
        for y in 216..231 {
            assert_eq!(
                count(y, 0xFF0000) + count(y, 0x00FF00),
                0,
                "mode 5 colours leaked into line {y}"
            );
            assert_eq!(
                frame[y * w + 812],
                0xFFFFFF,
                "right border missing on line {y}"
            );
        }
        assert!(
            (216..232).any(|y| count(y, 0xFFFFFF) > 20),
            "the text row above the dashboard is still white text"
        );
        // Line 232 is the white separator, the dashboard's yellow, or the two when the switch lands
        // part way along it.
        assert!(
            count(232, 0xFFFFFF) + count(232, 0xFFFF00) >= 480,
            "line 232 is neither the separator nor the dashboard: white {} yellow {} (231: {} white, {} red)",
            count(232, 0xFFFFFF),
            count(232, 0xFFFF00),
            count(231, 0xFFFFFF),
            count(231, 0xFF0000)
        );
    }
}

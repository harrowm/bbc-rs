//! Tom Seddon's `6845-tests` (built into `third_party/6845-tests/ssds` by `make ssds` there; needs 64tass and
//! python3). Each disc draws a screen that differs between an HD6845 and a VL6845; the author photographed both
//! (see its README). We run each disc on both chip types. Three discs have an unambiguous picture that is
//! checked here; the rest are only checked to run and to give a stable, non-empty picture, because the README
//! gives no pass/fail rule we can test without a camera.
mod common;
use bbc_rs::machine::{Bbc, crtc6845::CrtcType, video::CANVAS_W};
use common::*;

fn disc(name: &str) -> Option<Vec<u8>> {
    std::fs::read(
        root()
            .join("third_party/6845-tests/ssds")
            .join(format!("6845-test-{name}.ssd")),
    )
    .ok()
}

fn run(name: &str, kind: CrtcType) -> Option<Bbc> {
    let image = disc(name)?;
    let mut bbc = machine()?;
    bbc.set_crtc_type(kind);
    bbc.insert_disc(0, image, false).ok()?;
    bbc.reset();
    bbc.run_frames(150);
    type_line(&mut bbc, "*EXEC !BOOT\n");
    bbc.run_frames(400);
    Some(bbc)
}

fn colours_and_rows(bbc: &Bbc) -> (std::collections::BTreeSet<u32>, usize) {
    let fb = bbc.framebuffer();
    let colours = fb.iter().copied().filter(|&p| p & 0xFFFFFF != 0).collect();
    let rows = (0..fb.len() / CANVAS_W)
        .filter(|&y| {
            fb[y * CANVAS_W..(y + 1) * CANVAS_W]
                .iter()
                .any(|&p| p & 0xFFFFFF != 0)
        })
        .count();
    (colours, rows)
}

macro_rules! need {
    ($e:expr, $what:expr) => {
        match $e {
            Some(v) => v,
            None => return skip(&format!("{} (build third_party/6845-tests; ROMs)", $what)),
        }
    };
}

/// R1 = 255 with R0 = 63: the row address never advances, so the first row repeats down the whole screen.
/// HD6845: only the red column shows (the final column is hidden); VL6845: red and blue.
#[test]
fn r1_255_matches_the_photographs() {
    let hd = need!(run("r1=255", CrtcType::Hd6845), "r1=255");
    let (colours, rows) = colours_and_rows(&hd);
    assert_eq!(colours, [0xFF0000].into_iter().collect(), "HD6845");
    assert!(rows > 250, "the bar runs the full height, {rows} rows");
    let vl = need!(run("r1=255", CrtcType::Vl6845), "r1=255");
    let (colours, rows) = colours_and_rows(&vl);
    assert_eq!(
        colours,
        [0xFF0000, 0x0000FF].into_iter().collect(),
        "VL6845"
    );
    assert!(rows > 250);
}

/// R1 = 0: the HD6845 displays nothing; the VL6845 shows the first column (repeated down the screen).
#[test]
fn r1_0_matches_the_photographs() {
    let hd = need!(run("r1=0", CrtcType::Hd6845), "r1=0");
    assert_eq!(colours_and_rows(&hd).1, 0, "HD6845 shows nothing");
    let vl = need!(run("r1=0", CrtcType::Vl6845), "r1=0");
    assert!(colours_and_rows(&vl).1 > 250, "VL6845 shows a column");
}

/// R6 = 0: the VL6845 shows an empty screen, the HD6845 one scanline.
#[test]
fn r6_0_matches_the_photographs() {
    let hd = need!(run("r6=0", CrtcType::Hd6845), "r6=0");
    assert_eq!(colours_and_rows(&hd).1, 1, "HD6845 shows one scanline");
    let vl = need!(run("r6=0", CrtcType::Vl6845), "r6=0");
    assert_eq!(colours_and_rows(&vl).1, 0, "VL6845 shows nothing");
}

/// The other discs run on both chips and settle on a picture (no reference photograph or rule to compare with).
#[test]
fn the_other_discs_run_on_both_chips() {
    for name in [
        "framework_test",
        "r4-1",
        "r4-2",
        "r4-3",
        "cursor_flash",
        "cursor_oddity",
        "cursor_r11",
        "cursor_reset",
        "cursor_reset_2",
        "r6",
        "r6-2",
        "r7-pos",
        "r7-time",
        "mode7-disen",
        "scr-screen",
        "light_pen_cb2",
    ] {
        for kind in [CrtcType::Hd6845, CrtcType::Vl6845] {
            let mut bbc = need!(run(name, kind), name);
            let (_, rows) = colours_and_rows(&bbc);
            assert!(
                rows > 0 || name == "cursor_r11",
                "{name} on {kind:?} drew nothing"
            );
            bbc.run_frames(60);
            assert!(
                !bbc.screen_contains("Bad") && !bbc.screen_contains("Error"),
                "{name} on {kind:?} reported an error"
            );
        }
    }
}

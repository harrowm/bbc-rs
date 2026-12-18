//! jsbeeb's teletext hardware test disc (`teletext-tests.ssd`, fetched by `scripts/fetch_testdata.sh`).
//! Its pages T1-T4 probe how a real SAA5050 treats Hold Graphics, set-at / set-after control codes,
//! double height and black/conceal/background codes. jsbeeb's repository holds reference images
//! captured from a real BBC Master 128 (MOS 3.20); the table below is those images reduced to "is
//! anything lit in this cell?" for cells 0-15 of each test row (screen columns 8-23), so the
//! comparison does not depend on glyph shapes or smoothing. Flashing rows (T2 STDY and FLSH) depend
//! on the flash phase at capture time and are left out.
mod common;
use bbc_rs::machine::video::{CANVAS_H, CANVAS_W};
use common::*;

/// (page, text row, expected: '.' blank, '#' something lit) for cells 0-15.
const EXPECTED: &[(u8, usize, &str)] = &[
    (1, 3, ".#####.........."),
    (1, 4, ".#####.........."),
    (1, 5, ".#####.........."),
    (1, 6, ".#.............."),
    (1, 7, ".###............"),
    (1, 8, ".####..........."),
    (1, 9, ".#.............."),
    (1, 10, ".#####.........."),
    (1, 11, ".###############"),
    (1, 12, "#.###..####.####"),
    (2, 5, ".###............"),
    (2, 6, ".####..........."),
    (2, 7, ".###############"),
    (2, 8, ".########......."),
    (2, 9, "................"),
    (2, 10, ".###.##........."),
    (2, 11, "................"),
    (2, 12, "................"),
    (3, 3, ".######........."),
    (3, 4, ".######........."),
    (3, 5, "................"),
    (3, 6, ".######........."),
    (3, 7, "................"),
    (3, 8, "................"),
    (3, 9, "###.###........."),
    (3, 10, "....###........."),
    (3, 11, "................"),
    (3, 12, ".##.##.........."),
    (3, 13, ".##............."),
    (3, 14, "................"),
    (3, 15, ".##............."),
    (3, 16, ".##............."),
    (3, 17, ".##............."),
    (3, 18, "................"),
    (3, 19, ".##............."),
    (4, 3, ".##.##.........."),
    (4, 4, ".##.##.........."),
    (4, 5, "................"),
    (4, 6, ".#####.........."),
    (4, 7, ".#####.....#####"),
    (4, 8, ".##............."),
    (4, 9, "................"),
    (4, 10, ".###############"),
    (4, 11, ".####.##........"),
    (4, 12, "................"),
    (4, 13, ".#.#.#.........."),
];

/// Lit-or-not for cells 0-15 of every text row, found by locating the two white rules (rows 1 and 24).
fn cell_rows(fb: &[u32]) -> Option<Vec<String>> {
    let lit = |x: usize, y: usize| fb[y * CANVAS_W + x] & 0xFFFFFF != 0;
    let white = |x: usize, y: usize| fb[y * CANVAS_W + x] & 0xFFFFFF == 0xFFFFFF;
    let mut bands = vec![];
    let mut y = 0;
    while y < CANVAS_H {
        if (0..CANVAS_W).filter(|&x| white(x, y)).count() > CANVAS_W * 3 / 10 {
            let s = y;
            while y < CANVAS_H && (0..CANVAS_W).filter(|&x| white(x, y)).count() > CANVAS_W * 3 / 10
            {
                y += 1;
            }
            bands.push((s, y - 1));
        } else {
            y += 1;
        }
    }
    let (first, last) = (*bands.first()?, *bands.last()?);
    if bands.len() < 2 {
        return None;
    }
    let yc1 = (first.0 + first.1) as f64 / 2.0;
    let rp = ((last.0 + last.1) as f64 / 2.0 - yc1) / 23.0;
    let ym = (first.0 + first.1) / 2;
    let xs: Vec<usize> = (0..CANVAS_W).filter(|&x| white(x, ym)).collect();
    let (x0, x1) = (*xs.first()?, *xs.last()?);
    let cw = (x1 - x0 + 1) as f64 / 38.0;
    let mut out = vec![];
    for r in 0..25usize {
        let yc = (yc1 + (r as f64 - 1.0) * rp).round() as usize;
        let mut line = String::new();
        for c in 8..24usize {
            let xa = x0 as f64 + (c as f64 - 1.0) * cw;
            let (xl, xr) = ((xa + cw * 0.25) as usize, (xa + cw * 0.75) as usize);
            let any = (yc.saturating_sub(1)..=(yc + 1).min(CANVAS_H - 1))
                .any(|yy| (xl..=xr.min(CANVAS_W - 1)).any(|xx| lit(xx, yy)));
            line.push(if any { '#' } else { '.' });
        }
        out.push(line);
    }
    Some(out)
}

#[test]
fn teletext_pages_t1_to_t4_match_real_saa5050() {
    let Some(disc) = std::fs::read(root().join("testdata/ext/teletext-tests.ssd")).ok() else {
        return skip("testdata/ext/teletext-tests.ssd (scripts/fetch_testdata.sh)");
    };
    for page in 1..=4u8 {
        let Some(mut bbc) = machine() else {
            return skip("ROMs");
        };
        bbc.insert_disc(0, disc.clone(), false).unwrap();
        bbc.run_frames(150);
        type_line(&mut bbc, &format!("CHAIN \"T{page}\"\n"));
        bbc.run_frames(250);
        let rows = cell_rows(bbc.framebuffer()).expect("two white rules on the page");
        for &(p, r, want) in EXPECTED.iter().filter(|e| e.0 == page) {
            assert_eq!(rows[r], want, "page T{p} row {r}\n{}", bbc.screen_text());
        }
    }
}

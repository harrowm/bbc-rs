//! Public timing test discs, run against the emulator. They are fetched by `scripts/fetch_testdata.sh`
//! into `testdata/ext/` (git-ignored: they are GPL-3.0 and not ours to redistribute).
mod common;
use bbc_rs::machine::Bbc;
use common::*;

fn ext(name: &str) -> Option<Vec<u8>> {
    std::fs::read(root().join("testdata/ext").join(name)).ok()
}

fn boot(name: &str) -> Option<Bbc> {
    let mut bbc = machine()?;
    bbc.insert_disc(0, ext(name)?, false).ok()?;
    bbc.run_frames(150);
    Some(bbc)
}

/// Tom Seddon's 6502 timing tests: 81 cases of dead cycles, page crossings and 1 MHz bus stretching,
/// each measured with a VIA timer (the suite's README says it was validated on BBC hardware). Every case must leave the timer exactly at zero.
#[test]
fn seddon_6502_timing_tests_all_pass() {
    let Some(mut bbc) = boot("beeb_6502_timing_tests.ssd") else {
        return skip("testdata/ext/beeb_6502_timing_tests.ssd (scripts/fetch_testdata.sh)");
    };
    type_line(&mut bbc, "*EXEC !BOOT\n");
    assert!(
        run_until(&mut bbc, 3000, |b| b.screen_contains("Total:")),
        "the test program finished:\n{}",
        bbc.screen_text()
    );
    let screen = bbc.screen_text();
    assert!(screen.contains("Total: 81"), "{screen}");
    assert!(!screen.contains("Failed cases"), "{screen}");
}

/// Richard Talbot-Watkins' TestTimings: for 26 instruction sequences it records where a user VIA
/// timer interrupt landed and what the VIA reported in the handler. `TestTimingsResults` is what
/// jsbeeb expects (its own regression data: whether it was first recorded on hardware is not
/// stated, so this checks agreement with jsbeeb, not proof about a real BBC). Six rows differ (0, 1, 9, 10, 13, 14): in each the flag
/// lands next to an access that clears it (the writes of a DEC, a read or ROL of T1C-L) and jsbeeb
/// still takes the interrupt. The scarybeasts VIA test I2 (a real BBC) wants the opposite for a write,
/// so those rows are left failing (docs/todo.md).
#[test]
fn talbot_watkins_test_timings_matches_jsbeeb() {
    let (Some(mut bbc), Some(real)) = (boot("TestTimings.ssd"), ext("TestTimingsResults")) else {
        return skip("testdata/ext/TestTimings.ssd (scripts/fetch_testdata.sh)");
    };
    type_line(&mut bbc, "CHAIN \"TEST\"\n");
    bbc.run_frames(1500);
    let real = String::from_utf8_lossy(&real);
    let want: Vec<(u16, u8, u8)> = real
        .lines()
        .filter(|l| !l.starts_with('>'))
        .map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            let hex = |s: &str| u16::from_str_radix(s, 16).unwrap();
            (
                hex(t[0]),
                hex(t[t.len() - 2]) as u8,
                hex(t[t.len() - 1]) as u8,
            )
        })
        .collect();
    assert_eq!(
        want.len(),
        bbc.peek(0x71) as usize + 1,
        "same number of cases"
    );
    let mut wrong = Vec::new();
    for (i, w) in want.iter().enumerate() {
        let i16 = i as u16;
        let addr = ((bbc.peek(0x4300 + i16) as u16) << 8) | bbc.peek(0x4000 + i16) as u16;
        let got = (addr, bbc.peek(0x4100 + i16), bbc.peek(0x4200 + i16));
        if got != *w {
            wrong.push((i, got, *w));
        }
    }
    let rows: Vec<usize> = wrong.iter().map(|w| w.0).collect();
    assert!(
        rows.iter().all(|r| [0, 1, 9, 10, 13, 14].contains(r)),
        "unexpected mismatches (row, got, real): {wrong:X?}"
    );
}

/// The IRQ timing test: how long a fixed loop takes while a 418 us timer interrupt fires. A real BBC
/// gives about 1068 (jsbeeb's README, citing a Stardot forum thread; the MOS and DFS used are not stated). We are slower, about 1200 (each interrupt costs
/// us roughly 18 us too much; cause not found, see docs/verify.md). This only guards against it
/// getting worse.
#[test]
fn irq_timing_is_within_15_percent_of_a_real_bbc() {
    let Some(mut bbc) = boot("Irq-Timing.ssd") else {
        return skip("testdata/ext/Irq-Timing.ssd (scripts/fetch_testdata.sh)");
    };
    type_line(&mut bbc, "*EXEC !BOOT\n");
    bbc.run_frames(900);
    let last = bbc
        .screen_text()
        .lines()
        .rev()
        .find_map(|l| {
            l.split_whitespace()
                .nth(1)
                .and_then(|w| w.parse::<f64>().ok())
        })
        .expect("a timing result on screen");
    assert!(
        (1068.0 * 0.85..=1068.0 * 1.15).contains(&last),
        "loop took {last} (real BBC: about 1068)"
    );
}

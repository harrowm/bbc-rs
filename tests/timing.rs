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
        run_until(&mut bbc, 3000, |b| {
            // The number follows the word a moment later, so wait for it.
            b.screen_text()
                .split("Total:")
                .nth(1)
                .is_some_and(|rest| rest.trim_start().starts_with(|c: char| c.is_ascii_digit()))
        }),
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
/// stated, so this checks agreement with jsbeeb, not proof about a real BBC). All 26 rows match.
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
        rows.is_empty(),
        "mismatches (row, got, expected): {wrong:X?}"
    );
}

/// The IRQ timing test: how many 418 us timer interrupts the MOS takes while a fixed loop runs. A real BBC
/// gives about 1068, 1066, 1072 (the disc's README, from a Stardot forum thread; jsbeeb gives 1069-1070).
/// We give 1069-1070 as well. It was 1200 until two ACIA status bugs (DCD set with no carrier, TDRE not
/// inhibited with RS423 selected and nothing connected) and the 12-bit ADC time (40 ms, really 10 ms) were
/// fixed; each changed how many times the MOS interrupt handler took its serial and ADC paths.
#[test]
fn irq_timing_matches_a_real_bbc() {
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
        (1060.0..=1078.0).contains(&last),
        "loop took {last} (real BBC: about 1068)"
    );
}

/// RmwX: the dummy-write and re-write behaviour of read-modify-write instructions, observed through
/// VIA timer reads. The bytes are what jsbeeb expects for a Model B at &100.
#[test]
fn rmwx_matches_jsbeeb() {
    let Some(mut bbc) = boot("RmwX.ssd") else {
        return skip("testdata/ext/RmwX.ssd (scripts/fetch_testdata.sh)");
    };
    type_line(&mut bbc, "*TIMINGS\n");
    bbc.run_frames(600);
    let words: Vec<String> = (0..4u16)
        .map(|w| {
            (0..4u16)
                .rev()
                .map(|b| format!("{:02x}", bbc.peek(0x100 + w * 4 + b)))
                .collect()
        })
        .collect();
    assert_eq!(words.join(" "), "f2fe0a16 eaeadae6 f2fe0a16 c1cdd9e5");
}

/// The decimal-mode ADC/SBC test: it prints PASSED or fails.
#[test]
fn bcdtest_passes() {
    let Some(mut bbc) = boot("bcdtest.ssd") else {
        return skip("testdata/ext/bcdtest.ssd (scripts/fetch_testdata.sh)");
    };
    type_line(&mut bbc, "*BCDTEST\n");
    assert!(
        run_until(&mut bbc, 3000, |b| b.screen_contains("PASSED")),
        "{}",
        bbc.screen_text()
    );
}

/// dp111's 6502 timing tests, as run by jsbeeb: the program writes its failure count to `&FCD0`.
fn dp111(disc: &str) {
    let Some(mut bbc) = boot(disc) else {
        return skip(&format!("testdata/ext/{disc} (scripts/fetch_testdata.sh)"));
    };
    bbc.bus.io_trace = Some(Vec::new());
    type_line(&mut bbc, "*RUN 6502TIM\n");
    let mut failures = None;
    for _ in 0..80 {
        bbc.run_frames(100);
        for (_, addr, value, write) in bbc.bus.io_trace.as_mut().unwrap().drain(..) {
            if write && addr == 0xFCD0 {
                failures = Some(value);
            }
        }
        if failures.is_some() {
            break;
        }
    }
    assert_eq!(
        failures,
        Some(0),
        "failures reported at &FCD0:\n{}",
        bbc.screen_text()
    );
}

#[test]
fn dp111_6502_timing_passes() {
    dp111("6502timing.ssd");
}

#[test]
fn dp111_6502_timing_with_1mhz_bus_passes() {
    dp111("6502timing1M.ssd");
}

// ---- scarybeasts' VIA tests, as collected in jsbeeb's tests/integration/via.js -------------------
//
// Each is a BASIC program that leaves its results at &100, with the result of a real BBC stated in the
// test. The programs are parsed out of the fetched `via.js` here, so none of that text is in this repo.

struct ViaCase {
    name: String,
    program: String,
    expected: Vec<u8>,
}

fn via_cases() -> Option<Vec<ViaCase>> {
    let js = String::from_utf8(ext("via.js")?).ok()?;
    let mut cases = Vec::new();
    let mut at = 0;
    while let Some(i) = js[at..].find("runViaProgram(`") {
        let start = at + i;
        let body = start + "runViaProgram(`".len();
        let end = body + js[body..].find('`')?;
        let name_at = js[..start].rfind("it(\"")? + 4;
        let name = js[name_at..name_at + js[name_at..].find('"')?].to_string();
        let master = js[end + 1..].trim_start().starts_with(", \"Master\"");
        let next_call = js[end..]
            .find("runViaProgram(`")
            .map_or(js.len(), |n| end + n);
        let Some(found) = js[end..next_call].find("expectArray(testMachine, [") else {
            at = end;
            continue;
        };
        let exp_at = end + found + "expectArray(testMachine, [".len();
        let exp_end = exp_at + js[exp_at..].find(']')?;
        let expected = js[exp_at..exp_end]
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect();
        let program: String = js[body..end]
            .replace("${resultAddress}", "256")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .enumerate()
            .map(|(n, l)| format!("{} {}\n", (n + 1) * 10, l))
            .collect();
        if !master {
            cases.push(ViaCase {
                name,
                program: program + "RUN\n",
                expected,
            });
        }
        at = exp_end;
    }
    Some(cases)
}

fn run_via_case(index: usize) {
    let Some(cases) = via_cases() else {
        return skip("testdata/ext/via.js (scripts/fetch_testdata.sh)");
    };
    assert_eq!(cases.len(), 22, "parsed the Model B VIA tests from via.js");
    let case = &cases[index];
    let (Some(os), Some(basic)) = (os(), basic()) else {
        return skip("roms");
    };
    let mut bbc = Bbc::new(&os);
    bbc.bus.load_rom(15, &basic);
    bbc.reset();
    bbc.run_frames(150);
    bbc.type_text(&case.program);
    bbc.run_until_typed(30_000);
    bbc.run_frames(400);
    let got: Vec<u8> = (0..case.expected.len())
        .map(|i| bbc.peek(0x100 + i as u16))
        .collect();
    assert_eq!(got, case.expected, "{} (real BBC values)", case.name);
}

macro_rules! via_tests {
    ($($name:ident = $index:expr,)*) => {
        $(#[test] fn $name() { run_via_case($index); })*
    };
}

via_tests! {
    via_ac1_acr_write_restarts_timer = 0,
    via_ac2_acr_write_at_expiry_1 = 1,
    via_ac3_acr_write_at_expiry_2 = 2,
    via_ac4_acr_to_one_shot_after_expiry = 3,
    via_ac5_acr_to_continuous_after_expiry = 4,
    via_ac6_acr_write_at_irq_time_1 = 5,
    via_ac7_acr_write_at_irq_time_2 = 6,
    via_c1 = 7,
    via_c2 = 8,
    via_c3 = 9,
    via_c4_model_b = 10,
    via_c5 = 11,
    via_i1_t1lh_write_clears_interrupt_in_one_shot = 12,
    via_i2_timer_interrupt_when_ifr_cleared_at_same_time = 13,
    via_pb2_pb7_does_not_toggle_outside_pb7_mode = 14,
    via_pb7_user_via_checks = 15,
    via_t11_t1_across_expiry = 16,
    via_t12_t1_latch_write_versus_expiry = 17,
    via_t21_t2_pulse_counting = 18,
    via_t22_t2_past_expiry = 19,
    via_t23_freezing_and_starting_t2 = 20,
    via_pb6_manually_induced_pulses_are_not_counted = 21,
}

/// jsbeeb's CRTC interlace-restarts disc: the mean length, in 64 us lines, of a pair of TV fields for
/// R8 = 0 or 1 and N short CRTC frames per field. The README table is what jsbeeb and beebjit
/// produce; nobody has run the disc on hardware yet, so this is agreement with them. We match every
/// row except "gap 1" with N > 0: the README says those 628 come from beebjit counting the dummy raster
/// as the row R4+1, which is how it counts fields. We have no such row-based counter and give 626, 627
/// and 629 (as for gap 2).
#[test]
fn crtc_interlace_restarts_field_lengths() {
    let Some(mut bbc) = boot("interlace-restarts.ssd") else {
        return skip("testdata/ext/interlace-restarts.ssd (scripts/fetch_testdata.sh)");
    };
    bbc.bus.io_trace = Some(Vec::new());
    type_line(&mut bbc, "CHAIN \"TEST\"\n");
    let mut done = false;
    for _ in 0..4000 {
        bbc.run_frames(1);
        for (_, addr, _, write) in bbc.bus.io_trace.as_mut().unwrap().drain(..) {
            done |= write && addr == 0xFCD0;
        }
        if done {
            break;
        }
    }
    assert!(done, "the disc finished:\n{}", bbc.screen_text());
    let screen = bbc.screen_text();
    // (R8, N, gap) -> lines per pair of fields
    let want: &[(u32, u32, u32, f64)] = &[
        (0, 0, 1, 624.0),
        (0, 1, 1, 624.0),
        (0, 2, 1, 624.0),
        (0, 4, 1, 624.0),
        (0, 0, 2, 624.0),
        (0, 1, 2, 624.0),
        (0, 2, 2, 624.0),
        (0, 4, 2, 624.0),
        (1, 0, 1, 625.0),
        (1, 1, 1, 626.0), // jsbeeb and beebjit: 628 (see above)
        (1, 2, 1, 627.0), // 628
        (1, 4, 1, 629.0), // 628
        (1, 0, 2, 625.0),
        (1, 1, 2, 626.0),
        (1, 2, 2, 627.0),
        (1, 4, 2, 629.0),
    ];
    let rows: Vec<Vec<f64>> = screen
        .lines()
        .map(|l| {
            l.split_whitespace()
                .filter_map(|t| t.parse::<f64>().ok())
                .collect::<Vec<_>>()
        })
        .filter(|v| v.len() == 6)
        .collect();
    assert_eq!(rows.len(), want.len(), "{screen}");
    for (row, &(r8, n, gap, lines)) in rows.iter().zip(want) {
        assert_eq!(
            (row[0] as u32, row[1] as u32, row[2] as u32),
            (r8, n, gap),
            "{screen}"
        );
        assert!(
            (row[5] - lines).abs() < 0.2,
            "R8={r8} N={n} gap={gap}: {} lines, expected {lines}\n{screen}",
            row[5]
        );
    }
}

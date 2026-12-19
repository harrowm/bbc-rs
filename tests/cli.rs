//! The `bbc` binary itself: the checks a release build gets before anyone downloads it. They need no
//! ROMs, never open a window, and only exist when the window feature is built (as the binary does).
#![cfg(feature = "gui")]

use std::process::{Command, Output};

fn bbc(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bbc"))
        .args(args)
        .output()
        .expect("the bbc binary runs")
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn help_describes_every_option_and_exits_cleanly() {
    let o = bbc(&["--help"]);
    assert!(o.status.success());
    let t = text(&o);
    for option in [
        "--disc", "--disc2", "--tape", "--roms", "--run", "--mute", "--crtc",
    ] {
        assert!(t.contains(option), "--help does not mention {option}:\n{t}");
    }
}

#[test]
fn an_unknown_option_is_refused_with_status_2() {
    let o = bbc(&["--frobnicate"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("unknown option"), "{}", text(&o));
}

#[test]
fn a_bad_crtc_type_is_refused_with_status_2() {
    let o = bbc(&["--crtc", "mc6845"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("hd or vl"), "{}", text(&o));
}

#[test]
fn missing_roms_are_reported_with_status_1_before_any_window_opens() {
    let empty = std::env::temp_dir().join(format!("bbc-rs-no-roms-{}", std::process::id()));
    std::fs::create_dir_all(&empty).unwrap();
    let o = bbc(&["--roms", empty.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&empty);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("no MOS ROM"), "{}", text(&o));
}

//! Speed check: `cargo run --release --example bench` runs BASIC for 20 seconds of emulated time.
use bbc_rs::machine::Bbc;
use std::time::Instant;
fn main() {
    let os = std::fs::read("roms/Os12.rom").expect("roms/Os12.rom");
    let mut bbc = Bbc::new(&os);
    bbc.bus.load_rom(
        15,
        &std::fs::read("roms/basic2.rom").expect("roms/basic2.rom"),
    );
    bbc.reset();
    bbc.run_frames(100);
    bbc.type_text("10 FOR I=1 TO 100000:A=A+I:NEXT\n20 GOTO 10\nRUN\n");
    bbc.run_until_typed(2000);
    let start = Instant::now();
    bbc.run_frames(1000);
    let secs = start.elapsed().as_secs_f64();
    println!(
        "1000 frames (20 s of BBC time) in {secs:.2} s: {:.1}x real time",
        20.0 / secs
    );
}

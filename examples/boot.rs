//! Headless boot: `cargo run --release --example boot -- [frames]` prints the MODE 7 text screen.
use bbc_rs::machine::Bbc;
fn main() {
    let frames: u32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(150);
    let os = std::fs::read("roms/Os12.rom").expect("roms/Os12.rom");
    let mut bbc = Bbc::new(&os);
    bbc.bus.load_rom(
        15,
        &std::fs::read("roms/basic2.rom").expect("roms/basic2.rom"),
    );
    if let Ok(d) = std::fs::read("roms/DFS-0.9.rom") {
        bbc.bus.load_rom(14, &d);
    }
    bbc.reset();
    bbc.run_frames(frames);
    println!("{}", bbc.screen_text());
    println!(
        "PC={:04X} cycles={} frames={}",
        bbc.cpu.regs.pc, bbc.bus.cycles, bbc.bus.video.frames
    );
}

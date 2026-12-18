//! Headless runner: `cargo run --release --example play -- DISC "TEXT TO TYPE" FRAMES OUT.ppm [more text frames ...]`
//! Boots the machine with the disc in drive 0, types the text, runs, and writes the last frame as a PPM.
use bbc_rs::machine::{
    Bbc,
    video::{CANVAS_H, CANVAS_W},
};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let os = std::fs::read("roms/Os12.rom").unwrap();
    let mut bbc = Bbc::new(&os);
    bbc.bus
        .load_rom(15, &std::fs::read("roms/basic2.rom").unwrap());
    bbc.bus
        .load_rom(14, &std::fs::read("roms/DFS-0.9.rom").unwrap());
    if a[1] != "-" {
        bbc.insert_disc(0, std::fs::read(&a[1]).unwrap(), a[1].ends_with(".dsd"))
            .unwrap();
    }
    bbc.reset();
    bbc.run_frames(150);
    let text = a[2].replace("\\n", "\n");
    bbc.type_text(&text);
    bbc.run_until_typed(2000);
    bbc.run_frames(a[3].parse().unwrap());
    let mut i = 5;
    while i + 1 < a.len() {
        bbc.type_text(&a[i].replace("\\n", "\n"));
        bbc.run_until_typed(2000);
        bbc.run_frames(a[i + 1].parse().unwrap());
        i += 2;
    }
    let mut out = format!("P6\n{CANVAS_W} {CANVAS_H}\n255\n").into_bytes();
    for &p in bbc.framebuffer() {
        out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
    }
    std::fs::write(&a[4], out).unwrap();
    println!(
        "PC={:04X} frames={} hash={:016X}",
        bbc.cpu.regs.pc,
        bbc.bus.video.frames,
        bbc.frame_hash()
    );
    println!("{}", bbc.screen_text());
}

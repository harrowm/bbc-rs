//! Boot a disc, type a command, run for a while and print what is on the screen.
//!
//! `cargo run --release --example runtest -- DISC 'TEXT' FRAMES [out.ppm]` (TEXT may contain `\n`).
//! In MODE 7 the screen text is printed; in other modes only the PPM screenshot (if asked for) shows it.
use bbc_rs::machine::{
    Bbc,
    video::{CANVAS_H, CANVAS_W},
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("usage: runtest DISC 'TEXT' FRAMES [out.ppm]");
        std::process::exit(2);
    }
    let mut bbc = Bbc::new(&std::fs::read("roms/Os12.rom").expect("roms/Os12.rom"));
    bbc.bus.load_rom(
        15,
        &std::fs::read("roms/basic2.rom").expect("roms/basic2.rom"),
    );
    bbc.bus.load_rom(
        14,
        &std::fs::read("roms/DFS-0.9.rom").expect("roms/DFS-0.9.rom"),
    );
    let double = args[0].to_lowercase().ends_with(".dsd");
    bbc.insert_disc(0, std::fs::read(&args[0]).expect("disc"), double)
        .expect("disc image");
    if std::env::var("CRTC").as_deref() == Ok("vl") {
        bbc.set_crtc_type(bbc_rs::machine::crtc6845::CrtcType::Vl6845);
    }
    bbc.reset();
    bbc.run_frames(150);
    bbc.type_text(&args[1].replace("\\n", "\n"));
    bbc.run_until_typed(2000);
    bbc.run_frames(args[2].parse().expect("frames"));
    if bbc.bus.video.ula.teletext() {
        println!("{}", bbc.screen_text());
    } else {
        println!("(not MODE 7: use the screenshot)");
    }
    if let Some(path) = args.get(3) {
        let mut out = format!("P6\n{CANVAS_W} {CANVAS_H}\n255\n").into_bytes();
        for &p in bbc.framebuffer() {
            out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        std::fs::write(path, out).unwrap();
    }
}

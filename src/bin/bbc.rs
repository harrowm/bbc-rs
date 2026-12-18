//! `bbc`: the BBC Micro window. Usage:
//! `bbc [--disc FILE.ssd|dsd] [--disc2 FILE] [--tape FILE.uef] [--roms DIR] [--run "TEXT\n"] [--mute] [--crtc hd|vl]`
//!
//! Keys: F1-F10 are f0-f9, F12 / Pause is BREAK (hold SHIFT for a disc boot), End is COPY.
//! Shortcuts: Cmd/Ctrl+O open a disc, Cmd/Ctrl+T open a tape, F11 saves a screenshot-less snapshot
//! (`bbc.snap`), Cmd/Ctrl+L loads it, Cmd/Ctrl+P pauses.

use std::path::{Path, PathBuf};
use std::time::Instant;

use bbc_rs::machine::crtc6845::CrtcType;
use bbc_rs::machine::{
    Bbc,
    video::{CANVAS_H, CANVAS_W},
};
use bbc_rs::ui::{audio::AudioOutput, keymap};
use eframe::egui;

/// The part of the canvas that is the picture: 640 dots wide, 288 lines.
const CROP_X: usize = 240;
/// MODE 7 programs hsync 2 characters later (R2=51, not 49), so its picture starts 2 x 16 dots earlier.
const CROP_X_TELETEXT: usize = 208;
const CROP_Y: usize = 16;
const CROP_W: usize = 640;
const CROP_H: usize = 288;
const FRAME_SECONDS: f64 = 0.02;
/// Frames the MOS takes to reach its prompt (3 s) before `--run` text is typed.
const BOOT_FRAMES: u32 = 150;

struct Options {
    roms: PathBuf,
    disc: [Option<PathBuf>; 2],
    tape: Option<PathBuf>,
    run: Option<String>,
    mute: bool,
    crtc: bbc_rs::machine::crtc6845::CrtcType,
}

fn parse_args() -> Options {
    let mut o = Options {
        roms: "roms".into(),
        disc: [None, None],
        tape: None,
        run: None,
        mute: false,
        crtc: Default::default(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--disc" => o.disc[0] = args.next().map(Into::into),
            "--disc2" => o.disc[1] = args.next().map(Into::into),
            "--tape" => o.tape = args.next().map(Into::into),
            "--roms" => o.roms = args.next().map(Into::into).unwrap_or_else(|| "roms".into()),
            "--run" => o.run = args.next().map(|s| s.replace("\\n", "\n")),
            "--mute" => o.mute = true,
            "--crtc" => {
                o.crtc = match args.next().as_deref() {
                    Some("hd" | "hd6845") => CrtcType::Hd6845,
                    Some("vl" | "vl6845") => CrtcType::Vl6845,
                    _ => {
                        eprintln!("--crtc takes hd or vl");
                        std::process::exit(2);
                    }
                }
            }
            "-h" | "--help" => {
                println!("{}", include_str!("bbc_help.txt"));
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown option {other}; try --help");
                std::process::exit(2);
            }
        }
    }
    o
}

fn find_rom(dir: &Path, words: &[&str]) -> Option<Vec<u8>> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
            n.ends_with(".rom") && words.iter().all(|w| n.contains(w))
        })
        .collect();
    found.sort();
    std::fs::read(found.first()?).ok()
}

fn build_machine(o: &Options) -> Result<Bbc, String> {
    let os = find_rom(&o.roms, &["os"]).ok_or("no MOS ROM (an `os*.rom`) in the roms directory")?;
    let mut bbc = Bbc::new(&os);
    bbc.set_crtc_type(o.crtc);
    bbc.bus.load_rom(
        15,
        &find_rom(&o.roms, &["basic"]).ok_or("no BASIC ROM (`basic*.rom`)")?,
    );
    if let Some(dfs) = find_rom(&o.roms, &["dfs"]) {
        bbc.bus.load_rom(14, &dfs);
    }
    for (drive, path) in o.disc.iter().enumerate() {
        if let Some(p) = path {
            load_disc(&mut bbc, drive, p)?;
        }
    }
    if let Some(p) = &o.tape {
        bbc.insert_tape(&std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?)?;
    }
    bbc.reset();
    Ok(bbc)
}

fn load_disc(bbc: &mut Bbc, drive: usize, path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let double = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("dsd"));
    bbc.insert_disc(drive, bytes, double)
}

struct App {
    bbc: Bbc,
    texture: Option<egui::TextureHandle>,
    last: Instant,
    owed: f64,
    held: std::collections::HashMap<egui::Key, (u8, Option<bool>)>,
    shift_applied: bool,
    ctrl_applied: bool,
    /// `--run` text, typed once the MOS has finished starting (a key held at power-on is read as
    /// SHIFT-BREAK, which skips the disc filing system's start-up).
    pending_run: Option<String>,
    frames: u32,
    audio: Option<AudioOutput>,
    paused: bool,
    message: String,
}

impl App {
    fn new(bbc: Bbc, mute: bool, run: Option<String>) -> Self {
        let audio = if mute { None } else { AudioOutput::new().ok() };
        let mut app = App {
            bbc,
            texture: None,
            last: Instant::now(),
            owed: 0.0,
            held: Default::default(),
            shift_applied: false,
            ctrl_applied: false,
            pending_run: run,
            frames: 0,
            audio,
            paused: false,
            message: String::new(),
        };
        if let Some(a) = &app.audio {
            app.bbc.bus.sound.set_sample_rate(a.sample_rate() as f64);
            app.bbc.bus.sound.enabled = true;
        }
        app
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        use bbc_rs::machine::keyboard as kb;
        let events = ctx.input(|i| i.events.clone());
        let command = ctx.input(|i| i.modifiers.command);
        // The characters the host produced this frame, in order: symbols are typed by what they
        // *say* (so `*` and `!` work on any layout), letters and everything else by position.
        let mut texts: std::collections::VecDeque<char> = events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Text(t) => t.chars().next(),
                _ => None,
            })
            .collect();
        for event in events {
            let egui::Event::Key {
                key,
                physical_key,
                pressed,
                repeat,
                ..
            } = event
            else {
                continue;
            };
            if repeat {
                continue;
            }
            let key = physical_key.unwrap_or(key);
            if pressed && command {
                self.shortcut(key);
                continue;
            }
            if key == egui::Key::F12 || key == egui::Key::Pause {
                if pressed {
                    self.bbc.break_reset();
                }
                continue;
            }
            if pressed && key == egui::Key::F11 {
                self.save_snapshot();
                continue;
            }
            if !pressed {
                if let Some((code, _)) = self.held.remove(&key) {
                    self.bbc.key(code, false);
                }
                continue;
            }
            let Some(positional) = keymap::matrix_code(key) else {
                continue;
            };
            let typed = if keymap::produces_text(key) {
                texts.pop_front()
            } else {
                None
            };
            let by_char = typed
                .filter(|c| !c.is_ascii_alphabetic())
                .and_then(kb::ascii_to_key);
            let (code, shift) = match by_char {
                Some((code, shift)) => (code, Some(shift)),
                None => (positional, None),
            };
            if let Some((old, _)) = self.held.insert(key, (code, shift)) {
                self.bbc.key(old, false);
            }
            self.bbc.key(code, true);
        }
        // Shift and Ctrl are modifiers in egui, not keys. A symbol typed by character decides
        // SHIFT itself; otherwise the host's SHIFT is passed through. Only changes are applied, so
        // the typist (`--run`) is not overridden.
        let (host_shift, ctrl) = ctx.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
        let by_char: Vec<bool> = self.held.values().filter_map(|&(_, s)| s).collect();
        let shift = if by_char.is_empty() {
            host_shift
        } else {
            by_char.contains(&true)
        };
        if shift != self.shift_applied {
            self.shift_applied = shift;
            self.bbc.key(kb::SHIFT, shift);
        }
        let ctrl = ctrl && !command;
        if ctrl != self.ctrl_applied {
            self.ctrl_applied = ctrl;
            self.bbc.key(kb::CTRL, ctrl);
        }
    }

    fn shortcut(&mut self, key: egui::Key) {
        match key {
            egui::Key::O => {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("disc", &["ssd", "dsd"])
                    .pick_file()
                {
                    self.message = match load_disc(&mut self.bbc, 0, &p) {
                        Ok(()) => format!("disc: {}", p.display()),
                        Err(e) => e,
                    };
                }
            }
            egui::Key::T => {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("tape", &["uef"])
                    .pick_file()
                {
                    self.message = match std::fs::read(&p)
                        .map_err(|e| e.to_string())
                        .and_then(|b| self.bbc.insert_tape(&b))
                    {
                        Ok(()) => format!("tape: {}", p.display()),
                        Err(e) => e,
                    };
                }
            }
            egui::Key::L => {
                self.message = match std::fs::read("bbc.snap")
                    .map_err(|e| e.to_string())
                    .and_then(|b| self.bbc.load_state(&b))
                {
                    Ok(()) => "snapshot loaded".into(),
                    Err(e) => e,
                };
            }
            egui::Key::P => self.paused = !self.paused,
            _ => {}
        }
    }

    fn save_snapshot(&mut self) {
        self.message = match std::fs::write("bbc.snap", self.bbc.save_state()) {
            Ok(()) => "snapshot saved to bbc.snap".into(),
            Err(e) => e.to_string(),
        };
    }

    fn run_machine(&mut self) {
        let now = Instant::now();
        self.owed += (now - self.last).as_secs_f64().min(0.25);
        self.last = now;
        if self.paused {
            self.owed = 0.0;
            return;
        }
        while self.owed >= FRAME_SECONDS {
            self.bbc.run_frame();
            self.frames += 1;
            if self.frames == BOOT_FRAMES
                && let Some(text) = self.pending_run.take()
            {
                self.bbc.type_text(&text);
            }
            self.owed -= FRAME_SECONDS;
            if let Some(a) = &self.audio {
                let samples = self.bbc.bus.sound.take_samples();
                a.push(&samples);
            }
        }
    }

    fn update_texture(&mut self, ctx: &egui::Context) {
        let frame = self.bbc.framebuffer();
        let crop_x = if self.bbc.bus.video.ula.teletext() {
            CROP_X_TELETEXT
        } else {
            CROP_X
        };
        let mut pixels = Vec::with_capacity(CROP_W * CROP_H);
        for y in CROP_Y..CROP_Y + CROP_H.min(CANVAS_H - CROP_Y) {
            for &p in &frame[y * CANVAS_W + crop_x..y * CANVAS_W + crop_x + CROP_W] {
                pixels.push(egui::Color32::from_rgb(
                    (p >> 16) as u8,
                    (p >> 8) as u8,
                    p as u8,
                ));
            }
        }
        let image = egui::ColorImage {
            size: [CROP_W, CROP_H],
            source_size: egui::vec2(CROP_W as f32, CROP_H as f32),
            pixels,
        };
        match &mut self.texture {
            Some(t) => t.set(image, egui::TextureOptions::NEAREST),
            None => {
                self.texture =
                    Some(ctx.load_texture("screen", image, egui::TextureOptions::NEAREST))
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_keys(ctx);
        self.run_machine();
        self.update_texture(ctx);
        ctx.request_repaint(); // keep emulating even when nothing else changes
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.message.is_empty() {
            egui::Panel::bottom("status").show(ui, |ui| {
                ui.label(&self.message);
            });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
            .show(ui, |ui| {
                if let Some(t) = &self.texture {
                    let avail = ui.available_size();
                    let aspect = 4.0 / 3.0;
                    let (w, h) = if avail.x / avail.y > aspect {
                        (avail.y * aspect, avail.y)
                    } else {
                        (avail.x, avail.x / aspect)
                    };
                    ui.centered_and_justified(|ui| {
                        ui.image((t.id(), egui::vec2(w, h)));
                    });
                }
            });
    }
}

fn main() {
    let options = parse_args();
    let bbc = match build_machine(&options) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("bbc: {e}");
            std::process::exit(1);
        }
    };
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 720.0])
            .with_title("BBC Micro"),
        ..Default::default()
    };
    let (mute, run) = (options.mute, options.run.clone());
    if let Err(e) = eframe::run_native(
        "BBC Micro",
        native,
        Box::new(move |_| Ok(Box::new(App::new(bbc, mute, run)))),
    ) {
        eprintln!("bbc: {e}");
    }
}

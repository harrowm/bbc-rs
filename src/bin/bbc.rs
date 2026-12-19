//! `bbc`: the BBC Micro window. Usage:
//! `bbc [--disc FILE.ssd|dsd] [--disc2 FILE] [--tape FILE.uef] [--roms DIR] [--run "TEXT\n"] [--mute] [--crtc hd|vl]`
//!
//! Keys: F1-F10 are f0-f9, F12 / Pause is BREAK (hold SHIFT for a disc boot), End is COPY.
//! Shortcuts: Cmd/Ctrl+O open a disc, Cmd/Ctrl+T open a tape, F11 saves a snapshot (`bbc.snap`),
//! Cmd/Ctrl+L loads it, Cmd/Ctrl+S saves a PNG screenshot, Cmd/Ctrl+P pauses. Everything else is in
//! the menu bar; files can also be dropped on the window.

use std::path::{Path, PathBuf};
use std::time::Instant;

use bbc_rs::machine::crtc6845::CrtcType;
use bbc_rs::machine::disk::DiskImage;
use bbc_rs::machine::tape::Tape;
use bbc_rs::machine::{
    Bbc,
    video::{CANVAS_H, CANVAS_W},
};
use bbc_rs::ui::{audio::AudioOutput, keymap, screenshot};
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

#[derive(Clone)]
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
    options: Options,
    /// Where each drive's image came from (for Save).
    disc_paths: [Option<PathBuf>; 2],
    muted: bool,
    /// Emulated speed as a multiple of real time.
    speed: f64,
    integer_scaling: bool,
    show_catalogue: Option<usize>,
    show_help: bool,
    show_about: bool,
    /// Frames of the boot SHIFT still to hold for SHIFT+BREAK.
    shift_break: u32,
    shots: u32,
}

const MAX_SPEED: f64 = 8.0;

impl App {
    fn new(bbc: Bbc, options: Options) -> Self {
        let (mute, run) = (options.mute, options.run.clone());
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
            disc_paths: options.disc.clone(),
            muted: mute,
            speed: 1.0,
            integer_scaling: false,
            show_catalogue: None,
            show_help: false,
            show_about: false,
            shift_break: 0,
            shots: 0,
            options,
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
            egui::Key::O => self.open_disc(0),
            egui::Key::T => self.open_tape(),
            egui::Key::L => self.load_snapshot(Path::new("bbc.snap")),
            egui::Key::S => self.save_screenshot(false),
            egui::Key::P => self.paused = !self.paused,
            _ => {}
        }
    }

    fn save_snapshot(&mut self) {
        self.save_snapshot_to(Path::new("bbc.snap"));
    }

    fn save_snapshot_to(&mut self, path: &Path) {
        self.message = match std::fs::write(path, self.bbc.save_state()) {
            Ok(()) => format!("snapshot saved to {}", path.display()),
            Err(e) => e.to_string(),
        };
    }

    fn load_snapshot(&mut self, path: &Path) {
        self.message = match std::fs::read(path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|b| self.bbc.load_state(&b))
        {
            Ok(()) => format!("snapshot loaded from {}", path.display()),
            Err(e) => e,
        };
    }

    // ---- Discs and tape ----------------------------------------------------------------------

    fn open_disc(&mut self, drive: usize) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("disc image", &["ssd", "dsd"])
            .pick_file()
        {
            self.insert_disc_file(drive, p);
        }
    }

    fn insert_disc_file(&mut self, drive: usize, p: PathBuf) {
        self.message = match load_disc(&mut self.bbc, drive, &p) {
            Ok(()) => {
                let m = format!("drive {drive}: {}", p.display());
                self.disc_paths[drive] = Some(p);
                m
            }
            Err(e) => e,
        };
    }

    fn eject_disc(&mut self, drive: usize) {
        self.bbc.bus.fdc.drives[drive] = None;
        self.disc_paths[drive] = None;
        self.message = format!("drive {drive} ejected");
    }

    fn new_disc(&mut self, drive: usize) {
        self.bbc.bus.fdc.drives[drive] = Some(DiskImage::blank_80_track(1));
        self.disc_paths[drive] = None;
        self.message = format!("drive {drive}: new blank 80 track disc (use Save to keep it)");
    }

    /// Write a drive's image back to a file: to its own path, or to a chosen one.
    fn save_disc(&mut self, drive: usize, choose: bool) {
        let Some(disc) = self.bbc.bus.fdc.drives[drive].as_ref() else {
            return;
        };
        let double = disc.sides == 2;
        let path = match (&self.disc_paths[drive], choose) {
            (Some(p), false) => p.clone(),
            _ => {
                let ext = if double { "dsd" } else { "ssd" };
                let Some(p) = rfd::FileDialog::new()
                    .add_filter("disc image", &[ext])
                    .set_file_name(format!("disc.{ext}"))
                    .save_file()
                else {
                    return;
                };
                p
            }
        };
        self.message = match std::fs::write(&path, disc.to_bytes()) {
            Ok(()) => {
                if let Some(d) = self.bbc.bus.fdc.drives[drive].as_mut() {
                    d.modified = false;
                }
                let m = format!("drive {drive} saved to {}", path.display());
                self.disc_paths[drive] = Some(path);
                m
            }
            Err(e) => format!("{}: {e}", path.display()),
        };
    }

    fn open_tape(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("tape (UEF)", &["uef"])
            .pick_file()
        {
            self.insert_tape_file(&p);
        }
    }

    fn insert_tape_file(&mut self, p: &Path) {
        self.message = match std::fs::read(p)
            .map_err(|e| format!("{}: {e}", p.display()))
            .and_then(|b| self.bbc.insert_tape(&b))
        {
            Ok(()) => format!("tape: {}", p.display()),
            Err(e) => e,
        };
    }

    // ---- Reset, screenshots ------------------------------------------------------------------

    /// Power off and on: new chips and empty RAM, but the same discs and tape.
    fn power_cycle(&mut self) {
        let drives = std::mem::take(&mut self.bbc.bus.fdc.drives);
        let tape = std::mem::replace(&mut self.bbc.bus.tape, Tape::new());
        match build_machine(&Options {
            disc: [None, None],
            tape: None,
            ..self.options.clone()
        }) {
            Ok(mut b) => {
                b.bus.fdc.drives = drives;
                b.bus.tape = tape;
                if let Some(a) = &self.audio {
                    b.bus.sound.set_sample_rate(a.sample_rate() as f64);
                }
                b.bus.sound.enabled = self.bbc.bus.sound.enabled;
                self.bbc = b;
                self.message = "power cycled".into();
            }
            Err(e) => {
                self.bbc.bus.fdc.drives = drives;
                self.bbc.bus.tape = tape;
                self.message = e;
            }
        }
    }

    /// Hold SHIFT through a BREAK so the disc filing system boots the disc.
    fn shift_break(&mut self) {
        self.bbc.key(bbc_rs::machine::keyboard::SHIFT, true);
        self.bbc.break_reset();
        self.shift_break = 100; // two seconds: the MOS reads SHIFT while it starts up
    }

    /// The picture as 0x00RRGGBB pixels, cropped as the window shows it.
    fn picture(&self) -> Vec<u32> {
        let frame = self.bbc.framebuffer();
        let crop_x = if self.bbc.bus.video.ula.teletext() {
            CROP_X_TELETEXT
        } else {
            CROP_X
        };
        let mut pixels = Vec::with_capacity(CROP_W * CROP_H);
        for y in CROP_Y..CROP_Y + CROP_H.min(CANVAS_H - CROP_Y) {
            pixels.extend_from_slice(&frame[y * CANVAS_W + crop_x..y * CANVAS_W + crop_x + CROP_W]);
        }
        pixels
    }

    /// Save the picture as a PNG: `choose` asks where, otherwise `bbc-N.png` in the working directory.
    fn save_screenshot(&mut self, choose: bool) {
        let path = if choose {
            let Some(p) = rfd::FileDialog::new()
                .add_filter("PNG", &["png"])
                .set_file_name("bbc.png")
                .save_file()
            else {
                return;
            };
            p
        } else {
            loop {
                self.shots += 1;
                let p = PathBuf::from(format!("bbc-{}.png", self.shots));
                if !p.exists() {
                    break p;
                }
            }
        };
        let png = screenshot::png_rgb(CROP_W, &self.picture());
        self.message = match std::fs::write(&path, png) {
            Ok(()) => format!("screenshot saved to {}", path.display()),
            Err(e) => format!("{}: {e}", path.display()),
        };
    }

    fn drop_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            let p = f.path().to_path_buf();
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            match ext.as_str() {
                "ssd" | "dsd" => self.insert_disc_file(0, p),
                "uef" | "gz" => self.insert_tape_file(&p),
                "snap" => self.load_snapshot(&p),
                _ => self.message = format!("{}: not a disc, tape or snapshot", p.display()),
            }
        }
    }

    fn run_machine(&mut self) {
        let now = Instant::now();
        self.owed += (now - self.last).as_secs_f64().min(0.25) * self.speed;
        self.owed = self.owed.min(0.5);
        self.last = now;
        if self.paused {
            self.owed = 0.0;
            return;
        }
        while self.owed >= FRAME_SECONDS {
            self.bbc.run_frame();
            self.frames += 1;
            if self.shift_break > 0 {
                self.shift_break -= 1;
                if self.shift_break == 0 {
                    self.bbc.key(bbc_rs::machine::keyboard::SHIFT, false);
                }
            }
            if self.frames == BOOT_FRAMES
                && let Some(text) = self.pending_run.take()
            {
                self.bbc.type_text(&text);
            }
            self.owed -= FRAME_SECONDS;
            // Sound is only pushed at normal speed and when not muted (otherwise it would queue up).
            let samples = self.bbc.bus.sound.take_samples();
            if let Some(a) = &self.audio
                && !self.muted
                && self.speed == 1.0
            {
                a.push(&samples);
            }
        }
    }

    fn update_texture(&mut self, ctx: &egui::Context) {
        let pixels = self
            .picture()
            .into_iter()
            .map(|p| egui::Color32::from_rgb((p >> 16) as u8, (p >> 8) as u8, p as u8))
            .collect();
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
        self.drop_files(ctx);
        self.run_machine();
        self.update_texture(ctx);
        ctx.request_repaint(); // keep emulating even when nothing else changes
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
            .show(ui, |ui| {
                if let Some(t) = &self.texture {
                    let avail = ui.available_size();
                    let aspect = 4.0 / 3.0;
                    let (mut w, mut h) = if avail.x / avail.y > aspect {
                        (avail.y * aspect, avail.y)
                    } else {
                        (avail.x, avail.x / aspect)
                    };
                    if self.integer_scaling {
                        // Whole multiples of the 640 pixel wide picture, when there is room for one.
                        let k = (w / CROP_W as f32).floor().max(1.0);
                        (w, h) = (CROP_W as f32 * k, CROP_W as f32 * k / aspect);
                    }
                    ui.centered_and_justified(|ui| {
                        ui.image((t.id(), egui::vec2(w, h)));
                    });
                }
            });
        self.windows(ui.ctx());
    }
}

impl App {
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Open disc in drive 0...  (Ctrl/Cmd+O)").clicked() {
                    self.open_disc(0);
                    ui.close();
                }
                if ui.button("Open tape...  (Ctrl/Cmd+T)").clicked() {
                    self.open_tape();
                    ui.close();
                }
                ui.separator();
                if ui.button("Save snapshot  (F11)").clicked() {
                    self.save_snapshot();
                    ui.close();
                }
                if ui.button("Save snapshot as...").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("snapshot", &["snap"])
                        .set_file_name("bbc.snap")
                        .save_file()
                    {
                        self.save_snapshot_to(&p);
                    }
                    ui.close();
                }
                if ui.button("Load snapshot  (Ctrl/Cmd+L)").clicked() {
                    self.load_snapshot(Path::new("bbc.snap"));
                    ui.close();
                }
                if ui.button("Load snapshot from...").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("snapshot", &["snap"])
                        .pick_file()
                    {
                        self.load_snapshot(&p);
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("Save screenshot  (Ctrl/Cmd+S)").clicked() {
                    self.save_screenshot(false);
                    ui.close();
                }
                if ui.button("Save screenshot as...").clicked() {
                    self.save_screenshot(true);
                    ui.close();
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Run", |ui| {
                if ui.button("BREAK  (F12)").clicked() {
                    self.bbc.break_reset();
                    ui.close();
                }
                if ui.button("SHIFT+BREAK (boot the disc)").clicked() {
                    self.shift_break();
                    ui.close();
                }
                if ui.button("Power off and on").clicked() {
                    self.power_cycle();
                    ui.close();
                }
                ui.separator();
                let label = if self.paused { "Resume" } else { "Pause" };
                if ui.button(format!("{label}  (Ctrl/Cmd+P)")).clicked() {
                    self.paused = !self.paused;
                    ui.close();
                }
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Slider::new(&mut self.speed, 0.25..=MAX_SPEED)
                            .logarithmic(true)
                            .text("speed"),
                    );
                    if ui.button("1x").clicked() {
                        self.speed = 1.0;
                    }
                });
            });
            ui.menu_button("Disc", |ui| {
                for drive in 0..2 {
                    let title = match (&self.disc_paths[drive], &self.bbc.bus.fdc.drives[drive]) {
                        (Some(p), Some(_)) => format!(
                            "Drive {drive}: {}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        (None, Some(_)) => format!("Drive {drive}: (unsaved disc)"),
                        (_, None) => format!("Drive {drive}: empty"),
                    };
                    ui.menu_button(title, |ui| {
                        let loaded = self.bbc.bus.fdc.drives[drive].is_some();
                        if ui.button("Insert disc image...").clicked() {
                            self.open_disc(drive);
                            ui.close();
                        }
                        if ui.button("New blank disc").clicked() {
                            self.new_disc(drive);
                            ui.close();
                        }
                        if ui
                            .add_enabled(loaded, egui::Button::new("Catalogue..."))
                            .clicked()
                        {
                            self.show_catalogue = Some(drive);
                            ui.close();
                        }
                        if let Some(d) = self.bbc.bus.fdc.drives[drive].as_mut() {
                            ui.checkbox(&mut d.write_protected, "Write protected");
                        }
                        let has_path = self.disc_paths[drive].is_some();
                        let modified = self.bbc.bus.fdc.drives[drive]
                            .as_ref()
                            .is_some_and(|d| d.modified);
                        let save = if has_path { "Save" } else { "Save as..." };
                        let save = if modified {
                            format!("{save} (changed)")
                        } else {
                            save.to_string()
                        };
                        if ui.add_enabled(loaded, egui::Button::new(save)).clicked() {
                            self.save_disc(drive, false);
                            ui.close();
                        }
                        if ui
                            .add_enabled(loaded && has_path, egui::Button::new("Save as..."))
                            .clicked()
                        {
                            self.save_disc(drive, true);
                            ui.close();
                        }
                        if ui.add_enabled(loaded, egui::Button::new("Eject")).clicked() {
                            self.eject_disc(drive);
                            ui.close();
                        }
                    });
                }
            });
            ui.menu_button("Tape", |ui| {
                if ui.button("Insert tape (UEF)...").clicked() {
                    self.open_tape();
                    ui.close();
                }
                let loaded = self.bbc.bus.tape.is_loaded();
                if ui
                    .add_enabled(loaded, egui::Button::new("Rewind"))
                    .clicked()
                {
                    self.bbc.bus.tape.rewind();
                    ui.close();
                }
                if ui.add_enabled(loaded, egui::Button::new("Eject")).clicked() {
                    self.bbc.bus.tape = Tape::new();
                    self.message = "tape ejected".into();
                    ui.close();
                }
                ui.separator();
                let (at, of) = self.bbc.bus.tape.position();
                ui.label(if loaded {
                    format!("Position: block {at} of {of}")
                } else {
                    "No tape".to_string()
                });
                ui.label(
                    "The deck plays while the MOS runs the motor (*TAPE, then CHAIN\"\" or *RUN).",
                );
            });
            ui.menu_button("Sound", |ui| {
                if ui.checkbox(&mut self.muted, "Mute").changed() {
                    self.bbc.bus.sound.enabled = !self.muted && self.audio.is_some();
                }
                if self.audio.is_none() {
                    ui.label("No audio device (or started with --mute).");
                }
            });
            ui.menu_button("View", |ui| {
                ui.checkbox(&mut self.integer_scaling, "Integer scaling");
                let fullscreen = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
                let mut fs = fullscreen;
                if ui.checkbox(&mut fs, "Full screen").changed() {
                    ui.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fs));
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("Keys and shortcuts").clicked() {
                    self.show_help = true;
                    ui.close();
                }
                if ui.button("About").clicked() {
                    self.show_about = true;
                    ui.close();
                }
            });
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let mut parts: Vec<String> = Vec::new();
            for drive in 0..2 {
                if let Some(d) = &self.bbc.bus.fdc.drives[drive] {
                    let name = self.disc_paths[drive]
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "(unsaved)".into());
                    let track = self.bbc.bus.fdc.current_track(drive);
                    parts.push(format!(
                        "drive {drive}: {name} T{track:02}{}{}",
                        if d.write_protected { " WP" } else { "" },
                        if d.modified { " *" } else { "" }
                    ));
                }
            }
            if self.bbc.bus.tape.is_loaded() {
                let (at, of) = self.bbc.bus.tape.position();
                parts.push(format!(
                    "tape {at}/{of}{}",
                    if self.bbc.bus.tape.motor {
                        " (motor on)"
                    } else {
                        ""
                    }
                ));
            }
            if self.paused {
                parts.push("PAUSED".into());
            }
            if self.speed != 1.0 {
                parts.push(format!("{:.2}x", self.speed));
            }
            if !self.message.is_empty() {
                parts.push(self.message.clone());
            }
            ui.label(if parts.is_empty() {
                "ready".to_string()
            } else {
                parts.join("   |   ")
            });
        });
    }

    fn windows(&mut self, ctx: &egui::Context) {
        if let Some(drive) = self.show_catalogue {
            let mut open = true;
            egui::Window::new(format!("Drive {drive} catalogue"))
                .open(&mut open)
                .show(ctx, |ui| match &self.bbc.bus.fdc.drives[drive] {
                    None => {
                        ui.label("No disc.");
                    }
                    Some(d) => {
                        let files = d.catalogue();
                        if files.is_empty() {
                            ui.label("No files (or not a DFS disc).");
                        }
                        egui::Grid::new("cat").striped(true).show(ui, |ui| {
                            ui.strong("name");
                            ui.strong("load");
                            ui.strong("exec");
                            ui.strong("length");
                            ui.end_row();
                            for f in files {
                                ui.monospace(&f.name);
                                ui.monospace(format!("{:05X}", f.load_address));
                                ui.monospace(format!("{:05X}", f.exec_address));
                                ui.monospace(format!("{:05X}", f.length));
                                ui.end_row();
                            }
                        });
                    }
                });
            if !open {
                self.show_catalogue = None;
            }
        }
        egui::Window::new("Keys and shortcuts")
            .open(&mut self.show_help)
            .show(ctx, |ui| {
                ui.label(include_str!("bbc_keys.txt"));
            });
        egui::Window::new("About")
            .open(&mut self.show_about)
            .show(ctx, |ui| {
                ui.heading("bbc-rs");
                ui.label("A cycle-accurate BBC Micro Model B emulator.");
                ui.label("MIT OR Apache-2.0.");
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
    if let Err(e) = eframe::run_native(
        "BBC Micro",
        native,
        Box::new(move |_| Ok(Box::new(App::new(bbc, options)))),
    ) {
        eprintln!("bbc: {e}");
    }
}

//! Ventana: estado del Switch, espacio, lista de juegos, cola de instalación.
use crate::core::{self, Dest, GB};
use eframe::egui::{self, Color32, RichText};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GREEN: Color32 = Color32::from_rgb(90, 200, 120);
const RED: Color32 = Color32::from_rgb(230, 90, 90);
const AMBER: Color32 = Color32::from_rgb(235, 180, 70);

#[derive(Default, Clone)]
struct Status {
    root: Option<String>,
    sd: (u64, u64),   // (free, total)
    nand: (u64, u64), // (free, total)
    checked: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum FileState {
    Pending,
    Copying,
    Done,
    Failed,
    Cancelled,
}

struct JobFile {
    name: String,
    size: u64,
    state: FileState,
    error: String,
}

struct Job {
    dest: Dest,
    files: Vec<JobFile>,
    current: usize,
    copied: u64,      // bytes of the current file
    done_bytes: u64,  // bytes of finished files
    total_bytes: u64,
    started: Instant,
    file_started: Instant,
    finished: Option<Instant>,
}

impl Job {
    fn running(&self) -> bool {
        self.finished.is_none()
    }
    fn overall(&self) -> u64 {
        self.done_bytes + self.copied
    }
    fn speed(&self) -> f64 {
        let end = self.finished.unwrap_or_else(Instant::now);
        self.overall() as f64 / end.duration_since(self.started).as_secs_f64().max(0.5)
    }
}

struct Game {
    path: PathBuf,
    name: String,
    folder: String,
    kind: String,
    size: u64,
    selected: bool,
}

pub struct App {
    status: Arc<Mutex<Status>>,
    refresh: Arc<AtomicBool>,
    job: Arc<Mutex<Option<Job>>>,
    cancel: Arc<AtomicBool>,
    games: Vec<Game>,
    roms: PathBuf,
    roms_was_ok: bool,
    search: String,
    dest: Dest,
}

fn gb(b: u64) -> String {
    format!("{:.1} GB", b as f64 / GB)
}

fn eta(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "—".into();
    }
    let s = secs as u64;
    if s >= 3600 { format!("{}h {:02}m", s / 3600, s % 3600 / 60) } else { format!("{}m {:02}s", s / 60, s % 60) }
}

fn dot(ui: &mut egui::Ui, ok: bool, text: &str) {
    ui.label(RichText::new("●").color(if ok { GREEN } else { RED }));
    ui.label(text);
}

fn load_games(roms: &Path) -> Vec<Game> {
    let mut paths = Vec::new();
    core::games(roms, &mut paths);
    paths.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    paths
        .into_iter()
        .map(|p| Game {
            name: p.file_stem().unwrap_or_default().to_string_lossy().into(),
            folder: p.parent().and_then(|f| f.strip_prefix(roms).ok()).map(|f| f.display().to_string()).unwrap_or_default(),
            kind: core::ext(&p).unwrap_or_default().to_uppercase(),
            size: core::installed_size(&p),
            selected: false,
            path: p,
        })
        .collect()
}

/// Background: watch the Switch.
fn poll(status: Arc<Mutex<Status>>, refresh: Arc<AtomicBool>, job: Arc<Mutex<Option<Job>>>, ctx: egui::Context) {
    loop {
        let root = core::switch_root();
        // Show connection right away; space queries can be slow while MTP is busy.
        {
            let mut s = status.lock().unwrap();
            s.checked = true;
            if root.is_none() {
                s.sd = (0, 0);
                s.nand = (0, 0);
            }
            s.root = root.clone();
        }
        ctx.request_repaint();
        // Don't hammer MTP with space queries mid-copy; refresh after.
        let busy = job.lock().unwrap().as_ref().is_some_and(Job::running);
        if let (Some(r), false) = (&root, busy) {
            let (sd, nand) = (core::space(r, Dest::Sd), core::space(r, Dest::Nand));
            let mut s = status.lock().unwrap();
            // A timed-out query reads as 0: keep the last good numbers.
            if sd.1 > 0 {
                s.sd = sd;
            }
            if nand.1 > 0 {
                s.nand = nand;
            }
        }
        ctx.request_repaint();
        for _ in 0..30 {
            if refresh.swap(false, Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Background: copy the queue one file at a time.
fn work(root: String, paths: Vec<PathBuf>, job: Arc<Mutex<Option<Job>>>, cancel: Arc<AtomicBool>, refresh: Arc<AtomicBool>, ctx: egui::Context) {
    let dest = job.lock().unwrap().as_ref().unwrap().dest;
    for (i, p) in paths.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        {
            let mut g = job.lock().unwrap();
            let j = g.as_mut().unwrap();
            j.current = i;
            j.copied = 0;
            j.file_started = Instant::now();
            j.files[i].state = FileState::Copying;
        }
        ctx.request_repaint();
        let result = core::copy_with_progress(p, &root, dest, &cancel, |c| {
            if let Some(j) = job.lock().unwrap().as_mut() {
                j.copied = c.min(j.files[i].size);
            }
            ctx.request_repaint();
        });
        let mut g = job.lock().unwrap();
        let j = g.as_mut().unwrap();
        j.done_bytes += j.files[i].size;
        j.copied = 0;
        let f = &mut j.files[i];
        match result {
            Ok(()) => {
                f.state = FileState::Done;
                crate::notify(&format!("Listo: {}", f.name));
            }
            Err(e) if cancel.load(Ordering::Relaxed) => {
                f.state = FileState::Cancelled;
                f.error = e;
            }
            Err(e) => {
                f.state = FileState::Failed;
                f.error = e;
                crate::notify(&format!("Falló: {}", f.name));
            }
        }
    }
    let mut g = job.lock().unwrap();
    let j = g.as_mut().unwrap();
    for f in j.files.iter_mut().filter(|f| f.state == FileState::Pending) {
        f.state = FileState::Cancelled;
    }
    j.finished = Some(Instant::now());
    refresh.store(true, Ordering::Relaxed);
    ctx.request_repaint();
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let app = App {
            status: Default::default(),
            refresh: Default::default(),
            job: Default::default(),
            cancel: Default::default(),
            games: Vec::new(),
            roms: core::roms_dir(),
            roms_was_ok: false,
            search: String::new(),
            dest: Dest::Sd,
        };
        let (s, r, j, c) = (app.status.clone(), app.refresh.clone(), app.job.clone(), cc.egui_ctx.clone());
        std::thread::spawn(move || poll(s, r, j, c));
        app
    }

    fn selected_bytes(&self) -> u64 {
        self.games.iter().filter(|g| g.selected).map(|g| g.size).sum()
    }

    fn start(&mut self, root: String, ctx: &egui::Context) {
        let picked: Vec<&Game> = self.games.iter().filter(|g| g.selected).collect();
        let files = picked
            .iter()
            .map(|g| JobFile { name: g.name.clone(), size: g.path.metadata().map(|m| m.len()).unwrap_or(g.size), state: FileState::Pending, error: String::new() })
            .collect::<Vec<_>>();
        let paths: Vec<PathBuf> = picked.iter().map(|g| g.path.clone()).collect();
        let now = Instant::now();
        *self.job.lock().unwrap() = Some(Job {
            dest: self.dest,
            total_bytes: files.iter().map(|f| f.size).sum(),
            files,
            current: 0,
            copied: 0,
            done_bytes: 0,
            started: now,
            file_started: now,
            finished: None,
        });
        self.cancel.store(false, Ordering::Relaxed);
        for g in &mut self.games {
            g.selected = false;
        }
        let (j, c, r, cx) = (self.job.clone(), self.cancel.clone(), self.refresh.clone(), ctx.clone());
        std::thread::spawn(move || work(root, paths, j, c, r, cx));
    }

    fn storage_card(ui: &mut egui::Ui, dest: Dest, (free, total): (u64, u64), adding: u64, connected: bool) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(dest.name()).strong().size(16.0));
            if !connected || total == 0 {
                ui.label(RichText::new("Sin datos").weak());
                return;
            }
            let used = total - free.min(total);
            let after = used + adding;
            let frac = after as f32 / total as f32;
            let color = if adding == 0 { Color32::from_rgb(90, 150, 230) } else if after > total { RED } else if frac > 0.95 { AMBER } else { GREEN };
            ui.add(
                egui::ProgressBar::new(frac.min(1.0))
                    .fill(color)
                    .text(format!("{} usados de {}", gb(after.min(total)), gb(total))),
            );
            ui.horizontal(|ui| {
                ui.label(format!("Libre: {}", gb(free)));
                if adding > 0 {
                    if after > total {
                        ui.label(RichText::new(format!("No cabe: faltan {}", gb(after - total))).color(RED).strong());
                    } else {
                        ui.label(RichText::new(format!("Quedarán {}", gb(total - after))).color(color));
                    }
                }
            });
        });
    }

    fn job_panel(&mut self, ui: &mut egui::Ui) {
        let mut close = false;
        {
            let g = self.job.lock().unwrap();
            let Some(j) = g.as_ref() else { return };
            let running = j.running();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let title = if running {
                    format!("Instalando en {}", j.dest.name())
                } else {
                    let ok = j.files.iter().filter(|f| f.state == FileState::Done).count();
                    format!("Terminado: {ok} de {} instalados", j.files.len())
                };
                ui.label(RichText::new(title).strong().size(16.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if running {
                        if ui.button("Cancelar").clicked() {
                            self.cancel.store(true, Ordering::Relaxed);
                        }
                    } else if ui.button("Cerrar").clicked() {
                        close = true;
                    }
                });
            });
            let speed = j.speed();
            if running {
                let f = &j.files[j.current];
                let file_frac = if f.size > 0 { j.copied as f32 / f.size as f32 } else { 0.0 };
                let file_speed = j.copied as f64 / j.file_started.elapsed().as_secs_f64().max(0.5);
                ui.label(format!("Archivo {} de {}: {}", j.current + 1, j.files.len(), f.name));
                ui.add(
                    egui::ProgressBar::new(file_frac)
                        .text(format!("{:.0}%  ·  {} de {}  ·  quedan {}", file_frac * 100.0, gb(j.copied), gb(f.size), eta((f.size - j.copied) as f64 / file_speed)))
                        .animate(true),
                );
            }
            let all_frac = if j.total_bytes > 0 { j.overall() as f32 / j.total_bytes as f32 } else { 0.0 };
            ui.add(egui::ProgressBar::new(all_frac).fill(GREEN).text(format!(
                "Total {:.0}%  ·  {} de {}",
                all_frac * 100.0,
                gb(j.overall()),
                gb(j.total_bytes)
            )));
            ui.horizontal(|ui| {
                ui.label(format!("Velocidad: {:.1} MB/s", speed / 1e6));
                ui.separator();
                let elapsed = j.finished.unwrap_or_else(Instant::now).duration_since(j.started).as_secs_f64();
                ui.label(format!("Tiempo: {}", eta(elapsed)));
                if running {
                    ui.separator();
                    ui.label(format!("Falta aprox.: {}", eta((j.total_bytes - j.overall()) as f64 / speed)));
                }
            });
            if running {
                ui.label(RichText::new("No desconectes el cable ni salgas de DBI.").color(AMBER));
            }
            egui::CollapsingHeader::new("Detalle de la cola").default_open(true).show(ui, |ui| {
                for f in &j.files {
                    ui.horizontal(|ui| {
                        let (icon, color) = match f.state {
                            FileState::Pending => ("…", Color32::GRAY),
                            FileState::Copying => ("»", AMBER),
                            FileState::Done => ("✔", GREEN),
                            FileState::Failed => ("✖", RED),
                            FileState::Cancelled => ("■", Color32::GRAY),
                        };
                        ui.label(RichText::new(icon).color(color).strong());
                        ui.label(&f.name);
                        ui.label(RichText::new(gb(f.size)).weak());
                        if !f.error.is_empty() {
                            ui.label(RichText::new(&f.error).color(RED).small());
                        }
                    });
                }
            });
        }
        if close {
            *self.job.lock().unwrap() = None;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let st = self.status.lock().unwrap().clone();
        // (Re)load when the games folder shows up (e.g. the drive gets plugged in).
        let roms_ok = self.roms.is_dir();
        if roms_ok && !self.roms_was_ok {
            self.games = load_games(&self.roms);
        }
        self.roms_was_ok = roms_ok;
        let running = self.job.lock().unwrap().as_ref().is_some_and(Job::running);
        let has_job = self.job.lock().unwrap().is_some();
        if running {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let adding = self.selected_bytes();
        let connected = st.root.is_some();

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Instalador para Switch").size(22.0).strong());
                ui.add_space(16.0);
                if !st.checked {
                    ui.spinner();
                    ui.label("Buscando el Switch…");
                } else {
                    dot(ui, connected, if connected { "Switch conectado (DBI)" } else { "Switch no conectado" });
                }
                ui.separator();
                dot(ui, roms_ok, if roms_ok { "Carpeta de juegos lista" } else { "Carpeta de juegos no encontrada" });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Actualizar").clicked() {
                        self.refresh.store(true, Ordering::Relaxed);
                        self.games = load_games(&self.roms);
                    }
                });
            });
            if st.checked && !connected {
                ui.label(RichText::new("Conecta el cable y en el Switch abre DBI → Run MTP responder.").color(AMBER));
            }
            ui.add_space(6.0);
            ui.columns(2, |cols| {
                let add = |d: Dest| if d == self.dest { adding } else { 0 };
                App::storage_card(&mut cols[0], Dest::Sd, st.sd, add(Dest::Sd), connected);
                App::storage_card(&mut cols[1], Dest::Nand, st.nand, add(Dest::Nand), connected);
            });
            ui.add_space(6.0);
        });

        if has_job {
            egui::Panel::bottom("job").resizable(true).show(ui, |ui| self.job_panel(ui));
        }

        egui::Panel::right("cart").min_size(300.0).show(ui, |ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Instalar en").strong().size(16.0));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.dest, Dest::Sd, "microSD");
                ui.selectable_value(&mut self.dest, Dest::Nand, "Memoria interna");
            });
            ui.separator();
            let picked: Vec<usize> = (0..self.games.len()).filter(|&i| self.games[i].selected).collect();
            ui.label(RichText::new(format!("Seleccionados: {}", picked.len())).strong());
            egui::ScrollArea::vertical().max_height(ui.available_height() - 140.0).show(ui, |ui| {
                for &i in &picked {
                    ui.horizontal(|ui| {
                        if ui.small_button("✖").on_hover_text("Quitar").clicked() {
                            self.games[i].selected = false;
                        }
                        ui.label(RichText::new(gb(self.games[i].size)).weak());
                        ui.label(&self.games[i].name);
                    });
                }
                if picked.is_empty() {
                    ui.label(RichText::new("Marca juegos en la lista.").weak());
                }
            });
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                let free = if self.dest == Dest::Sd { st.sd.0 } else { st.nand.0 };
                let fits = adding <= free;
                let can = connected && !picked.is_empty() && fits && !running;
                let btn = egui::Button::new(RichText::new("Instalar").size(18.0).strong()).min_size(egui::vec2(ui.available_width(), 40.0));
                let resp = ui.add_enabled(can, btn);
                if resp.clicked() {
                    if let Some(root) = st.root.clone() {
                        self.start(root, ctx);
                    }
                }
                let why = if running {
                    Some(("Espera a que termine la instalación actual.", AMBER))
                } else if !connected {
                    Some(("Conecta el Switch para instalar.", RED))
                } else if !picked.is_empty() && !fits {
                    Some(("No cabe en el destino elegido.", RED))
                } else {
                    None
                };
                if let Some((t, c)) = why {
                    ui.label(RichText::new(t).color(c));
                }
                if picked.iter().any(|&i| core::is_compressed(&self.games[i].path)) {
                    ui.label(RichText::new("Incluye .nsz: el tamaño es una estimación.").weak().small());
                }
                ui.label(format!("Libre en {}: {}", self.dest.name(), gb(free)));
                ui.label(RichText::new(format!("Total: {}", gb(adding))).strong().size(16.0));
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Buscar:");
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("nombre o carpeta").desired_width(260.0));
                if !self.search.is_empty() && ui.small_button("✖").clicked() {
                    self.search.clear();
                }
                ui.separator();
                ui.label(RichText::new(format!("{} juegos", self.games.len())).weak());
                if ui.button("Quitar selección").clicked() {
                    for g in &mut self.games {
                        g.selected = false;
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Carpeta de juegos:");
                ui.label(RichText::new(self.roms.display().to_string()).monospace());
                if ui.button("Cambiar…").clicked() {
                    if let Some(dir) = rfd::FileDialog::new().set_directory(&self.roms).pick_folder() {
                        let _ = core::set_roms_dir(&dir);
                        self.games = load_games(&dir);
                        self.roms = dir;
                    }
                }
            });
            if !roms_ok {
                ui.label(RichText::new("No encuentro esa carpeta. Conecta el disco o elige otra con «Cambiar…».").color(AMBER));
            } else if self.games.is_empty() {
                ui.label(RichText::new("No hay juegos (.nsp .nsz .xci .xcz) en esta carpeta.").color(AMBER));
            }
            let q = self.search.to_lowercase();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let mut last_folder = None;
                for g in self.games.iter_mut().filter(|g| q.is_empty() || g.name.to_lowercase().contains(&q) || g.folder.to_lowercase().contains(&q)) {
                    if last_folder.as_deref() != Some(g.folder.as_str()) {
                        ui.add_space(4.0);
                        let title = if g.folder.is_empty() { "(sin carpeta)" } else { g.folder.as_str() };
                        ui.label(RichText::new(title).weak().small());
                        last_folder = Some(g.folder.clone());
                    }
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut g.selected, "");
                        let kind_color = if core::is_compressed(&g.path) { AMBER } else { Color32::from_rgb(120, 160, 230) };
                        ui.label(RichText::new(format!("{:<3}", g.kind)).monospace().small().color(kind_color));
                        ui.label(RichText::new(format!("{:>8}", gb(g.size))).monospace());
                        if ui.selectable_label(g.selected, &g.name).clicked() {
                            g.selected = !g.selected;
                        }
                    });
                }
            });
        });
    }
}

pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1150.0, 760.0]).with_app_id("switch-install").with_title("Instalador para Switch"),
        ..Default::default()
    };
    eframe::run_native("Instalador para Switch", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

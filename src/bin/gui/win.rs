use eframe::egui;
use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use vlc_rpc::{cover, lookup, overrides, parse, player};

const WAITING: &str = "Waiting for VLC...";
const COVER_SIZE: egui::Vec2 = egui::vec2(130.0, 195.0);
const COVER_DELAY: Duration = Duration::from_millis(500);

type CoverResult = (u64, Option<egui::ColorImage>);

struct App {
    file_label: String,
    status: String,
    name: String,
    cover: String,
    season: u32,
    episode: u32,
    ep_title: String,
    series_wide: bool,
    url: Option<String>,
    info: Option<parse::Info>,
    players: Receiver<Option<(String, String)>>,
    preview: Option<egui::TextureHandle>,
    cover_gen: u64,
    cover_due: Option<Instant>,
    covers_tx: Sender<CoverResult>,
    covers_rx: Receiver<CoverResult>,
}

/// Polls VLC off the UI thread and sends (url, title) whenever the playing file changes.
fn watch_player(ctx: egui::Context) -> Receiver<Option<(String, String)>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut last: Option<String> = None;
        loop {
            let now = player::read().map(|p| (p.url, p.title));
            let url = now.as_ref().map(|n| n.0.clone());
            if url != last {
                if tx.send(now).is_err() {
                    return;
                }
                ctx.request_repaint();
                last = url;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    rx
}

/// Loads the preview image from a web address or from a file on this computer.
fn fetch_cover(source: &str) -> Option<egui::ColorImage> {
    let buf = if let Some(path) = cover::local_path(source) {
        cover::check(&path).ok()?;
        std::fs::read(path).ok()?
    } else {
        let resp = ureq::get(source).timeout(Duration::from_secs(8)).call().ok()?;
        let mut buf = Vec::new();
        resp.into_reader().take(20_000_000).read_to_end(&mut buf).ok()?;
        buf
    };
    let img = image::load_from_memory(&buf).ok()?.thumbnail(260, 390).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

fn wide(s: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(s).desired_width(f32::INFINITY)
}

fn opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() { None } else { Some(t.to_string()) }
}

impl App {
    fn new(ctx: &egui::Context) -> App {
        let (covers_tx, covers_rx) = mpsc::channel();
        App {
            file_label: WAITING.to_string(),
            status: String::new(),
            name: String::new(),
            cover: String::new(),
            season: 0,
            episode: 0,
            ep_title: String::new(),
            series_wide: true,
            url: None,
            info: None,
            players: watch_player(ctx.clone()),
            preview: None,
            cover_gen: 0,
            cover_due: None,
            covers_tx,
            covers_rx,
        }
    }

    fn on_player(&mut self, p: Option<(String, String)>) {
        let Some((url, title)) = p else {
            self.url = None;
            self.file_label = WAITING.to_string();
            return;
        };
        self.info = Some(parse::parse(&url, &title));
        self.file_label = parse::file_name(&url);
        self.url = Some(url);
        self.fill();
    }

    fn fill(&mut self) {
        let (Some(url), Some(info)) = (&self.url, &self.info) else { return };
        let data = overrides::load();
        let series = data.series.get(&info.title.to_lowercase()).cloned().unwrap_or_default();
        let file = data.files.get(url).cloned().unwrap_or_default();
        let found = lookup::load_cache().get(&lookup::key(info)).cloned().unwrap_or_default();

        self.name = file
            .name
            .or(series.name)
            .unwrap_or_else(|| if found.name.is_empty() { info.title.clone() } else { found.name.clone() });
        self.cover = file.cover.or(series.cover).or(found.poster).unwrap_or_default();
        self.season = file.season.or(info.season).unwrap_or(0);
        self.episode = file.episode.or(info.episode).unwrap_or(0);
        self.ep_title = file.ep_title.unwrap_or_default();
        self.status.clear();
        self.schedule_cover();
    }

    fn save(&mut self) {
        let (Some(url), Some(info)) = (&self.url, &self.info) else {
            self.status = "Nothing playing in VLC".to_string();
            return;
        };
        if let Some(path) = cover::local_path(&self.cover) {
            if let Err(e) = cover::check(&path) {
                self.status = e;
                return;
            }
        }
        let mut data = overrides::load();
        let mut file = overrides::FileOverride::default();
        if self.season > 0 {
            file.season = Some(self.season);
        }
        if self.episode > 0 {
            file.episode = Some(self.episode);
        }
        file.ep_title = opt(&self.ep_title);
        let meta = overrides::Meta { name: opt(&self.name), cover: opt(&self.cover) };
        if self.series_wide {
            data.series.insert(info.title.to_lowercase(), meta);
        } else {
            file.name = meta.name;
            file.cover = meta.cover;
        }
        data.files.insert(url.clone(), file);
        overrides::save(&data);
        self.status = if cover::is_local(&self.cover) {
            "Saved. A cover from a file is uploaded the first time it is shown.".to_string()
        } else {
            "Saved".to_string()
        };
    }

    fn reset(&mut self) {
        let (Some(url), Some(info)) = (&self.url, &self.info) else { return };
        let mut data = overrides::load();
        data.files.remove(url);
        data.series.remove(&info.title.to_lowercase());
        overrides::save(&data);
        self.fill();
        self.status = "Reset to auto".to_string();
    }

    fn schedule_cover(&mut self) {
        self.cover_gen += 1;
        self.cover_due = Some(Instant::now() + COVER_DELAY);
    }

    fn tick_cover(&mut self, ctx: &egui::Context) {
        while let Ok((gen, img)) = self.covers_rx.try_recv() {
            if gen != self.cover_gen {
                continue;
            }
            match img {
                Some(img) => self.preview = Some(ctx.load_texture("cover", img, egui::TextureOptions::LINEAR)),
                None => {
                    self.preview = None;
                    self.status = "Cover failed to load".to_string();
                }
            }
        }

        let Some(due) = self.cover_due else { return };
        let now = Instant::now();
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.cover_due = None;
        let url = self.cover.trim().to_string();
        if let Some(path) = cover::local_path(&url) {
            if let Err(e) = cover::check(&path) {
                self.preview = None;
                self.status = e;
                return;
            }
        } else if !url.starts_with("http") {
            self.preview = None;
            return;
        }
        let (gen, tx, ctx) = (self.cover_gen, self.covers_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send((gen, fetch_cover(&url)));
            ctx.request_repaint();
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        while let Ok(p) = self.players.try_recv() {
            self.on_player(p);
        }
        self.tick_cover(&ctx);

        // Dropping an image file on the window uses it as the cover.
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(path) = dropped.into_iter().map(|f| f.path().to_path_buf()).find(|p| !p.as_os_str().is_empty()) {
            self.cover = path.display().to_string();
            self.status = "Cover set from the dropped file. Press Save to apply it.".to_string();
            self.schedule_cover();
        }

        egui::CentralPanel::default().show(ui, |ui| {
            ui.weak(&self.file_label);
            ui.add_space(8.0);

            ui.horizontal_top(|ui| {
                let (rect, _) = ui.allocate_exact_size(COVER_SIZE, egui::Sense::hover());
                match &self.preview {
                    Some(tex) => {
                        ui.put(rect, egui::Image::new(tex).max_size(COVER_SIZE));
                    }
                    None => {
                        ui.painter().rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                    }
                }
                ui.add_space(6.0);

                ui.vertical(|ui| {
                    egui::Grid::new("fields").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                        ui.label("Name");
                        ui.add(wide(&mut self.name));
                        ui.end_row();

                        ui.label("Cover");
                        ui.horizontal(|ui| {
                            let edit = egui::TextEdit::singleline(&mut self.cover)
                                .desired_width((ui.available_width() - 82.0).max(60.0))
                                .hint_text("web link or file path (or drop an image here)");
                            if ui.add(edit).changed() {
                                self.schedule_cover();
                            }
                            if ui.button("Browse...").clicked() {
                                let picked = rfd::FileDialog::new()
                                    .set_title("Choose a cover image")
                                    .add_filter("Images", &["jpg", "jpeg", "png", "webp", "gif"])
                                    .pick_file();
                                if let Some(path) = picked {
                                    self.cover = path.display().to_string();
                                    self.schedule_cover();
                                }
                            }
                        });
                        ui.end_row();

                        ui.label("Season (0 = auto)");
                        ui.add(egui::DragValue::new(&mut self.season).range(0..=99));
                        ui.end_row();

                        ui.label("Episode (0 = auto)");
                        ui.add(egui::DragValue::new(&mut self.episode).range(0..=9999));
                        ui.end_row();

                        ui.label("Episode title");
                        ui.add(wide(&mut self.ep_title));
                        ui.end_row();
                    });
                    ui.add_space(4.0);
                    ui.checkbox(&mut self.series_wide, "Apply name and cover to every file of this series");
                });
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Save").clicked() {
                        self.save();
                    }
                    if ui.button("Reset to auto").clicked() {
                        self.reset();
                    }
                });
            });
            ui.label(&self.status);
        });
    }
}

pub fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VLC RPC")
            .with_inner_size([600.0, 330.0])
            .with_min_inner_size([480.0, 300.0]),
        ..Default::default()
    };
    eframe::run_native("vlc-rpc", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

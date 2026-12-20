//! Pixelift desktop app.

// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod i18n;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, TextureHandle, pos2, vec2,
};
use image::ImageFormat;
use pixelift::anim::GifOptions;
use pixelift::file::{Report, SaveOptions, find_images, format_of, output_beside};
use pixelift::{Filter, Kind, Mode, Options, Size};

use i18n::{Lang, Text};
use worker::{Batch, Job, Msg};

const ACCENT: Color32 = Color32::from_rgb(124, 92, 245);
const ACCENT_HOVER: Color32 = Color32::from_rgb(142, 114, 250);
const OK: Color32 = Color32::from_rgb(80, 200, 120);
const ERR: Color32 = Color32::from_rgb(235, 87, 87);
const SUFFIX: &str = "_pixelift";
const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

fn main() {
    let icon = image::load_from_memory(ICON_PNG)
        .map(|img| {
            let img = img
                .resize(256, 256, image::imageops::FilterType::Triangle)
                .to_rgba8();
            egui::IconData {
                width: img.width(),
                height: img.height(),
                rgba: img.into_raw(),
            }
        })
        .unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Pixelift")
            .with_app_id("pixelift")
            .with_inner_size([1140.0, 760.0])
            .with_min_inner_size([880.0, 580.0])
            .with_icon(icon)
            .with_drag_and_drop(true),
        ..Default::default()
    };
    // Files dropped onto the exe arrive as arguments.
    let initial: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let result = eframe::run_native(
        "Pixelift",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, initial)))),
    );
    if let Err(e) = result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Pixelift")
            .set_description(format!("Pixelift could not start:\n\n{e}"))
            .show();
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Ready,
    Queued,
    Working { done: usize, total: usize },
    Done(Report),
    Skipped,
    Failed(String),
}

struct Item {
    id: u64,
    path: PathBuf,
    size: Option<(u32, u32)>,
    thumb: Option<TextureHandle>,
    status: Status,
    output: Option<PathBuf>,
}

struct Settings {
    scale: f32,
    mode: Mode,
    sharpen: f32,
    denoise: f32,
    antiring: f32,
    deblock: f32,
    auto_levels: bool,
    filter: Filter,
    gif_quality: u8,
    jpeg_quality: u8,
    format: Option<ImageFormat>,
    out_dir: Option<PathBuf>,
    overwrite: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let d = Kind::Photo.defaults();
        Self {
            scale: 2.0,
            mode: Mode::Auto,
            sharpen: d.sharpen,
            denoise: d.denoise,
            antiring: d.antiring,
            deblock: 0.5,
            auto_levels: false,
            filter: Filter::Lanczos3,
            gif_quality: 80,
            jpeg_quality: 92,
            format: None,
            out_dir: None,
            overwrite: true,
        }
    }
}

impl Settings {
    fn apply_mode_defaults(&mut self) {
        let kind = match self.mode {
            Mode::Art => Kind::Art,
            _ => Kind::Photo,
        };
        let d = kind.defaults();
        self.sharpen = d.sharpen;
        self.denoise = d.denoise;
        self.antiring = d.antiring;
    }

    fn options(&self) -> Options {
        Options {
            mode: self.mode,
            size: Size::Scale(self.scale),
            filter: self.filter,
            denoise: Some(self.denoise),
            sharpen: Some(self.sharpen),
            antiring: Some(self.antiring),
            deblock: None,
            auto_levels: self.auto_levels,
        }
    }

    fn output_for(&self, input: &Path) -> (PathBuf, ImageFormat) {
        let format = self
            .format
            .or_else(|| format_of(input))
            .unwrap_or(ImageFormat::Png);
        let beside = output_beside(input, SUFFIX, format);
        let path = match &self.out_dir {
            Some(dir) => dir.join(beside.file_name().unwrap_or_default()),
            None => beside,
        };
        (path, format)
    }
}

struct PreviewState {
    id: u64,
    name: String,
    textures: Option<(TextureHandle, TextureHandle, (u32, u32))>,
    error: Option<String>,
    split: f32,
    actual_size: bool,
}

struct App {
    lang: Lang,
    items: Vec<Item>,
    next_id: u64,
    settings: Settings,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    running: bool,
    cancel: Arc<AtomicBool>,
    current: Option<u64>,
    last_output_dir: Option<PathBuf>,
    preview: Option<PreviewState>,
    logo: TextureHandle,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, initial: Vec<PathBuf>) -> Self {
        setup_style(&cc.egui_ctx);
        let logo = image::load_from_memory(ICON_PNG)
            .map(|i| {
                i.resize(96, 96, image::imageops::FilterType::Triangle)
                    .to_rgba8()
            })
            .unwrap_or_else(|_| image::RgbaImage::new(1, 1));
        let logo = cc.egui_ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied(
                [logo.width() as usize, logo.height() as usize],
                logo.as_raw(),
            ),
            egui::TextureOptions::LINEAR,
        );
        let (tx, rx) = channel();
        let mut app = Self {
            lang: Lang::detect(),
            items: Vec::new(),
            next_id: 1,
            settings: Settings::default(),
            tx,
            rx,
            running: false,
            cancel: Arc::new(AtomicBool::new(false)),
            current: None,
            last_output_dir: None,
            preview: None,
            logo,
        };
        app.add_paths(&cc.egui_ctx, initial);
        app
    }

    fn t(&self) -> &'static Text {
        self.lang.text()
    }

    fn add_paths(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let mut new = Vec::new();
        for path in paths {
            let files = if path.is_dir() {
                find_images(&path, true, SUFFIX).unwrap_or_default()
            } else if pixelift::io::is_supported(&path) {
                vec![path]
            } else {
                Vec::new()
            };
            for file in files {
                if self.items.iter().any(|i| i.path == file) {
                    continue;
                }
                let id = self.next_id;
                self.next_id += 1;
                new.push((id, file.clone()));
                self.items.push(Item {
                    id,
                    path: file,
                    size: None,
                    thumb: None,
                    status: Status::Ready,
                    output: None,
                });
            }
        }
        if !new.is_empty() {
            worker::load_info(ctx.clone(), new, self.tx.clone());
        }
    }

    fn pick_files(&mut self, ctx: &egui::Context) {
        let files = rfd::FileDialog::new()
            .add_filter(self.t().images, pixelift::io::EXTENSIONS)
            .pick_files();
        if let Some(files) = files {
            self.add_paths(ctx, files);
        }
    }

    fn pick_folder(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.add_paths(ctx, vec![dir]);
        }
    }

    fn item_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    fn handle_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Info { id, size, thumb } => {
                    if let Some(item) = self.item_mut(id) {
                        item.size = size;
                        item.thumb = thumb;
                        if size.is_none() {
                            item.status = Status::Failed("cannot read this image".into());
                        }
                    }
                }
                Msg::Started { id } => {
                    self.current = Some(id);
                    if let Some(item) = self.item_mut(id) {
                        item.status = Status::Working { done: 0, total: 0 };
                    }
                }
                Msg::Frames { id, done, total } => {
                    if let Some(item) = self.item_mut(id) {
                        item.status = Status::Working { done, total };
                    }
                }
                Msg::Finished { id, result } => {
                    if let Some(item) = self.item_mut(id) {
                        item.status = match result {
                            Ok(report) => Status::Done(report),
                            Err(e) => Status::Failed(e),
                        };
                    }
                }
                Msg::Skipped { id } => {
                    if let Some(item) = self.item_mut(id) {
                        item.status = Status::Skipped;
                    }
                }
                Msg::BatchDone => {
                    self.running = false;
                    self.current = None;
                    for item in &mut self.items {
                        if item.status == Status::Queued {
                            item.status = Status::Ready;
                        }
                    }
                }
                Msg::Preview {
                    id,
                    before,
                    after,
                    size,
                } => {
                    if let Some(p) = self.preview.as_mut().filter(|p| p.id == id) {
                        p.textures = Some((before, after, size));
                    }
                }
                Msg::PreviewFailed { id, error } => {
                    if let Some(p) = self.preview.as_mut().filter(|p| p.id == id) {
                        p.error = Some(error);
                    }
                }
            }
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let mut jobs = Vec::new();
        for item in &mut self.items {
            if item.size.is_none() {
                continue;
            }
            let (output, format) = self.settings.output_for(&item.path);
            item.output = Some(output.clone());
            item.status = Status::Queued;
            jobs.push(Job {
                id: item.id,
                input: item.path.clone(),
                output,
                format,
            });
        }
        if jobs.is_empty() {
            return;
        }
        self.last_output_dir = jobs[0].output.parent().map(Path::to_path_buf);
        self.cancel.store(false, Ordering::Relaxed);
        self.running = true;
        let batch = Batch {
            jobs,
            options: self.settings.options(),
            deblock: self.settings.deblock,
            save: SaveOptions {
                jpeg_quality: self.settings.jpeg_quality,
                gif: GifOptions {
                    quality: self.settings.gif_quality,
                },
            },
            overwrite: self.settings.overwrite,
        };
        worker::run_batch(ctx.clone(), batch, self.cancel.clone(), self.tx.clone());
    }

    fn open_preview(&mut self, ctx: &egui::Context, id: u64) {
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return;
        };
        let Some(output) = item.output.clone() else {
            return;
        };
        self.preview = Some(PreviewState {
            id,
            name: file_name(&item.path),
            textures: None,
            error: None,
            split: 0.5,
            actual_size: false,
        });
        worker::load_preview(ctx.clone(), id, item.path.clone(), output, self.tx.clone());
    }

    // ------------------------------------------------------------------ UI

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add(egui::Image::new((self.logo.id(), vec2(38.0, 38.0))));
            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.label(
                    RichText::new("Pixelift")
                        .size(22.0)
                        .strong()
                        .color(Color32::WHITE),
                );
                ui.label(RichText::new(self.t().subtitle).weak());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (lang, label) in [(Lang::Tr, "TR"), (Lang::En, "EN")] {
                    if ui
                        .add(egui::Button::selectable(self.lang == lang, label))
                        .clicked()
                    {
                        self.lang = lang;
                    }
                }
            });
        });
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let s = &mut self.settings;
        ui.add_enabled_ui(!self.running, |ui| {
            section(ui, t.size);
            ui.horizontal(|ui| {
                for v in [1.0, 2.0, 3.0, 4.0] {
                    let selected = (s.scale - v).abs() < 1e-3;
                    if ui
                        .add(
                            egui::Button::selectable(selected, format!("{v:.0}×"))
                                .min_size(vec2(52.0, 30.0)),
                        )
                        .clicked()
                    {
                        s.scale = v;
                    }
                }
            });
            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(80.0);
            ui.add(
                egui::Slider::new(&mut s.scale, 1.0..=8.0)
                    .step_by(0.25)
                    .suffix("×"),
            )
            .on_hover_text(t.custom);
            ui.label(RichText::new(t.size_hint).small().weak());

            section(ui, t.content);
            let mut mode_changed = false;
            for (mode, name, hint) in [
                (Mode::Auto, t.auto, t.auto_hint),
                (Mode::Photo, t.photo, t.photo_hint),
                (Mode::Art, t.art, t.art_hint),
                (Mode::Pixel, t.pixel, t.pixel_hint),
            ] {
                if ui.radio_value(&mut s.mode, mode, name).changed() {
                    mode_changed = true;
                }
                if s.mode == mode {
                    ui.indent(name, |ui| ui.label(RichText::new(hint).small().weak()));
                }
            }
            if mode_changed {
                s.apply_mode_defaults();
            }

            section(ui, t.quality);
            let pixel = s.mode == Mode::Pixel;
            ui.add_enabled_ui(!pixel, |ui| {
                labeled_slider(ui, t.sharpen, &mut s.sharpen, 0.0..=2.0);
                labeled_slider(ui, t.denoise, &mut s.denoise, 0.0..=1.0);
            });
            if pixel {
                ui.label(RichText::new(t.pixel_note).small().weak());
            }
            ui.checkbox(&mut s.auto_levels, t.auto_contrast);

            ui.add_space(4.0);
            egui::CollapsingHeader::new(t.advanced)
                .default_open(false)
                .show(ui, |ui| {
                    egui::ComboBox::from_label(t.filter)
                        .selected_text(filter_name(s.filter))
                        .show_ui(ui, |ui| {
                            for f in [
                                Filter::Lanczos3,
                                Filter::CatmullRom,
                                Filter::Mitchell,
                                Filter::Bilinear,
                            ] {
                                ui.selectable_value(&mut s.filter, f, filter_name(f));
                            }
                        });
                    labeled_slider(ui, t.antiring, &mut s.antiring, 0.0..=1.0);
                    labeled_slider(ui, t.deblock, &mut s.deblock, 0.0..=1.0);
                    labeled_slider(ui, t.gif_quality, &mut s.gif_quality, 1..=100);
                    labeled_slider(ui, t.jpeg_quality, &mut s.jpeg_quality, 1..=100);
                    if ui.button(t.reset).clicked() {
                        *s = Settings {
                            out_dir: s.out_dir.take(),
                            ..Settings::default()
                        };
                    }
                });

            section(ui, t.output);
            egui::ComboBox::from_label(t.format)
                .selected_text(format_name(s.format, t))
                .show_ui(ui, |ui| {
                    for f in [
                        None,
                        Some(ImageFormat::Png),
                        Some(ImageFormat::Jpeg),
                        Some(ImageFormat::WebP),
                        Some(ImageFormat::Gif),
                    ] {
                        ui.selectable_value(&mut s.format, f, format_name(f, t));
                    }
                });
            let mut in_folder = s.out_dir.is_some();
            ui.radio_value(&mut in_folder, false, t.save_beside);
            ui.horizontal(|ui| {
                ui.radio_value(&mut in_folder, true, t.save_folder);
                if ui.button(t.choose_folder).clicked()
                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                {
                    s.out_dir = Some(dir);
                    in_folder = true;
                }
            });
            if !in_folder {
                s.out_dir = None;
            } else if s.out_dir.is_none() {
                match rfd::FileDialog::new().pick_folder() {
                    Some(dir) => s.out_dir = Some(dir),
                    None => in_folder = false,
                }
            }
            if let (true, Some(dir)) = (in_folder, &s.out_dir) {
                ui.label(RichText::new(dir.display().to_string()).small().weak());
            }
            ui.checkbox(&mut s.overwrite, t.overwrite);
        });
    }

    fn action_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            let count = self.items.iter().filter(|i| i.size.is_some()).count();
            if self.running {
                let cancelling = self.cancel.load(Ordering::Relaxed);
                let button = egui::Button::new(RichText::new(t.cancel).size(16.0))
                    .min_size(vec2(170.0, 40.0));
                if ui.add_enabled(!cancelling, button).clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            } else {
                let label = format!("✨  {}  ({count})", t.enhance);
                let button = egui::Button::new(
                    RichText::new(label)
                        .size(16.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(ACCENT)
                .min_size(vec2(210.0, 40.0));
                if ui.add_enabled(count > 0, button).clicked() {
                    self.start(&ctx);
                }
            }

            let finished = self
                .items
                .iter()
                .filter(|i| {
                    matches!(
                        i.status,
                        Status::Done(_) | Status::Skipped | Status::Failed(_)
                    )
                })
                .count();
            let total = self
                .items
                .iter()
                .filter(|i| i.status != Status::Ready || self.running)
                .count()
                .max(1);
            if self.running {
                let mut fraction = finished as f32 / total as f32;
                let mut text = format!("{finished}/{total}");
                if let Some(item) = self
                    .current
                    .and_then(|id| self.items.iter().find(|i| i.id == id))
                {
                    if let Status::Working {
                        done,
                        total: frames,
                    } = item.status
                        && frames > 0
                    {
                        fraction += done as f32 / frames as f32 / total as f32;
                    }
                    text = format!("{}  {} — {}", text, t.working_on, file_name(&item.path));
                }
                if self.cancel.load(Ordering::Relaxed) {
                    text = t.cancelling.to_string();
                }
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .text(text)
                        .desired_height(26.0),
                );
            } else {
                let done = self
                    .items
                    .iter()
                    .filter(|i| matches!(i.status, Status::Done(_)))
                    .count();
                let failed = self
                    .items
                    .iter()
                    .filter(|i| matches!(i.status, Status::Failed(_)))
                    .count();
                if done + failed > 0 {
                    let mut text = format!("{done} {}", t.summary);
                    if failed > 0 {
                        text.push_str(&format!(" · {failed} {}", t.failed.to_lowercase()));
                    }
                    ui.label(RichText::new(text).color(if failed > 0 { ERR } else { OK }));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(dir) = &self.last_output_dir
                        && done > 0
                        && ui.button(format!("📂  {}", t.open_output)).clicked()
                    {
                        open_path(dir);
                    }
                });
            }
        });
    }

    fn file_list(&mut self, ui: &mut egui::Ui, max_height: f32) {
        let t = self.t();
        let ctx = ui.ctx().clone();
        let mut remove = None;
        let mut compare = None;
        egui::ScrollArea::vertical()
            .max_height(max_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for item in &self.items {
                    egui::Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let thumb_size = vec2(56.0, 56.0);
                                match &item.thumb {
                                    Some(tex) => {
                                        let s = tex.size_vec2();
                                        let scale = (thumb_size.x / s.x).min(thumb_size.y / s.y);
                                        let (rect, _) =
                                            ui.allocate_exact_size(thumb_size, Sense::hover());
                                        let r = Rect::from_center_size(rect.center(), s * scale);
                                        ui.painter().image(
                                            tex.id(),
                                            r,
                                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                            Color32::WHITE,
                                        );
                                    }
                                    None => {
                                        let (rect, _) =
                                            ui.allocate_exact_size(thumb_size, Sense::hover());
                                        ui.painter().rect_filled(
                                            rect,
                                            6,
                                            ui.visuals().extreme_bg_color,
                                        );
                                    }
                                }
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(file_name(&item.path)).strong());
                                    ui.label(RichText::new(self.describe(item)).small().weak());
                                    status_line(ui, &item.status, t);
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add_enabled(!self.running, egui::Button::new("✖"))
                                        .on_hover_text(t.remove)
                                        .clicked()
                                    {
                                        remove = Some(item.id);
                                    }
                                    let output = item.output.as_ref().filter(|_| {
                                        matches!(item.status, Status::Done(_) | Status::Skipped)
                                    });
                                    if let Some(out) = output {
                                        if ui.button("📂").on_hover_text(t.show_in_folder).clicked()
                                        {
                                            reveal(out);
                                        }
                                        if ui.button(format!("👁  {}", t.compare)).clicked() {
                                            compare = Some(item.id);
                                        }
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            });
        if let Some(id) = remove {
            self.items.retain(|i| i.id != id);
            if self.preview.as_ref().is_some_and(|p| p.id == id) {
                self.preview = None;
            }
        }
        if let Some(id) = compare {
            self.open_preview(&ctx, id);
        }
    }

    fn describe(&self, item: &Item) -> String {
        let t = self.t();
        let Some((w, h)) = item.size else {
            return String::new();
        };
        if let Status::Done(r) = &item.status {
            let kind = match r.kind {
                Kind::Photo => t.kind_photo,
                Kind::Art => t.kind_art,
                Kind::Pixel => t.kind_pixel,
            };
            let mut text = format!(
                "{}×{}  →  {}×{}  ·  {kind}",
                r.input_size.0, r.input_size.1, r.output_size.0, r.output_size.1
            );
            if let Some(n) = r.frames {
                text.push_str(&format!("  ·  {n} {}", t.frames));
            }
            return text;
        }
        match pixelift::target_size(Size::Scale(self.settings.scale), w, h) {
            Ok((ow, oh)) => format!("{w}×{h}  →  {ow}×{oh}"),
            Err(_) => format!("{w}×{h}"),
        }
    }

    fn drop_zone(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let rect = ui.available_rect_before_wrap().shrink(4.0);
        let response = ui.allocate_rect(rect, Sense::click());
        let hovered = response.hovered();
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            16,
            if hovered {
                Color32::from_rgba_unmultiplied(124, 92, 245, 22)
            } else {
                ui.visuals().faint_bg_color
            },
        );
        painter.rect_stroke(
            rect,
            16,
            Stroke::new(
                2.0_f32,
                if hovered {
                    ACCENT_HOVER
                } else {
                    ui.visuals().weak_text_color()
                },
            ),
            StrokeKind::Inside,
        );
        let logo_rect = Rect::from_center_size(rect.center() - vec2(0.0, 60.0), vec2(84.0, 84.0));
        painter.image(
            self.logo.id(),
            logo_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        painter.text(
            rect.center() + vec2(0.0, 18.0),
            Align2::CENTER_CENTER,
            t.drop_title,
            FontId::proportional(22.0),
            ui.visuals().strong_text_color(),
        );
        painter.text(
            rect.center() + vec2(0.0, 48.0),
            Align2::CENTER_CENTER,
            t.drop_hint,
            FontId::proportional(15.0),
            ui.visuals().weak_text_color(),
        );
        painter.text(
            rect.center() + vec2(0.0, 76.0),
            Align2::CENTER_CENTER,
            "PNG · JPG · WebP · GIF · BMP · TIFF",
            FontId::proportional(13.0),
            ui.visuals().weak_text_color(),
        );
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            let ctx = ui.ctx().clone();
            self.pick_files(&ctx);
        }
    }

    fn preview_view(&mut self, ui: &mut egui::Ui) {
        let t = self.t();
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&p.name).strong());
            ui.label(RichText::new(t.compare_hint).small().weak());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(format!("✖  {}", t.close)).clicked() {
                    close = true;
                }
                ui.add(egui::Button::selectable(p.actual_size, t.actual_size))
                    .clicked()
                    .then(|| p.actual_size = true);
                ui.add(egui::Button::selectable(!p.actual_size, t.fit))
                    .clicked()
                    .then(|| p.actual_size = false);
            });
        });
        if close {
            self.preview = None;
            return;
        }

        let area = ui.available_rect_before_wrap();
        if let Some(error) = &p.error {
            ui.colored_label(ERR, error);
            return;
        }
        let Some((before, after, size)) = p.textures.clone() else {
            ui.centered_and_justified(|ui| ui.spinner().on_hover_text(t.loading));
            return;
        };

        let full = vec2(size.0 as f32, size.1 as f32) / ui.ctx().pixels_per_point();
        if p.actual_size {
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let (rect, response) = ui.allocate_exact_size(full, Sense::click_and_drag());
                    compare_paint(ui, rect, &response, &before, &after, &mut p.split, t);
                });
        } else {
            let scale = (area.width() / full.x).min(area.height() / full.y);
            let shown = full * scale;
            let rect = Rect::from_center_size(area.center(), shown);
            let response = ui.allocate_rect(rect, Sense::click_and_drag());
            compare_paint(ui, rect, &response, &before, &after, &mut p.split, t);
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_messages();

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() && !self.running {
            self.add_paths(ctx, dropped);
        }
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());

        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(16, 10))
                    .fill(ctx.style().visuals.panel_fill),
            )
            .show(ctx, |ui| self.header(ui));

        egui::TopBottomPanel::bottom("actions")
            .frame(
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(16, 12))
                    .fill(ctx.style().visuals.panel_fill),
            )
            .show(ctx, |ui| self.action_bar(ui));

        egui::SidePanel::left("settings")
            .resizable(false)
            .exact_width(320.0)
            .frame(
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(16, 8))
                    .fill(ctx.style().visuals.panel_fill),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.settings_panel(ui));
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            let t = self.t();
            if !self.items.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!self.running, |ui| {
                        if ui.button(format!("➕  {}", t.add_files)).clicked() {
                            self.pick_files(ctx);
                        }
                        if ui.button(format!("📁  {}", t.add_folder)).clicked() {
                            self.pick_folder(ctx);
                        }
                        if ui.button(format!("🗑  {}", t.clear)).clicked() {
                            self.items.clear();
                            self.preview = None;
                        }
                    });
                    ui.label(
                        RichText::new(format!("{} {}", self.items.len(), t.files_count)).weak(),
                    );
                });
                ui.add_space(6.0);
            }

            if self.items.is_empty() {
                self.drop_zone(ui);
            } else if self.preview.is_some() {
                let list_height = (ui.available_height() * 0.32).max(90.0);
                self.file_list(ui, list_height);
                ui.separator();
                self.preview_view(ui);
            } else {
                let h = ui.available_height();
                self.file_list(ui, h);
            }

            if hovering_files {
                let rect = ui.max_rect();
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("drop-overlay"),
                ));
                painter.rect_filled(rect, 12, Color32::from_rgba_unmultiplied(20, 16, 40, 200));
                painter.rect_stroke(
                    rect.shrink(6.0),
                    12,
                    Stroke::new(3.0_f32, ACCENT),
                    StrokeKind::Inside,
                );
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    t.drop_here,
                    FontId::proportional(26.0),
                    Color32::WHITE,
                );
            }
        });
    }
}

// ---------------------------------------------------------------- helpers

/// Uses the system UI font on Windows: it looks native and covers more symbols.
fn setup_fonts(ctx: &egui::Context) {
    #[cfg(windows)]
    {
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        let path = Path::new(&windir).join("Fonts").join("segoeui.ttf");
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "segoe-ui".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "segoe-ui".to_owned());
            ctx.set_fonts(fonts);
        }
    }
    #[cfg(not(windows))]
    let _ = ctx;
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    setup_fonts(ctx);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        use egui::{FontFamily, TextStyle};
        style.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(22.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(14.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(12.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 7.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        style.spacing.slider_width = 150.0;
        let v = &mut style.visuals;
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        v.hyperlink_color = ACCENT_HOVER;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_HOVER);
        v.widgets.active.bg_fill = ACCENT;
        let radius = CornerRadius::same(4);
        v.widgets.inactive.corner_radius = radius;
        v.widgets.hovered.corner_radius = radius;
        v.widgets.active.corner_radius = radius;
        v.widgets.noninteractive.corner_radius = radius;
    });
}

/// A label above a slider that fills the panel width.
fn labeled_slider<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
) {
    ui.label(label);
    ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(80.0);
    ui.add(egui::Slider::new(value, range));
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(
        RichText::new(title.to_uppercase())
            .small()
            .strong()
            .color(ACCENT_HOVER),
    );
    ui.add_space(2.0);
}

fn status_line(ui: &mut egui::Ui, status: &Status, t: &Text) {
    match status {
        Status::Ready => {
            ui.label(RichText::new(t.ready).small().weak());
        }
        Status::Queued => {
            ui.label(RichText::new(t.queued).small().weak());
        }
        Status::Working { done, total } => {
            ui.horizontal(|ui| {
                ui.spinner();
                let text = if *total > 0 {
                    format!("{}  {done}/{total} {}", t.working, t.frames)
                } else {
                    t.working.to_string()
                };
                ui.label(RichText::new(text).small().color(ACCENT_HOVER));
            });
        }
        Status::Done(_) => {
            ui.label(RichText::new(format!("✔ {}", t.done)).small().color(OK));
        }
        Status::Skipped => {
            ui.label(RichText::new(t.skipped).small().weak());
        }
        Status::Failed(e) => {
            ui.label(
                RichText::new(format!("✖ {}: {e}", t.failed))
                    .small()
                    .color(ERR),
            );
        }
    }
}

fn compare_paint(
    ui: &egui::Ui,
    rect: Rect,
    response: &egui::Response,
    before: &TextureHandle,
    after: &TextureHandle,
    split: &mut f32,
    t: &Text,
) {
    if let Some(pos) = response.interact_pointer_pos() {
        *split = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let painter = ui.painter_at(ui.clip_rect().intersect(rect.expand(1.0)));
    let x = rect.left() + rect.width() * *split;
    let left = Rect::from_min_max(rect.min, pos2(x, rect.max.y));
    let right = Rect::from_min_max(pos2(x, rect.min.y), rect.max);
    painter.image(
        before.id(),
        left,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(*split, 1.0)),
        Color32::WHITE,
    );
    painter.image(
        after.id(),
        right,
        Rect::from_min_max(pos2(*split, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    painter.line_segment(
        [pos2(x, rect.top()), pos2(x, rect.bottom())],
        Stroke::new(2.0_f32, Color32::WHITE),
    );
    let handle = pos2(x, rect.center().y);
    painter.circle(handle, 14.0, ACCENT, Stroke::new(2.0_f32, Color32::WHITE));
    painter.text(
        handle,
        Align2::CENTER_CENTER,
        "◀▶",
        FontId::proportional(11.0),
        Color32::WHITE,
    );

    let label = |pos: Pos2, align: Align2, text: &str| {
        let galley =
            painter.layout_no_wrap(text.to_string(), FontId::proportional(13.0), Color32::WHITE);
        let r = align
            .anchor_size(pos, galley.size())
            .expand2(vec2(8.0, 4.0));
        painter.rect_filled(r, 6, Color32::from_black_alpha(160));
        painter.galley(r.min + vec2(8.0, 4.0), galley, Color32::WHITE);
    };
    let visible = ui.clip_rect().intersect(rect);
    label(
        visible.left_top() + vec2(14.0, 12.0),
        Align2::LEFT_TOP,
        t.before,
    );
    label(
        visible.right_top() + vec2(-14.0, 12.0),
        Align2::RIGHT_TOP,
        t.after,
    );
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn filter_name(f: Filter) -> &'static str {
    match f {
        Filter::Lanczos3 => "Lanczos3",
        Filter::CatmullRom => "Catmull-Rom",
        Filter::Mitchell => "Mitchell",
        Filter::Bilinear => "Bilinear",
    }
}

fn format_name(f: Option<ImageFormat>, t: &Text) -> &'static str {
    match f {
        None => t.same_format,
        Some(ImageFormat::Png) => "PNG",
        Some(ImageFormat::Jpeg) => "JPG",
        Some(ImageFormat::WebP) => "WebP",
        Some(ImageFormat::Gif) => "GIF",
        Some(_) => "?",
    }
}

/// Opens a folder in the system file manager.
fn open_path(path: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

/// Shows a file selected in the system file manager.
fn reveal(path: &Path) {
    #[cfg(windows)]
    {
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path);
        let _ = std::process::Command::new("explorer").arg(arg).spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(dir) = path.parent() {
        open_path(dir);
    }
}

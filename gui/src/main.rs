//! Pixelift desktop app.

// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod i18n;
mod worker;

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::viewport::ResizeDirection;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id, Label, Layout,
    Margin, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui,
    ViewportCommand, pos2, vec2,
};
use image::ImageFormat;
use pixelift::anim::GifOptions;
use pixelift::file::{Report, SaveOptions, find_images, format_of, output_beside};
use pixelift::{Filter, Kind, Mode, Options, Size};

use i18n::{Lang, Text};
use worker::{Batch, Job, Msg};

// Colours come from the icon: night-blue ink, cream and orange.
const TITLE_BAR: Color32 = Color32::from_rgb(20, 22, 31);
const SIDEBAR: Color32 = Color32::from_rgb(29, 32, 46);
const CANVAS: Color32 = Color32::from_rgb(23, 25, 35);
const RAISED: Color32 = Color32::from_rgb(38, 42, 59);
const RAISED_HOVER: Color32 = Color32::from_rgb(49, 54, 75);
const PRESSED: Color32 = Color32::from_rgb(58, 64, 88);
const LINE: Color32 = Color32::from_rgb(47, 52, 71);
const TEXT: Color32 = Color32::from_rgb(242, 236, 228);
const MUTED: Color32 = Color32::from_rgb(158, 163, 183);
const ACCENT: Color32 = Color32::from_rgb(238, 90, 50);
const ACCENT_HOVER: Color32 = Color32::from_rgb(255, 116, 76);
/// Text on the accent colour: dark ink reads better than white on orange.
const ON_ACCENT: Color32 = Color32::from_rgb(20, 22, 31);
const OK: Color32 = Color32::from_rgb(98, 198, 142);
const ERR: Color32 = Color32::from_rgb(242, 108, 108);
const CLOSE_HOVER: Color32 = Color32::from_rgb(196, 43, 28);

// Layout grid. Every column starts and ends on PAD.
const PAD: f32 = 20.0;
const TITLE_H: f32 = 44.0;
const FOOTER_H: f32 = 72.0;
const SIDEBAR_W: f32 = 300.0;
const PRIMARY_H: f32 = 40.0;
const THUMB: f32 = 56.0;
const RESIZE_MARGIN: f32 = 8.0;

const SEMIBOLD: &str = "semibold";
const SUFFIX: &str = "_pixelift";
const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");
const FULL_UV: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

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
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([900.0, 600.0])
            .with_decorations(false)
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
    /// Window edge under the pointer, if it is close enough to resize.
    resize: Option<ResizeDirection>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, initial: Vec<PathBuf>) -> Self {
        setup_style(&cc.egui_ctx);
        #[cfg(windows)]
        round_window_corners(cc);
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
            resize: None,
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

    // ------------------------------------------------------------ title bar

    /// The app's own title bar. Always in English, like the app name.
    fn title_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        let bar = ui.interact(rect, Id::new("title-bar"), Sense::click_and_drag());
        if bar.double_clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        } else if bar.drag_started_by(egui::PointerButton::Primary) && self.resize.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        let painter = ui.painter().clone();
        let logo = Rect::from_min_size(
            pos2(rect.left() + PAD, rect.center().y - 10.0),
            vec2(20.0, 20.0),
        );
        painter.image(self.logo.id(), logo, FULL_UV, Color32::WHITE);
        paint_text_optical(
            &painter,
            pos2(logo.right() + 8.0, logo.center().y),
            Align::Min,
            "Pixelift",
            semibold(14.0),
            TEXT,
        );

        // Window buttons sit flush with the right edge, like native ones.
        let mut x = rect.right();
        for button in [
            WindowButton::Close,
            WindowButton::Maximize,
            WindowButton::Minimize,
        ] {
            let r = Rect::from_min_max(pos2(x - 46.0, rect.top()), pos2(x, rect.bottom()));
            x -= 46.0;
            let response = window_button(ui, r, button, maximized);
            if response.clicked() && self.resize.is_none() {
                ctx.send_viewport_cmd(match button {
                    WindowButton::Close => ViewportCommand::Close,
                    WindowButton::Maximize => ViewportCommand::Maximized(!maximized),
                    WindowButton::Minimize => ViewportCommand::Minimized(true),
                });
            }
        }

        // Language switch: a two-segment control left of the window buttons.
        let segment = vec2(34.0, 24.0);
        let outer = Rect::from_min_max(
            pos2(
                x - 12.0 - 2.0 * segment.x - 4.0,
                rect.center().y - segment.y / 2.0 - 2.0,
            ),
            pos2(x - 12.0, rect.center().y + segment.y / 2.0 + 2.0),
        );
        painter.rect_filled(outer, 7, RAISED);
        for (i, (lang, label, name)) in [(Lang::En, "EN", "English"), (Lang::Tr, "TR", "Turkish")]
            .into_iter()
            .enumerate()
        {
            let r = Rect::from_min_size(outer.min + vec2(2.0 + i as f32 * segment.x, 2.0), segment);
            let response = ui
                .interact(r, Id::new(("language", label)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(name);
            let selected = self.lang == lang;
            if selected {
                painter.rect_filled(r, 5, ACCENT);
            } else if response.hovered() {
                painter.rect_filled(r, 5, RAISED_HOVER);
            }
            let color = if selected { ON_ACCENT } else { MUTED };
            paint_text_optical(
                &painter,
                r.center(),
                Align::Center,
                label,
                semibold(12.0),
                color,
            );
            if response.clicked() {
                self.lang = lang;
            }
        }
    }

    // -------------------------------------------------------------- sidebar

    fn sidebar(&mut self, ui: &mut Ui) {
        egui::TopBottomPanel::bottom("sidebar-footer")
            .exact_height(FOOTER_H)
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .inner_margin(Margin::symmetric(PAD as i8, 0)),
            )
            .show_inside(ui, |ui| self.primary_action(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(SIDEBAR))
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(Margin::same(PAD as i8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                self.settings_panel(ui);
                            });
                    });
            });
    }

    fn primary_action(&mut self, ui: &mut Ui) {
        let t = self.t();
        let ctx = ui.ctx().clone();
        ui.add_space((FOOTER_H - PRIMARY_H) / 2.0);
        let size = vec2(ui.available_width(), PRIMARY_H);
        if self.running {
            let cancelling = self.cancel.load(Ordering::Relaxed);
            let button =
                egui::Button::new(RichText::new(t.cancel).font(semibold(15.0))).corner_radius(8);
            if ui.add_enabled(!cancelling, button.min_size(size)).clicked() {
                self.cancel.store(true, Ordering::Relaxed);
            }
            return;
        }
        let count = self.items.iter().filter(|i| i.size.is_some()).count();
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let fill = if ui.rect_contains_pointer(rect) {
            ACCENT_HOVER
        } else {
            ACCENT
        };
        let label = RichText::new(format!("{}  ({count})", t.enhance))
            .font(semibold(15.0))
            .color(ON_ACCENT);
        let button = egui::Button::new(label).fill(fill).corner_radius(8);
        let clicked = ui
            .add_enabled_ui(count > 0, |ui| ui.put(rect, button).clicked())
            .inner;
        if clicked {
            self.start(&ctx);
        }
    }

    fn settings_panel(&mut self, ui: &mut Ui) {
        let t = self.t();
        let running = self.running;
        let s = &mut self.settings;
        ui.add_enabled_ui(!running, |ui| {
            heading(ui, t.size, true);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = (ui.available_width() - 18.0) / 4.0;
                for v in [1.0f32, 2.0, 3.0, 4.0] {
                    let selected = (s.scale - v).abs() < 1e-3;
                    let button = egui::Button::selectable(selected, format!("{v:.0}×"));
                    if ui.add_sized([w, 32.0], button).clicked() {
                        s.scale = v;
                    }
                }
            });
            field_row(ui, t.custom, |ui| {
                ui.add(
                    egui::DragValue::new(&mut s.scale)
                        .range(1.0..=8.0)
                        .fixed_decimals(2)
                        .suffix("×")
                        .speed(0.05),
                );
            });
            hint(ui, t.size_hint);

            heading(ui, t.content, false);
            let mut mode_changed = false;
            for (mode, name, help) in [
                (Mode::Auto, t.auto, t.auto_hint),
                (Mode::Photo, t.photo, t.photo_hint),
                (Mode::Art, t.art, t.art_hint),
                (Mode::Pixel, t.pixel, t.pixel_hint),
            ] {
                if ui.radio_value(&mut s.mode, mode, name).changed() {
                    mode_changed = true;
                }
                if s.mode == mode {
                    ui.indent(name, |ui| hint(ui, help));
                }
            }
            if mode_changed {
                s.apply_mode_defaults();
            }

            heading(ui, t.quality, false);
            let pixel = s.mode == Mode::Pixel;
            ui.add_enabled_ui(!pixel, |ui| {
                slider_field(ui, t.sharpen, &mut s.sharpen, 0.0..=2.0, 2, "", 0.01);
                slider_field(ui, t.denoise, &mut s.denoise, 0.0..=1.0, 2, "", 0.01);
            });
            if pixel {
                hint(ui, t.pixel_note);
            }
            ui.checkbox(&mut s.auto_levels, t.auto_contrast);

            heading(ui, t.output, false);
            ui.label(t.format);
            egui::ComboBox::from_id_salt("format")
                .width(ui.available_width())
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
            ui.add_space(4.0);
            ui.label(t.save_to);
            let mut in_folder = s.out_dir.is_some();
            ui.radio_value(&mut in_folder, false, t.save_beside);
            ui.radio_value(&mut in_folder, true, t.save_folder);
            if !in_folder {
                s.out_dir = None;
            } else if s.out_dir.is_none() {
                s.out_dir = rfd::FileDialog::new().pick_folder();
            }
            if let Some(dir) = s.out_dir.clone() {
                ui.indent("out-dir", |ui| {
                    ui.add(
                        Label::new(
                            RichText::new(dir.display().to_string())
                                .small()
                                .color(MUTED),
                        )
                        .truncate(),
                    )
                    .on_hover_text(dir.display().to_string());
                    if ui.button(t.choose_folder).clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        s.out_dir = Some(dir);
                    }
                });
            }
            ui.checkbox(&mut s.overwrite, t.overwrite);

            ui.add_space(14.0);
            egui::CollapsingHeader::new(RichText::new(t.advanced).font(semibold(14.0)))
                .id_salt("advanced")
                .default_open(false)
                .show_unindented(ui, |ui| {
                    ui.add_space(4.0);
                    ui.label(t.filter);
                    egui::ComboBox::from_id_salt("filter")
                        .width(ui.available_width())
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
                    slider_field(ui, t.antiring, &mut s.antiring, 0.0..=1.0, 2, "", 0.01);
                    slider_field(ui, t.deblock, &mut s.deblock, 0.0..=1.0, 2, "", 0.01);
                    slider_field(ui, t.gif_quality, &mut s.gif_quality, 1..=100, 0, "", 1.0);
                    slider_field(ui, t.jpeg_quality, &mut s.jpeg_quality, 1..=100, 0, "", 1.0);
                    ui.add_space(4.0);
                    if ui.button(t.reset).clicked() {
                        *s = Settings {
                            out_dir: s.out_dir.take(),
                            ..Settings::default()
                        };
                    }
                });
        });
    }

    // -------------------------------------------------------------- content

    fn status_bar(&mut self, ui: &mut Ui) {
        let t = self.t();
        let width = ui.available_width();
        if self.running {
            let total = self
                .items
                .iter()
                .filter(|i| i.status != Status::Ready)
                .count()
                .max(1);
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
            let mut fraction = finished as f32 / total as f32;
            let mut text = String::new();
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
                text = format!("{} {}", t.working_on, file_name(&item.path));
            }
            if self.cancel.load(Ordering::Relaxed) {
                text = t.cancelling.to_string();
            }
            ui.add_space((FOOTER_H - 34.0) / 2.0);
            ui.horizontal(|ui| {
                ui.add(Label::new(RichText::new(text).color(TEXT)).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("{finished} / {total}")).color(MUTED));
                });
            });
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(width)
                    .desired_height(6.0)
                    .corner_radius(3),
            );
            return;
        }

        let done = self
            .items
            .iter()
            .filter(|i| matches!(i.status, Status::Done(_)))
            .count();
        let failed = self
            .items
            .iter()
            .filter(|i| matches!(i.status, Status::Failed(_)) && i.size.is_some())
            .count();
        ui.allocate_ui_with_layout(
            vec2(width, FOOTER_H),
            Layout::left_to_right(Align::Center),
            |ui| {
                if done + failed > 0 {
                    let mut text = format!("{done} {}", t.summary);
                    if failed > 0 {
                        text.push_str(&format!(", {failed} {}", t.failed.to_lowercase()));
                    }
                    let color = if failed > 0 { ERR } else { OK };
                    status_dot(ui, color);
                    ui.label(RichText::new(text).color(TEXT));
                } else {
                    // Nothing processed yet: say where the results will go.
                    let location = match &self.settings.out_dir {
                        Some(dir) => dir.display().to_string(),
                        None => t.save_beside.to_string(),
                    };
                    let text = format!("{}: {location}", t.save_to);
                    ui.add(Label::new(RichText::new(text).color(MUTED)).truncate());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(dir) = &self.last_output_dir
                        && done > 0
                        && ui.button(t.open_output).clicked()
                    {
                        open_path(dir);
                    }
                });
            },
        );
    }

    fn content(&mut self, ui: &mut Ui, hovering_files: bool) {
        let t = self.t();
        let area = ui.max_rect();
        if self.items.is_empty() {
            self.drop_zone(ui);
        } else {
            self.toolbar(ui);
            ui.add_space(4.0);
            if self.preview.is_some() {
                let list_height = (ui.available_height() * 0.34).max(THUMB + 24.0);
                self.file_list(ui, list_height);
                ui.add_space(8.0);
                self.preview_view(ui);
            } else {
                let h = ui.available_height();
                self.file_list(ui, h);
            }
        }

        if hovering_files {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                Id::new("drop-overlay"),
            ));
            painter.rect_filled(area, 12, TITLE_BAR.gamma_multiply(0.92));
            painter.extend(dashed_rounded_rect(
                area.shrink(2.0),
                12.0,
                Stroke::new(2.0_f32, ACCENT),
            ));
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                t.drop_here,
                semibold(22.0),
                TEXT,
            );
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let t = self.t();
        let ctx = ui.ctx().clone();
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_enabled_ui(!self.running, |ui| {
                    if ui.button(t.add_files).clicked() {
                        self.pick_files(&ctx);
                    }
                    if ui.button(t.add_folder).clicked() {
                        self.pick_folder(&ctx);
                    }
                    if ui.button(t.clear).clicked() {
                        self.items.clear();
                        self.preview = None;
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let text = format!("{} {}", self.items.len(), t.files_count);
                    ui.label(RichText::new(text).color(MUTED));
                });
            },
        );
    }

    fn file_list(&mut self, ui: &mut Ui, max_height: f32) {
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
                        .fill(RAISED)
                        .corner_radius(8)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                vec2(ui.available_width(), THUMB),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    if icon_button(ui, t.remove, !self.running).clicked() {
                                        remove = Some(item.id);
                                    }
                                    let finished =
                                        matches!(item.status, Status::Done(_) | Status::Skipped);
                                    if let Some(out) = item.output.as_ref().filter(|_| finished) {
                                        if ui.button(t.show_in_folder).clicked() {
                                            reveal(out);
                                        }
                                        if ui.button(t.compare).clicked() {
                                            compare = Some(item.id);
                                        }
                                    }
                                    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                                        thumbnail(ui, item.thumb.as_ref());
                                        ui.add_space(4.0);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.add_space(2.0);
                                            let name = RichText::new(file_name(&item.path))
                                                .font(semibold(14.0))
                                                .color(TEXT);
                                            ui.add(Label::new(name).truncate());
                                            let meta = RichText::new(self.describe(item))
                                                .small()
                                                .color(MUTED);
                                            ui.add(Label::new(meta).truncate());
                                            status_line(ui, &item.status, t);
                                        });
                                    });
                                },
                            );
                        });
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
                "{}×{} → {}×{}, {kind}",
                r.input_size.0, r.input_size.1, r.output_size.0, r.output_size.1
            );
            if let Some(n) = r.frames {
                text.push_str(&format!(", {n} {}", t.frames));
            }
            return text;
        }
        match pixelift::target_size(Size::Scale(self.settings.scale), w, h) {
            Ok((ow, oh)) => format!("{w}×{h} → {ow}×{oh}"),
            Err(_) => format!("{w}×{h}"),
        }
    }

    fn drop_zone(&mut self, ui: &mut Ui) {
        let t = self.t();
        let rect = ui.available_rect_before_wrap();
        let response = ui
            .allocate_rect(rect, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let hovered = response.hovered();
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            12,
            if hovered {
                RAISED.gamma_multiply(0.7)
            } else {
                Color32::TRANSPARENT
            },
        );
        let border = Stroke::new(1.5_f32, if hovered { ACCENT } else { LINE });
        painter.extend(dashed_rounded_rect(rect.shrink(1.0), 12.0, border));

        let top = rect.center().y - 84.0;
        let logo = Rect::from_center_size(pos2(rect.center().x, top + 32.0), vec2(64.0, 64.0));
        painter.image(self.logo.id(), logo, FULL_UV, Color32::WHITE);
        let x = rect.center().x;
        painter.text(
            pos2(x, top + 96.0),
            Align2::CENTER_CENTER,
            t.drop_title,
            semibold(20.0),
            TEXT,
        );
        painter.text(
            pos2(x, top + 126.0),
            Align2::CENTER_CENTER,
            t.drop_hint,
            FontId::proportional(14.0),
            MUTED,
        );
        painter.text(
            pos2(x, top + 156.0),
            Align2::CENTER_CENTER,
            "PNG, JPG, WebP, GIF, BMP, TIFF",
            FontId::proportional(12.0),
            MUTED,
        );
        if response.clicked() {
            let ctx = ui.ctx().clone();
            self.pick_files(&ctx);
        }
    }

    fn preview_view(&mut self, ui: &mut Ui) {
        let t = self.t();
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        let mut close = false;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(&p.name).font(semibold(14.0)).color(TEXT));
                ui.label(RichText::new(t.compare_hint).small().color(MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, t.close, true).clicked() {
                        close = true;
                    }
                    ui.add_space(4.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if ui
                        .add(egui::Button::selectable(p.actual_size, t.actual_size))
                        .clicked()
                    {
                        p.actual_size = true;
                    }
                    if ui
                        .add(egui::Button::selectable(!p.actual_size, t.fit))
                        .clicked()
                    {
                        p.actual_size = false;
                    }
                });
            },
        );
        if close {
            self.preview = None;
            return;
        }
        ui.add_space(4.0);

        let area = ui.available_rect_before_wrap();
        if let Some(error) = &p.error {
            ui.colored_label(ERR, error);
            return;
        }
        let Some((before, after, size)) = p.textures.clone() else {
            ui.centered_and_justified(|ui| ui.spinner().on_hover_text(t.loading));
            return;
        };
        ui.painter().rect_filled(area, 8, TITLE_BAR);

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
            let rect = Rect::from_center_size(area.center(), full * scale);
            let response = ui.allocate_rect(rect, Sense::click_and_drag());
            compare_paint(ui, rect, &response, &before, &after, &mut p.split, t);
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        CANVAS.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_messages();

        // Without the system frame, resizing from the window edges is ours.
        self.resize = resize_direction(ctx);
        if let Some(dir) = self.resize
            && ctx.input(|i| i.pointer.primary_pressed())
        {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }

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

        egui::TopBottomPanel::top("title-bar")
            .exact_height(TITLE_H)
            .frame(egui::Frame::new().fill(TITLE_BAR))
            .show(ctx, |ui| self.title_bar(ui));

        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(SIDEBAR_W)
            .frame(egui::Frame::new().fill(SIDEBAR))
            .show(ctx, |ui| self.sidebar(ui));

        egui::TopBottomPanel::bottom("status")
            .exact_height(FOOTER_H)
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .inner_margin(Margin::symmetric(PAD as i8, 0)),
            )
            .show(ctx, |ui| self.status_bar(ui));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(CANVAS)
                    .inner_margin(Margin::same(PAD as i8)),
            )
            .show(ctx, |ui| self.content(ui, hovering_files));

        if let Some(dir) = self.resize {
            ctx.set_cursor_icon(resize_cursor(dir));
        }
    }
}

// ---------------------------------------------------------------- window

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum WindowButton {
    Minimize,
    Maximize,
    Close,
}

fn window_button(ui: &mut Ui, rect: Rect, kind: WindowButton, maximized: bool) -> Response {
    let response = ui.interact(rect, Id::new(("window-button", kind)), Sense::click());
    let hovered = response.hovered();
    let fill = match kind {
        WindowButton::Close if hovered => CLOSE_HOVER,
        _ if response.is_pointer_button_down_on() => PRESSED,
        _ if hovered => RAISED,
        _ => Color32::TRANSPARENT,
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 0, fill);
    let color = if kind == WindowButton::Close && hovered {
        Color32::WHITE
    } else {
        TEXT
    };
    let stroke = Stroke::new(1.0_f32, color);
    let c = rect.center();
    match kind {
        WindowButton::Minimize => {
            painter.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], stroke);
        }
        WindowButton::Maximize if maximized => {
            let front = Rect::from_center_size(c + vec2(-1.5, 1.5), vec2(8.0, 8.0));
            painter.rect_stroke(front, 1, stroke, StrokeKind::Inside);
            painter.add(Shape::line(
                vec![
                    pos2(front.left() + 3.0, front.top() - 3.0),
                    pos2(front.right() + 3.0, front.top() - 3.0),
                    pos2(front.right() + 3.0, front.bottom() - 3.0),
                ],
                stroke,
            ));
        }
        WindowButton::Maximize => {
            let r = Rect::from_center_size(c, vec2(10.0, 10.0));
            painter.rect_stroke(r, 1, stroke, StrokeKind::Inside);
        }
        WindowButton::Close => {
            painter.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], stroke);
            painter.line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], stroke);
        }
    }
    let tooltip = match kind {
        WindowButton::Minimize => "Minimize",
        WindowButton::Maximize if maximized => "Restore",
        WindowButton::Maximize => "Maximize",
        WindowButton::Close => "Close",
    };
    response.on_hover_text(tooltip)
}

/// Paints one line of text so that its visible glyphs, not its line box, are
/// centred on `anchor.y`. Line boxes include room for descenders, which makes
/// text centred the usual way sit lower than an icon next to it.
fn paint_text_optical(
    painter: &egui::Painter,
    anchor: Pos2,
    align: Align,
    text: &str,
    font: FontId,
    color: Color32,
) {
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    let ink = galley.mesh_bounds;
    let x = match align {
        Align::Min => anchor.x - ink.left(),
        Align::Center => anchor.x - ink.center().x,
        Align::Max => anchor.x - ink.right(),
    };
    let pos = pos2(x, anchor.y - ink.center().y);
    painter.galley(pos, galley, color);
}

/// The window edge or corner under the pointer, when it is close enough to resize.
fn resize_direction(ctx: &egui::Context) -> Option<ResizeDirection> {
    let (pos, fixed) = ctx.input(|i| {
        let v = i.viewport();
        (
            i.pointer.hover_pos(),
            v.maximized.unwrap_or(false) || v.fullscreen.unwrap_or(false),
        )
    });
    if fixed {
        return None;
    }
    let pos = pos?;
    let r = ctx.viewport_rect();
    let left = pos.x <= r.left() + RESIZE_MARGIN;
    let right = pos.x >= r.right() - RESIZE_MARGIN;
    let top = pos.y <= r.top() + RESIZE_MARGIN;
    let bottom = pos.y >= r.bottom() - RESIZE_MARGIN;
    Some(match (top, bottom, left, right) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (true, _, _, true) => ResizeDirection::NorthEast,
        (_, true, true, _) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::North,
        (_, true, ..) => ResizeDirection::South,
        (.., true, _) => ResizeDirection::West,
        (.., true) => ResizeDirection::East,
        _ => return None,
    })
}

fn resize_cursor(dir: ResizeDirection) -> CursorIcon {
    match dir {
        ResizeDirection::North => CursorIcon::ResizeNorth,
        ResizeDirection::South => CursorIcon::ResizeSouth,
        ResizeDirection::East => CursorIcon::ResizeEast,
        ResizeDirection::West => CursorIcon::ResizeWest,
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

/// Asks Windows 11 for rounded corners and a border in the app's line
/// colour. Older Windows versions ignore both.
#[cfg(windows)]
fn round_window_corners(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            attribute: u32,
            value: *const std::ffi::c_void,
            size: u32,
        ) -> i32;
    }
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWCP_ROUND: u32 = 2;

    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(window) = handle.as_raw() else {
        return;
    };
    let hwnd = window.hwnd.get();
    let border = u32::from(LINE.r()) | (u32::from(LINE.g()) << 8) | (u32::from(LINE.b()) << 16);
    // SAFETY: `hwnd` is this app's live window and both values are u32s.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&DWMWCP_ROUND).cast(),
            4,
        );
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            std::ptr::from_ref(&border).cast(),
            4,
        );
    }
}

// ---------------------------------------------------------------- style

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

#[cfg(windows)]
fn load_system_font(fonts: &mut egui::FontDefinitions, name: &str, file: &str) -> bool {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    match std::fs::read(Path::new(&windir).join("Fonts").join(file)) {
        Ok(bytes) => {
            fonts
                .font_data
                .insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            true
        }
        Err(_) => false,
    }
}

/// Segoe UI on Windows for a native look; egui's built-in font elsewhere.
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // Only Windows adds system fonts to these lists.
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut regular = fonts.families[&FontFamily::Proportional].clone();
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut strong = regular.clone();
    #[cfg(windows)]
    {
        if load_system_font(&mut fonts, "segoe-ui", "segoeui.ttf") {
            regular.insert(0, "segoe-ui".to_owned());
            strong.insert(0, "segoe-ui".to_owned());
        }
        if load_system_font(&mut fonts, "segoe-ui-semibold", "seguisb.ttf") {
            strong.insert(0, "segoe-ui-semibold".to_owned());
        }
    }
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), strong);
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    setup_fonts(ctx);
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        use egui::TextStyle;
        style.text_styles = [
            (TextStyle::Heading, semibold(20.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();

        let s = &mut style.spacing;
        s.item_spacing = vec2(8.0, 8.0);
        s.button_padding = vec2(12.0, 6.0);
        s.interact_size.y = 20.0;
        s.icon_width = 16.0;
        s.icon_width_inner = 8.0;
        s.icon_spacing = 8.0;
        // Hints under radio buttons line up with the radio labels.
        s.indent = s.icon_width + s.icon_spacing;
        s.slider_rail_height = 4.0;

        let v = &mut style.visuals;
        v.panel_fill = CANVAS;
        v.window_fill = RAISED;
        v.window_stroke = Stroke::new(1.0_f32, LINE);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = TITLE_BAR;
        v.faint_bg_color = RAISED;
        v.weak_text_color = Some(MUTED);
        v.hyperlink_color = ACCENT_HOVER;
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0_f32, ON_ACCENT);
        v.slider_trailing_fill = true;
        v.indent_has_left_vline = false;

        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        v.widgets.noninteractive.corner_radius = CornerRadius::same(6);
        for (w, fill) in [
            (&mut v.widgets.inactive, RAISED),
            (&mut v.widgets.hovered, RAISED_HOVER),
            (&mut v.widgets.active, PRESSED),
            (&mut v.widgets.open, RAISED_HOVER),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1.5_f32, TEXT);
            w.corner_radius = CornerRadius::same(6);
            w.expansion = 0.0;
        }
    });
}

// ---------------------------------------------------------------- widgets

fn heading(ui: &mut Ui, title: &str, first: bool) {
    if !first {
        ui.add_space(14.0);
    }
    ui.label(RichText::new(title).font(semibold(14.0)).color(TEXT));
    ui.add_space(2.0);
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(MUTED));
}

/// A label on the left and a value on the right, both centred on one line.
fn field_row(ui: &mut Ui, label: &str, value: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 30.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), value);
        },
    );
}

/// Label and editable value on one line, a full-width slider below.
fn slider_field<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut N,
    range: RangeInclusive<N>,
    decimals: usize,
    suffix: &str,
    step: f64,
) {
    field_row(ui, label, |ui| {
        ui.add(
            egui::DragValue::new(value)
                .range(range.clone())
                .fixed_decimals(decimals)
                .suffix(suffix)
                .speed(step),
        );
    });
    ui.spacing_mut().slider_width = ui.available_width();
    ui.add(
        egui::Slider::new(value, range)
            .show_value(false)
            .step_by(step),
    );
}

fn status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

fn status_line(ui: &mut Ui, status: &Status, t: &Text) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (text, color) = match status {
            Status::Ready => (t.ready.to_string(), MUTED),
            Status::Queued => (t.queued.to_string(), MUTED),
            Status::Working { done, total } => {
                ui.add(egui::Spinner::new().size(11.0).color(ACCENT));
                let text = if *total > 0 {
                    format!("{} {done}/{total} {}", t.working, t.frames)
                } else {
                    t.working.to_string()
                };
                (text, ACCENT_HOVER)
            }
            Status::Done(_) => (t.done.to_string(), OK),
            Status::Skipped => (t.skipped.to_string(), MUTED),
            Status::Failed(e) => (format!("{}: {e}", t.failed), ERR),
        };
        if !matches!(status, Status::Working { .. }) {
            status_dot(ui, color);
        }
        ui.add(Label::new(RichText::new(text).small().color(color)).truncate());
    });
}

fn thumbnail(ui: &mut Ui, texture: Option<&TextureHandle>) {
    let (rect, _) = ui.allocate_exact_size(vec2(THUMB, THUMB), Sense::hover());
    ui.painter().rect_filled(rect, 6, CANVAS);
    if let Some(tex) = texture {
        let s = tex.size_vec2();
        let r = Rect::from_center_size(rect.center(), s * (THUMB / s.x).min(THUMB / s.y));
        egui::Image::new((tex.id(), r.size()))
            .corner_radius(6)
            .paint_at(ui, r);
    }
}

/// A small square button with a cross, used to remove and close.
fn icon_button(ui: &mut Ui, tooltip: &str, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(30.0, 30.0), sense);
    let fill = if !enabled {
        Color32::TRANSPARENT
    } else if response.is_pointer_button_down_on() {
        PRESSED
    } else if response.hovered() {
        RAISED_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let color = match (enabled, response.hovered()) {
        (false, _) => MUTED.gamma_multiply(0.4),
        (true, true) => TEXT,
        (true, false) => MUTED,
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 6, fill);
    let c = rect.center();
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment([c + vec2(-4.5, -4.5), c + vec2(4.5, 4.5)], stroke);
    painter.line_segment([c + vec2(-4.5, 4.5), c + vec2(4.5, -4.5)], stroke);
    response.on_hover_text(tooltip)
}

/// Dashed outline of a rounded rectangle.
fn dashed_rounded_rect(rect: Rect, radius: f32, stroke: Stroke) -> Vec<Shape> {
    let corners = [
        (pos2(rect.right() - radius, rect.top() + radius), -90.0f32),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (pos2(rect.left() + radius, rect.bottom() - radius), 90.0),
        (pos2(rect.left() + radius, rect.top() + radius), 180.0),
    ];
    let mut points: Vec<Pos2> = Vec::new();
    for (center, start) in corners {
        for i in 0..=8 {
            let a = (start + 90.0 * i as f32 / 8.0).to_radians();
            points.push(center + radius * vec2(a.cos(), a.sin()));
        }
    }
    points.push(points[0]);
    Shape::dashed_line(&points, stroke, 7.0, 5.0)
}

fn compare_paint(
    ui: &Ui,
    rect: Rect,
    response: &Response,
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
    let painter = ui.painter_at(ui.clip_rect().intersect(rect.expand(16.0)));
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
        Stroke::new(2.0_f32, TEXT),
    );
    let handle = pos2(x, rect.center().y);
    painter.circle(handle, 14.0, ACCENT, Stroke::new(2.0_f32, TEXT));
    for dir in [-1.0f32, 1.0] {
        let tip = handle + vec2(dir * 8.0, 0.0);
        let base = handle + vec2(dir * 3.0, 0.0);
        painter.add(Shape::convex_polygon(
            vec![tip, base + vec2(0.0, -4.0), base + vec2(0.0, 4.0)],
            ON_ACCENT,
            Stroke::NONE,
        ));
    }

    let label = |pos: Pos2, align: Align2, text: &str| {
        let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(12.0), TEXT);
        let r = align
            .anchor_size(pos, galley.size())
            .expand2(vec2(8.0, 4.0));
        painter.rect_filled(r, 6, TITLE_BAR.gamma_multiply(0.85));
        painter.galley(r.min + vec2(8.0, 4.0), galley, TEXT);
    };
    let visible = ui.clip_rect().intersect(rect);
    label(
        visible.left_top() + vec2(16.0, 14.0),
        Align2::LEFT_TOP,
        t.before,
    );
    label(
        visible.right_top() + vec2(-16.0, 14.0),
        Align2::RIGHT_TOP,
        t.after,
    );
}

// ---------------------------------------------------------------- helpers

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

//! Background work: thumbnails, previews and the processing queue. Results are
//! sent back to the UI thread over a channel.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::{ImageFormat, RgbaImage};
use pixelift::Options;
use pixelift::file::{Report, SaveOptions, format_of, process_file};

/// Largest texture side used for previews (GPU limits and memory).
const PREVIEW_MAX: u32 = 4096;
const THUMB_SIZE: u32 = 112;

pub enum Msg {
    Info {
        id: u64,
        size: Option<(u32, u32)>,
        thumb: Option<TextureHandle>,
    },
    Started {
        id: u64,
    },
    Frames {
        id: u64,
        done: usize,
        total: usize,
    },
    Finished {
        id: u64,
        result: Result<Report, String>,
    },
    Skipped {
        id: u64,
    },
    BatchDone,
    Preview {
        id: u64,
        before: TextureHandle,
        after: TextureHandle,
        size: (u32, u32),
    },
    PreviewFailed {
        id: u64,
        error: String,
    },
}

pub struct Job {
    pub id: u64,
    pub input: PathBuf,
    pub output: PathBuf,
    pub format: ImageFormat,
}

fn texture(ctx: &egui::Context, name: &str, img: &RgbaImage) -> TextureHandle {
    let size = [img.width() as usize, img.height() as usize];
    let color = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    ctx.load_texture(name, color, TextureOptions::LINEAR)
}

fn fit_within(img: RgbaImage, max: u32) -> RgbaImage {
    if img.width() <= max && img.height() <= max {
        return img;
    }
    let scale = max as f32 / img.width().max(img.height()) as f32;
    let w = ((img.width() as f32 * scale).round() as u32).max(1);
    let h = ((img.height() as f32 * scale).round() as u32).max(1);
    image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)
}

/// Reads size and a small thumbnail for each file.
pub fn load_info(ctx: egui::Context, files: Vec<(u64, PathBuf)>, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        for (id, path) in files {
            let msg = match pixelift::io::load(&path) {
                Ok(img) => {
                    let size = img.dimensions();
                    let thumb = texture(&ctx, "thumb", &fit_within(img, THUMB_SIZE));
                    Msg::Info {
                        id,
                        size: Some(size),
                        thumb: Some(thumb),
                    }
                }
                Err(_) => Msg::Info {
                    id,
                    size: None,
                    thumb: None,
                },
            };
            if tx.send(msg).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
}

/// Loads the original and the result for the before/after view.
pub fn load_preview(ctx: egui::Context, id: u64, input: PathBuf, output: PathBuf, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let load = || -> Result<Msg, String> {
            let before = pixelift::io::load(&input).map_err(|e| e.to_string())?;
            let after = pixelift::io::load(&output).map_err(|e| e.to_string())?;
            let size = after.dimensions();
            Ok(Msg::Preview {
                id,
                before: texture(&ctx, "before", &fit_within(before, PREVIEW_MAX)),
                after: texture(&ctx, "after", &fit_within(after, PREVIEW_MAX)),
                size,
            })
        };
        let msg = load().unwrap_or_else(|error| Msg::PreviewFailed { id, error });
        let _ = tx.send(msg);
        ctx.request_repaint();
    });
}

/// Settings that apply to the whole batch.
pub struct Batch {
    pub jobs: Vec<Job>,
    pub options: Options,
    /// Deblocking strength used for JPEG inputs.
    pub deblock: f32,
    pub save: SaveOptions,
    pub overwrite: bool,
}

pub fn run_batch(ctx: egui::Context, batch: Batch, cancel: Arc<AtomicBool>, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        for job in &batch.jobs {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let send = |msg: Msg| {
                let _ = tx.send(msg);
                ctx.request_repaint();
            };
            if job.output.exists() && !batch.overwrite {
                send(Msg::Skipped { id: job.id });
                continue;
            }
            send(Msg::Started { id: job.id });

            let mut options = batch.options.clone();
            options.deblock = Some(if format_of(&job.input) == Some(ImageFormat::Jpeg) {
                batch.deblock
            } else {
                0.0
            });
            let id = job.id;
            let progress = |done: usize, total: usize| {
                let _ = tx.send(Msg::Frames { id, done, total });
                ctx.request_repaint();
            };
            let same = matches!(
                (job.input.canonicalize(), job.output.canonicalize()),
                (Ok(a), Ok(b)) if a == b
            );
            let result = if same {
                Err("the output would replace the original".to_string())
            } else {
                process_file(
                    &job.input,
                    &job.output,
                    job.format,
                    &options,
                    batch.save,
                    &progress,
                )
                .map_err(|e| e.to_string())
            };
            send(Msg::Finished { id, result });
        }
        let _ = tx.send(Msg::BatchDone);
        ctx.request_repaint();
    });
}

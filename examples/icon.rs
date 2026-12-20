//! Draws the pixelift app icon.
//!
//! ```text
//! cargo run --release --example icon
//! ```
//!
//! Writes `assets/icon.png` (512 px) and `assets/icon.ico` (16–256 px). The
//! motif is a photo between two "enlarge" corner marks on a warm orange tile.
//! Small sizes drop the corner marks and show a bigger photo so it stays legible.

use std::fs::File;
use std::path::Path;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, Rgba, RgbaImage};

type Res<T> = Result<T, Box<dyn std::error::Error>>;
type Rgb = [f32; 3];

const BG_TOP: Rgb = [255.0, 136.0, 80.0];
const BG_BOTTOM: Rgb = [232.0, 78.0, 42.0];
const CREAM: Rgb = [255.0, 247.0, 238.0];
const SUN: Rgb = [246.0, 104.0, 56.0];
const FAR: Rgb = [77.0, 84.0, 115.0];
const NEAR: Rgb = [30.0, 34.0, 52.0];

/// Everything below is drawn on a 512×512 grid.
const CENTER: f32 = 256.0;

/// Signed distance to a rounded box centred at (cx, cy).
fn rounded_box(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (x - cx).abs() - hw + r;
    let qy = (y - cy).abs() - hh + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn in_triangle(x: f32, y: f32, t: [(f32, f32); 3]) -> bool {
    let edge = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
    let (d0, d1, d2) = (edge(t[0], t[1]), edge(t[1], t[2]), edge(t[2], t[0]));
    (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0)
}

/// Distance from a point to a line segment.
fn segment(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * vx + (y - a.1) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    (x - a.0 - t * vx).hypot(y - a.1 - t * vy)
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The picture inside the photo: sky, sun and two mountains.
fn scene(x: f32, y: f32) -> Rgb {
    if in_triangle(x, y, [(100.0, 372.0), (212.0, 226.0), (326.0, 372.0)]) {
        NEAR
    } else if in_triangle(x, y, [(222.0, 372.0), (302.0, 246.0), (392.0, 372.0)]) {
        FAR
    } else if (x - 322.0).hypot(y - 206.0) <= 22.0 {
        SUN
    } else {
        CREAM
    }
}

/// Colour at a point of the 512 grid, `None` outside the tile.
fn color_at(x: f32, y: f32, small: bool) -> Option<Rgb> {
    let (dx, dy) = ((x - CENTER) / 240.0, (y - CENTER) / 240.0);
    if dx.abs().powi(5) + dy.abs().powi(5) > 1.0 {
        return None;
    }
    let background = lerp(BG_TOP, BG_BOTTOM, ((y - 16.0) / 480.0).clamp(0.0, 1.0));

    let zoom = if small { 1.45 } else { 1.1 };
    let (x, y) = (CENTER + (x - CENTER) / zoom, CENTER + (y - CENTER) / zoom);
    if rounded_box(x, y, CENTER, CENTER, 120.0, 92.0, 24.0) <= 0.0 {
        return Some(scene(x, y));
    }
    if !small {
        let marks = [
            ((404.0, 136.0), (330.0, 136.0)),
            ((404.0, 136.0), (404.0, 210.0)),
            ((108.0, 376.0), (182.0, 376.0)),
            ((108.0, 376.0), (108.0, 302.0)),
        ];
        if marks.iter().any(|&(a, b)| segment(x, y, a, b) <= 13.0) {
            return Some(CREAM);
        }
    }
    Some(background)
}

fn render(size: u32) -> RgbaImage {
    const SAMPLES: u32 = 8;
    let small = size <= 24;
    let scale = 512.0 / size as f32;
    RgbaImage::from_fn(size, size, |px, py| {
        let mut acc = [0.0f32; 3];
        let mut hits = 0.0;
        for sy in 0..SAMPLES {
            for sx in 0..SAMPLES {
                let x = (px as f32 + (sx as f32 + 0.5) / SAMPLES as f32) * scale;
                let y = (py as f32 + (sy as f32 + 0.5) / SAMPLES as f32) * scale;
                if let Some(c) = color_at(x, y, small) {
                    for i in 0..3 {
                        acc[i] += c[i];
                    }
                    hits += 1.0;
                }
            }
        }
        if hits == 0.0 {
            return Rgba([0, 0, 0, 0]);
        }
        let alpha = hits / (SAMPLES * SAMPLES) as f32;
        Rgba([
            (acc[0] / hits).round() as u8,
            (acc[1] / hits).round() as u8,
            (acc[2] / hits).round() as u8,
            (alpha * 255.0).round() as u8,
        ])
    })
}

fn main() -> Res<()> {
    let dir = Path::new("assets");
    std::fs::create_dir_all(dir)?;
    render(512).save(dir.join("icon.png"))?;

    let images: Vec<RgbaImage> = [256, 128, 64, 48, 32, 24, 16].map(render).into();
    // Every size as a PNG too, to check how the small ones read.
    let preview = Path::new("target").join("icon-preview");
    std::fs::create_dir_all(&preview)?;
    for img in &images {
        img.save(preview.join(format!("icon_{}.png", img.width())))?;
    }
    let frames = images
        .iter()
        .map(|img| {
            IcoFrame::as_png(
                img.as_raw(),
                img.width(),
                img.height(),
                ExtendedColorType::Rgba8,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    IcoEncoder::new(File::create(dir.join("icon.ico"))?).encode_images(&frames)?;
    println!("icon written to {}", dir.display());
    Ok(())
}

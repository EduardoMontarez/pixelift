//! Draws the pixelift app icon.
//!
//! ```text
//! cargo run --release --example icon
//! ```
//!
//! Writes `assets/icon.png` (512 px) and `assets/icon.ico` (16–256 px). The
//! motif is a picture whose left half is blocky pixels and right half smooth.

use std::fs::File;
use std::path::Path;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, Rgba, RgbaImage};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Signed distance to a rounded box centred at (cx, cy).
fn rounded_box(u: f32, v: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (u - cx).abs() - hw + r;
    let qy = (v - cy).abs() - hh + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn in_triangle(u: f32, v: f32, t: [(f32, f32); 3]) -> bool {
    let edge = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (v - a.1) - (b.1 - a.1) * (u - a.0);
    let (d0, d1, d2) = (edge(t[0], t[1]), edge(t[1], t[2]), edge(t[2], t[0]));
    (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0)
}

/// The white "photo" glyph: frame, sun and two mountains.
fn glyph(u: f32, v: f32) -> bool {
    let outer = rounded_box(u, v, 0.5, 0.5, 0.31, 0.25, 0.07);
    let inner = rounded_box(u, v, 0.5, 0.5, 0.255, 0.195, 0.03);
    if outer <= 0.0 && inner > 0.0 {
        return true; // frame
    }
    if inner > 0.0 {
        return false;
    }
    let sun = (u - 0.62).hypot(v - 0.41) <= 0.062;
    let big = in_triangle(u, v, [(0.26, 0.70), (0.44, 0.44), (0.62, 0.70)]);
    let small = in_triangle(u, v, [(0.50, 0.70), (0.63, 0.53), (0.76, 0.70)]);
    sun || big || small
}

/// Four-pointed sparkle.
fn sparkle(u: f32, v: f32) -> bool {
    let (dx, dy) = (((u - 0.835) / 0.085).abs(), ((v - 0.175) / 0.085).abs());
    dx.sqrt() + dy.sqrt() <= 1.0
}

fn render(size: u32) -> RgbaImage {
    const SAMPLES: u32 = 6;
    const BLOCK: f32 = 1.0 / 20.0;
    let top_left = [124.0, 92.0, 245.0];
    let bottom_right = [38.0, 166.0, 242.0];
    RgbaImage::from_fn(size, size, |x, y| {
        let mut acc = [0.0f32; 4];
        for sy in 0..SAMPLES {
            for sx in 0..SAMPLES {
                let u = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / size as f32;
                let v = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / size as f32;
                if rounded_box(u, v, 0.5, 0.5, 0.48, 0.48, 0.22) > 0.0 {
                    continue;
                }
                // Left half: sample the glyph on a coarse grid so it looks pixelated.
                let white = if u < 0.5 {
                    let q = |c: f32| ((c / BLOCK).floor() + 0.5) * BLOCK;
                    glyph(q(u), q(v))
                } else {
                    glyph(u, v)
                } || sparkle(u, v);
                let c = if white {
                    [255.0, 255.0, 255.0]
                } else {
                    let t = ((u + v) * 0.5).clamp(0.0, 1.0);
                    [0, 1, 2].map(|i| top_left[i] + (bottom_right[i] - top_left[i]) * t)
                };
                acc[0] += c[0];
                acc[1] += c[1];
                acc[2] += c[2];
                acc[3] += 1.0;
            }
        }
        if acc[3] == 0.0 {
            return Rgba([0, 0, 0, 0]);
        }
        let n = acc[3];
        let alpha = n / (SAMPLES * SAMPLES) as f32;
        Rgba([
            (acc[0] / n).round() as u8,
            (acc[1] / n).round() as u8,
            (acc[2] / n).round() as u8,
            (alpha * 255.0).round() as u8,
        ])
    })
}

fn main() -> Res<()> {
    let dir = Path::new("assets");
    std::fs::create_dir_all(dir)?;
    render(512).save(dir.join("icon.png"))?;

    let images: Vec<RgbaImage> = [256, 128, 64, 48, 32, 24, 16].map(render).into();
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

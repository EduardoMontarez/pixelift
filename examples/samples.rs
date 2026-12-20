//! Generates the before/after images shown in the README.
//!
//! ```text
//! cargo run --release --example samples
//! ```
//!
//! Everything is drawn procedurally, so the samples carry no licensing baggage.

use std::fs::File;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};
use pixelift::anim::GifOptions;
use pixelift::{Options, Size};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> Res<()> {
    let dir = Path::new("docs");
    std::fs::create_dir_all(dir)?;
    pixel_art_demo(dir)?;
    photo_demo(dir)?;
    println!("samples written to {}", dir.display());
    Ok(())
}

// ---------------------------------------------------------------- pixel art

const SKY: [u8; 4] = [120, 190, 240, 255];
const GROUND: [u8; 4] = [70, 160, 80, 255];
const SHADOW: [u8; 4] = [45, 110, 55, 255];
const OUTLINE: [u8; 4] = [40, 20, 40, 255];
const BALL: [u8; 4] = [220, 50, 60, 255];
const SHADE: [u8; 4] = [160, 30, 50, 255];
const SHINE: [u8; 4] = [255, 240, 240, 255];

fn ball_frame(t: f32) -> RgbaImage {
    let (w, h) = (32u32, 32u32);
    let ground = 26.0;
    // Bounce: parabola, squashed when touching the ground.
    let height = 16.0 * (1.0 - (2.0 * t - 1.0).powi(2));
    let squash = if height < 1.5 { 1.25 } else { 1.0 };
    let (rx, ry) = (6.0 * squash, 6.0 / squash);
    let (cx, cy) = (16.0, ground - ry - height);
    let shadow_w = 7.0 - height * 0.25;

    RgbaImage::from_fn(w, h, |x, y| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let mut c = if py >= ground { GROUND } else { SKY };
        let sd = ((px - 16.0) / shadow_w).powi(2) + ((py - ground - 1.0) / 1.5).powi(2);
        if sd <= 1.0 {
            c = SHADOW;
        }
        let d = (((px - cx) / rx).powi(2) + ((py - cy) / ry).powi(2)).sqrt();
        if d <= 1.0 {
            let inner = d <= 1.0 - 1.2 / rx.min(ry);
            c = if !inner {
                OUTLINE
            } else if (px - cx + 2.5).powi(2) + (py - cy + 2.5).powi(2) < 3.0 {
                SHINE
            } else if (px - cx) + (py - cy) > rx * 0.6 {
                SHADE
            } else {
                BALL
            };
        }
        Rgba(c)
    })
}

fn write_gif(path: &Path, frames: &[RgbaImage], delay: u16) -> Res<()> {
    let (w, h) = frames[0].dimensions();
    let mut enc = gif::Encoder::new(File::create(path)?, w as u16, h as u16, &[])?;
    enc.set_repeat(gif::Repeat::Infinite)?;
    for f in frames {
        let mut px = f.as_raw().clone();
        let mut frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut px, 1);
        frame.delay = delay;
        enc.write_frame(&frame)?;
    }
    Ok(())
}

fn pixel_art_demo(dir: &Path) -> Res<()> {
    let frames: Vec<RgbaImage> = (0..14).map(|i| ball_frame(i as f32 / 14.0)).collect();
    let original = dir.join("ball.gif");
    write_gif(&original, &frames, 6)?;

    let nearest: Vec<RgbaImage> = frames
        .iter()
        .map(|f| imageops::resize(f, 192, 192, FilterType::Nearest))
        .collect();
    write_gif(&dir.join("ball_nearest.gif"), &nearest, 6)?;

    let options = Options {
        size: Size::Scale(6.0),
        ..Options::default()
    };
    let summary = pixelift::anim::enhance_gif(
        &original,
        &dir.join("ball_pixelift.gif"),
        &options,
        GifOptions::default(),
        &|_, _| {},
    )?;
    println!("ball.gif: detected {} mode", summary.kind);
    Ok(())
}

// -------------------------------------------------------------------- photo

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (s(fx), s(fy));
    let a = hash(xi, yi, seed);
    let b = hash(xi + 1, yi, seed);
    let c = hash(xi, yi + 1, seed);
    let d = hash(xi + 1, yi + 1, seed);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

fn fbm(x: f32, y: f32, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 0.5, 1.0, 0.0);
    for o in 0..octaves {
        sum += value_noise(x * freq, y * freq, seed + o) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// A sunset over layered mountains with a fence in the foreground.
fn landscape(w: u32, h: u32) -> RgbaImage {
    let (wf, hf) = (w as f32, h as f32);
    RgbaImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / wf, y as f32 / hf);
        let mut c = mix(
            [40.0, 60.0, 140.0],
            [250.0, 160.0, 90.0],
            (v / 0.55).powf(1.6),
        );
        // Sun with glow.
        let sd = ((u - 0.68) * wf / hf).hypot(v - 0.42);
        c = mix(c, [255.0, 220.0, 150.0], (0.25 - sd).max(0.0) * 2.5);
        if sd < 0.05 {
            c = [255.0, 245.0, 210.0];
        }
        // Clouds.
        let cloud = fbm(u * 6.0, v * 18.0, 7, 5);
        c = mix(
            c,
            [255.0, 200.0, 180.0],
            ((cloud - 0.55) * 3.0) * (1.0 - v / 0.5).max(0.0),
        );
        // Mountain layers, back to front.
        let layers = [
            (0.42, 0.10, 3.0, [120.0, 90.0, 130.0], 11),
            (0.52, 0.12, 5.0, [80.0, 60.0, 100.0], 23),
            (0.64, 0.10, 8.0, [40.0, 45.0, 60.0], 37),
        ];
        for (base, amp, freq, color, seed) in layers {
            let ridge = base - amp * fbm(u * freq, 0.5, seed, 6);
            if v > ridge {
                let tex = fbm(u * 60.0, v * 60.0, seed + 100, 4) - 0.5;
                c = mix(
                    color,
                    [color[0] * 0.6, color[1] * 0.6, color[2] * 0.7],
                    (v - ridge) * 4.0,
                );
                c = [c[0] + tex * 30.0, c[1] + tex * 30.0, c[2] + tex * 30.0];
            }
        }
        // Grass.
        if v > 0.78 {
            let blades = fbm(u * 220.0, v * 30.0, 99, 3);
            c = mix(
                [60.0, 110.0, 50.0],
                [20.0, 50.0, 25.0],
                blades + (v - 0.78) * 2.0,
            );
        }
        // Fence: hard vertical posts and two rails.
        let post = (u * 14.0).fract() < 0.06;
        let rail = (v > 0.74 && v < 0.755) || (v > 0.84 && v < 0.855);
        if v > 0.70 && v < 0.95 && post || v > 0.70 && rail {
            c = [235.0, 230.0, 220.0];
        }
        Rgba([
            c[0].clamp(0.0, 255.0) as u8,
            c[1].clamp(0.0, 255.0) as u8,
            c[2].clamp(0.0, 255.0) as u8,
            255,
        ])
    })
}

fn photo_demo(dir: &Path) -> Res<()> {
    let detailed = landscape(1280, 800);
    let small = imageops::resize(&detailed, 320, 200, FilterType::Triangle);

    // Save as a low quality JPEG to simulate a typical compressed web image.
    let small_path = dir.join("landscape_small.jpg");
    {
        let rgb = image::DynamicImage::ImageRgba8(small).to_rgb8();
        let mut file = File::create(&small_path)?;
        rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut file, 45))?;
    }
    let small = pixelift::io::load(&small_path)?;

    let (w, h) = (small.width() * 4, small.height() * 4);
    // What the CLI does for a JPEG input: photo mode plus deblocking.
    let options = Options {
        size: Size::Scale(4.0),
        deblock: Some(0.5),
        ..Options::default()
    };
    let enhanced = pixelift::process(&small, &options)?;
    let bilinear = imageops::resize(&small, w, h, FilterType::Triangle);
    let nearest = imageops::resize(&small, w, h, FilterType::Nearest);

    // Small crops so the README shows them at 100% zoom, side by side.
    for (name, x, y) in [("sun", 726, 190), ("fence", 600, 560)] {
        let crop = |img: &RgbaImage| imageops::crop_imm(img, x, y, 288, 200).to_image();
        crop(&nearest).save(dir.join(format!("{name}_nearest.png")))?;
        crop(&bilinear).save(dir.join(format!("{name}_bilinear.png")))?;
        crop(&enhanced).save(dir.join(format!("{name}_pixelift.png")))?;
    }
    Ok(())
}

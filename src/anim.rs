//! Animated GIF pipeline.
//!
//! Frames are decoded and composited exactly as a browser would show them
//! (honouring every disposal method), enhanced in parallel batches, re-quantized
//! with NeuQuant and written back with the original delays and loop count.
//! For fully opaque animations only the region that changed since the previous
//! frame is stored, which keeps the upscaled files small.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::num::NonZeroU64;
use std::path::Path;

use gif::{ColorOutput, DecodeOptions, DisposalMethod, MemoryLimit, Repeat};
use image::RgbaImage;
use rayon::prelude::*;

use crate::{Error, Kind, Options, Result, enhance, target_size};

/// GIF specific settings.
#[derive(Clone, Copy, Debug)]
pub struct GifOptions {
    /// Colour quantization quality 1..=100 (higher is slower and more accurate).
    pub quality: u8,
}

impl Default for GifOptions {
    fn default() -> Self {
        Self { quality: 80 }
    }
}

impl GifOptions {
    /// Maps quality to NeuQuant's sampling factor (1 = best, 30 = fastest).
    fn speed(self) -> i32 {
        let q = self.quality.clamp(1, 100) as i32;
        30 - (q - 1) * 29 / 99
    }
}

/// Facts about an input GIF gathered in a quick first pass.
#[derive(Clone, Debug)]
pub struct GifInfo {
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    pub repeat: Repeat,
    /// Whether any displayed frame contains transparent pixels.
    pub transparent: bool,
    /// The first frame as displayed.
    pub first_frame: RgbaImage,
}

/// Result of [`enhance_gif`].
#[derive(Clone, Debug)]
pub struct GifSummary {
    pub frames: usize,
    pub input_size: (u32, u32),
    pub output_size: (u32, u32),
    pub kind: Kind,
}

fn open(path: &Path) -> Result<gif::Decoder<BufReader<File>>> {
    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::RGBA);
    opts.set_memory_limit(MemoryLimit::Bytes(NonZeroU64::new(1 << 30).unwrap()));
    Ok(opts.read_info(BufReader::new(File::open(path)?))?)
}

/// Rebuilds full frames from GIF sub-images and disposal methods.
struct Compositor {
    width: usize,
    height: usize,
    canvas: Vec<u8>,
    saved: Option<Vec<u8>>,
    pending: Option<(DisposalMethod, Rect)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Compositor {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            canvas: vec![0; width * height * 4],
            saved: None,
            pending: None,
        }
    }

    /// Draws `frame` and returns the canvas as it should be displayed.
    fn push(&mut self, frame: &gif::Frame<'_>) -> RgbaImage {
        if let Some((dispose, r)) = self.pending.take() {
            match dispose {
                DisposalMethod::Background => {
                    for y in r.y..(r.y + r.h).min(self.height) {
                        let start = (y * self.width + r.x) * 4;
                        let end = (y * self.width + (r.x + r.w).min(self.width)) * 4;
                        self.canvas[start..end].fill(0);
                    }
                }
                DisposalMethod::Previous => {
                    if let Some(saved) = self.saved.take() {
                        self.canvas = saved;
                    }
                }
                DisposalMethod::Any | DisposalMethod::Keep => {}
            }
        }
        if frame.dispose == DisposalMethod::Previous {
            self.saved = Some(self.canvas.clone());
        }

        let (fx, fy) = (frame.left as usize, frame.top as usize);
        let (fw, fh) = (frame.width as usize, frame.height as usize);
        for row in 0..fh {
            let cy = fy + row;
            if cy >= self.height {
                break;
            }
            for col in 0..fw {
                let cx = fx + col;
                if cx >= self.width {
                    break;
                }
                let src = &frame.buffer[(row * fw + col) * 4..][..4];
                if src[3] != 0 {
                    let dst = (cy * self.width + cx) * 4;
                    self.canvas[dst..dst + 4].copy_from_slice(src);
                }
            }
        }
        self.pending = Some((
            frame.dispose,
            Rect {
                x: fx,
                y: fy,
                w: fw,
                h: fh,
            },
        ));
        RgbaImage::from_raw(self.width as u32, self.height as u32, self.canvas.clone())
            .expect("canvas length matches dimensions")
    }
}

/// Reads all frames once to count them and check for transparency.
pub fn probe(path: &Path) -> Result<GifInfo> {
    let mut decoder = open(path)?;
    let (width, height) = (decoder.width() as u32, decoder.height() as u32);
    let repeat = decoder.repeat();
    let mut comp = Compositor::new(width as usize, height as usize);
    let mut frames = 0;
    let mut transparent = false;
    let mut first_frame = None;
    while let Some(frame) = decoder.read_next_frame()? {
        let shown = comp.push(frame);
        transparent |= shown.as_raw().as_chunks::<4>().0.iter().any(|p| p[3] == 0);
        first_frame.get_or_insert(shown);
        frames += 1;
    }
    let first_frame = first_frame.ok_or_else(|| Error::invalid("GIF contains no frames"))?;
    Ok(GifInfo {
        width,
        height,
        frames,
        repeat,
        transparent,
        first_frame,
    })
}

/// Bounding box of pixels that differ between two equally sized images.
fn changed_rect(prev: &RgbaImage, next: &RgbaImage) -> Option<Rect> {
    let w = next.width() as usize;
    let (a, b) = (prev.as_raw(), next.as_raw());
    let row_bytes = w * 4;
    let mut rows = (0..next.height() as usize).filter(|&y| {
        a[y * row_bytes..(y + 1) * row_bytes] != b[y * row_bytes..(y + 1) * row_bytes]
    });
    let top = rows.next()?;
    let bottom = rows.next_back().unwrap_or(top);
    let (mut left, mut right) = (w, 0);
    for y in top..=bottom {
        let (ra, rb) = (&a[y * row_bytes..], &b[y * row_bytes..]);
        if let Some(x) = (0..w).find(|&x| ra[x * 4..x * 4 + 4] != rb[x * 4..x * 4 + 4]) {
            left = left.min(x);
            let x2 = (x..w)
                .rev()
                .find(|&x| ra[x * 4..x * 4 + 4] != rb[x * 4..x * 4 + 4])
                .unwrap_or(x);
            right = right.max(x2);
        }
    }
    Some(Rect {
        x: left,
        y: top,
        w: right - left + 1,
        h: bottom - top + 1,
    })
}

fn crop(img: &RgbaImage, r: Rect) -> Vec<u8> {
    let w = img.width() as usize;
    let raw = img.as_raw();
    let mut out = Vec::with_capacity(r.w * r.h * 4);
    for y in r.y..r.y + r.h {
        out.extend_from_slice(&raw[(y * w + r.x) * 4..(y * w + r.x + r.w) * 4]);
    }
    out
}

/// How many frames to keep in flight, bounded by memory use.
fn batch_size(w: u32, h: u32) -> usize {
    let budget = 12_000_000usize;
    let per_frame = (w as usize * h as usize).max(1);
    (budget / per_frame).clamp(1, rayon::current_num_threads().max(2))
}

/// Enhances every frame of the GIF at `input` and writes the result to `output`.
///
/// `progress(done, total)` is called after each written frame.
pub fn enhance_gif(
    input: &Path,
    output: &Path,
    options: &Options,
    gif_options: GifOptions,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<GifSummary> {
    let info = probe(input)?;
    let plan = options.plan_for(&info.first_frame);
    let (ow, oh) = target_size(options.size, info.width, info.height)?;
    let speed = gif_options.speed();
    let full = Rect {
        x: 0,
        y: 0,
        w: ow as usize,
        h: oh as usize,
    };

    let mut decoder = open(input)?;
    let mut comp = Compositor::new(info.width as usize, info.height as usize);
    let writer = BufWriter::new(File::create(output)?);
    let mut encoder = gif::Encoder::new(writer, ow as u16, oh as u16, &[])?;
    encoder.set_repeat(info.repeat)?;

    let batch = batch_size(ow, oh);
    let mut previous: Option<RgbaImage> = None;
    let mut done = 0;
    loop {
        let mut sources = Vec::with_capacity(batch);
        while sources.len() < batch {
            match decoder.read_next_frame()? {
                Some(frame) => {
                    let delay = frame.delay;
                    sources.push((comp.push(frame), delay));
                }
                None => break,
            }
        }
        if sources.is_empty() {
            break;
        }

        let processed: Vec<RgbaImage> = sources
            .par_iter()
            .map(|(img, _)| enhance(img, &plan, ow, oh))
            .collect();

        // Transparent animations are redrawn in full on a cleared canvas;
        // opaque ones only store what changed on top of the previous frame.
        let rects: Vec<Rect> = (0..processed.len())
            .map(|i| {
                if info.transparent {
                    return full;
                }
                let prev = if i == 0 {
                    previous.as_ref()
                } else {
                    Some(&processed[i - 1])
                };
                match prev {
                    None => full,
                    Some(p) => changed_rect(p, &processed[i]).unwrap_or(Rect {
                        x: 0,
                        y: 0,
                        w: 1,
                        h: 1,
                    }),
                }
            })
            .collect();

        let frames: Vec<gif::Frame<'static>> = processed
            .par_iter()
            .zip(rects.par_iter())
            .zip(sources.par_iter())
            .map(|((img, &r), (_, delay))| {
                let mut pixels = crop(img, r);
                for p in pixels.as_chunks_mut::<4>().0 {
                    p[3] = if p[3] < 128 { 0 } else { 255 };
                }
                let mut frame =
                    gif::Frame::from_rgba_speed(r.w as u16, r.h as u16, &mut pixels, speed);
                frame.left = r.x as u16;
                frame.top = r.y as u16;
                frame.delay = *delay;
                frame.dispose = if info.transparent {
                    DisposalMethod::Background
                } else {
                    DisposalMethod::Keep
                };
                frame
            })
            .collect();

        for frame in &frames {
            encoder.write_frame(frame)?;
            done += 1;
            progress(done, info.frames);
        }
        previous = processed.into_iter().last();
    }
    encoder.into_inner()?;

    Ok(GifSummary {
        frames: done,
        input_size: (info.width, info.height),
        output_size: (ow, oh),
        kind: plan.kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_maps_to_speed_range() {
        assert_eq!(GifOptions { quality: 100 }.speed(), 1);
        assert_eq!(GifOptions { quality: 1 }.speed(), 30);
        assert!((1..=30).contains(&GifOptions::default().speed()));
    }

    #[test]
    fn changed_rect_finds_bounding_box() {
        let a = RgbaImage::from_pixel(10, 8, image::Rgba([0, 0, 0, 255]));
        let mut b = a.clone();
        assert_eq!(changed_rect(&a, &b), None);
        b.put_pixel(2, 3, image::Rgba([1, 0, 0, 255]));
        b.put_pixel(6, 5, image::Rgba([1, 0, 0, 255]));
        assert_eq!(
            changed_rect(&a, &b),
            Some(Rect {
                x: 2,
                y: 3,
                w: 5,
                h: 3
            })
        );
    }
}

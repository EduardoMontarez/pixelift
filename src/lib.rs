//! # pixelift
//!
//! Upscale and enhance images and animated GIFs.
//!
//! ```no_run
//! use pixelift::{Options, Size};
//!
//! let img = pixelift::io::load("input.png")?;
//! let options = Options { size: Size::Scale(2.0), ..Options::default() };
//! let output = pixelift::process(&img, &options)?;
//! output.save("output.png")?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! The smooth pipeline (photos, artwork) is: optional auto levels, guided-filter
//! denoise at the source resolution, premultiplied Lanczos/bicubic resampling
//! with anti-ringing, then halo-limited luma sharpening. Pixel art is enlarged
//! with Scale2x/Scale3x so edges stay crisp and no new colours appear.

pub mod anim;
pub mod buffer;
pub mod deblock;
pub mod denoise;
mod error;
pub mod file;
mod filters;
pub mod io;
pub mod levels;
pub mod pixelart;
pub mod resample;
pub mod sharpen;

use image::RgbaImage;

use buffer::ImageF32;
pub use error::{Error, Result};
pub use resample::Filter;

/// Largest width or height pixelift will produce.
pub const MAX_DIMENSION: u32 = 65_535;
/// Largest number of output pixels pixelift will produce (400 megapixels).
pub const MAX_PIXELS: u64 = 400_000_000;

/// What kind of content to optimize for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// Detect pixel art automatically, otherwise treat as a photo.
    #[default]
    Auto,
    /// Photographs and general images.
    Photo,
    /// Drawings, anime, illustrations, screenshots: stronger cleanup and crisper edges.
    Art,
    /// Pixel art and sprites: Scale2x/Scale3x, no new colours.
    Pixel,
}

/// The concrete strategy chosen for an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Art,
    Pixel,
}

/// Default filter strengths for a [`Kind`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strengths {
    pub denoise: f32,
    pub sharpen: f32,
    pub antiring: f32,
}

impl Kind {
    /// The strengths used when the user does not set them.
    pub fn defaults(self) -> Strengths {
        let (denoise, sharpen, antiring) = match self {
            Kind::Photo => (0.15, 0.5, 0.5),
            Kind::Art => (0.45, 0.8, 0.85),
            Kind::Pixel => (0.0, 0.0, 0.0),
        };
        Strengths {
            denoise,
            sharpen,
            antiring,
        }
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Kind::Photo => "photo",
            Kind::Art => "art",
            Kind::Pixel => "pixel",
        })
    }
}

/// Requested output size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// Multiply both dimensions by a factor.
    Scale(f32),
    /// Set the width, keep the aspect ratio.
    Width(u32),
    /// Set the height, keep the aspect ratio.
    Height(u32),
    /// Largest size that fits inside the box, keeping the aspect ratio.
    Fit(u32, u32),
    /// Exactly this size (may distort).
    Exact(u32, u32),
}

/// User facing options. `None` values fall back to defaults for the chosen [`Kind`].
#[derive(Clone, Debug)]
pub struct Options {
    pub mode: Mode,
    pub size: Size,
    pub filter: Filter,
    /// Noise / artifact reduction, 0..=1.
    pub denoise: Option<f32>,
    /// Sharpening amount, 0..=3.
    pub sharpen: Option<f32>,
    /// Halo suppression when enlarging, 0..=1.
    pub antiring: Option<f32>,
    /// JPEG 8×8 block artifact removal, 0..=1 (off unless set; the CLI turns
    /// it on for JPEG inputs).
    pub deblock: Option<f32>,
    pub auto_levels: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::Auto,
            size: Size::Scale(2.0),
            filter: Filter::Lanczos3,
            denoise: None,
            sharpen: None,
            antiring: None,
            deblock: None,
            auto_levels: false,
        }
    }
}

/// Fully resolved processing parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub kind: Kind,
    pub filter: Filter,
    pub deblock: f32,
    pub denoise: f32,
    pub sharpen: f32,
    pub antiring: f32,
    pub auto_levels: bool,
}

impl Options {
    /// Resolves automatic choices using `sample` (the image, or the first frame
    /// of an animation).
    pub fn plan_for(&self, sample: &RgbaImage) -> Plan {
        let kind = match self.mode {
            Mode::Auto if pixelart::looks_like_pixel_art(sample) => Kind::Pixel,
            Mode::Auto | Mode::Photo => Kind::Photo,
            Mode::Art => Kind::Art,
            Mode::Pixel => Kind::Pixel,
        };
        let Strengths {
            denoise,
            sharpen,
            antiring,
        } = kind.defaults();
        Plan {
            kind,
            filter: self.filter,
            deblock: match kind {
                Kind::Pixel => 0.0,
                _ => self.deblock.unwrap_or(0.0).clamp(0.0, 1.0),
            },
            denoise: self.denoise.unwrap_or(denoise).clamp(0.0, 1.0),
            sharpen: self.sharpen.unwrap_or(sharpen).clamp(0.0, 3.0),
            antiring: self.antiring.unwrap_or(antiring).clamp(0.0, 1.0),
            auto_levels: self.auto_levels,
        }
    }
}

/// Computes the output dimensions for an input of `w × h`.
pub fn target_size(size: Size, w: u32, h: u32) -> Result<(u32, u32)> {
    if w == 0 || h == 0 {
        return Err(Error::invalid("image has no pixels"));
    }
    let (wf, hf) = (w as f64, h as f64);
    let (ow, oh) = match size {
        Size::Scale(s) => {
            if !(s.is_finite() && s > 0.0) {
                return Err(Error::invalid(format!("invalid scale factor {s}")));
            }
            let s = s as f64;
            (wf * s, hf * s)
        }
        Size::Width(tw) => (tw as f64, hf * tw as f64 / wf),
        Size::Height(th) => (wf * th as f64 / hf, th as f64),
        Size::Fit(tw, th) => {
            let s = (tw as f64 / wf).min(th as f64 / hf);
            (wf * s, hf * s)
        }
        Size::Exact(tw, th) => (tw as f64, th as f64),
    };
    let ow = ow.round().max(1.0);
    let oh = oh.round().max(1.0);
    if ow > MAX_DIMENSION as f64 || oh > MAX_DIMENSION as f64 || ow * oh > MAX_PIXELS as f64 {
        return Err(Error::invalid(format!(
            "output size {ow}x{oh} is too large (max {MAX_DIMENSION} px per side, {} MP total)",
            MAX_PIXELS / 1_000_000
        )));
    }
    Ok((ow as u32, oh as u32))
}

/// Enhances `img` and resizes it to `out_w × out_h` following `plan`.
pub fn enhance(img: &RgbaImage, plan: &Plan, out_w: u32, out_h: u32) -> RgbaImage {
    match plan.kind {
        Kind::Pixel => enhance_pixel(img, plan, out_w, out_h),
        Kind::Photo | Kind::Art => enhance_smooth(img, plan, out_w, out_h),
    }
}

/// Convenience: plan, size and enhance a single image in one call.
pub fn process(img: &RgbaImage, options: &Options) -> Result<RgbaImage> {
    let plan = options.plan_for(img);
    let (w, h) = target_size(options.size, img.width(), img.height())?;
    Ok(enhance(img, &plan, w, h))
}

fn enhance_smooth(img: &RgbaImage, plan: &Plan, out_w: u32, out_h: u32) -> RgbaImage {
    let mut work = ImageF32::from_rgba8(img);
    let transparent = work.has_transparency();

    if plan.deblock > 0.0 {
        deblock::deblock(&mut work, plan.deblock);
    }
    if plan.auto_levels {
        levels::auto_levels(&mut work);
    }
    if plan.denoise > 0.0 {
        if transparent {
            work.bleed_transparent();
        }
        denoise::denoise(&mut work, plan.denoise);
    }

    let mut work = resample::resize(
        &work,
        out_w as usize,
        out_h as usize,
        plan.filter,
        plan.antiring,
    );

    if plan.sharpen > 0.0 {
        if transparent {
            work.bleed_transparent();
        }
        let scale = (out_w as f32 / img.width() as f32).max(out_h as f32 / img.height() as f32);
        sharpen::sharpen(&mut work, plan.sharpen, sharpen::sigma_for_scale(scale));
    }
    work.to_rgba8()
}

fn enhance_pixel(img: &RgbaImage, plan: &Plan, out_w: u32, out_h: u32) -> RgbaImage {
    if plan.auto_levels {
        let mut work = ImageF32::from_rgba8(img);
        if levels::auto_levels(&mut work) {
            return pixelart::upscale(&work.to_rgba8(), out_w, out_h);
        }
    }
    pixelart::upscale(img, out_w, out_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_sizes() {
        assert_eq!(target_size(Size::Scale(2.0), 10, 5).unwrap(), (20, 10));
        assert_eq!(target_size(Size::Scale(1.5), 3, 3).unwrap(), (5, 5));
        assert_eq!(target_size(Size::Width(100), 50, 20).unwrap(), (100, 40));
        assert_eq!(target_size(Size::Height(10), 50, 20).unwrap(), (25, 10));
        assert_eq!(target_size(Size::Fit(100, 100), 50, 20).unwrap(), (100, 40));
        assert_eq!(target_size(Size::Exact(7, 9), 50, 20).unwrap(), (7, 9));
        assert!(target_size(Size::Scale(0.0), 10, 10).is_err());
        assert!(target_size(Size::Scale(10_000.0), 100, 100).is_err());
    }

    #[test]
    fn explicit_options_override_mode_defaults() {
        let img = RgbaImage::from_pixel(8, 8, image::Rgba([10, 20, 30, 255]));
        let options = Options {
            mode: Mode::Art,
            sharpen: Some(0.0),
            ..Options::default()
        };
        let plan = options.plan_for(&img);
        assert_eq!(plan.kind, Kind::Art);
        assert_eq!(plan.sharpen, 0.0);
        assert!(plan.denoise > 0.0);
    }

    #[test]
    fn processes_every_mode() {
        let img = RgbaImage::from_fn(24, 16, |x, y| {
            image::Rgba([
                (x * 10) as u8,
                (y * 15) as u8,
                128,
                if x < 3 { 0 } else { 255 },
            ])
        });
        for mode in [Mode::Auto, Mode::Photo, Mode::Art, Mode::Pixel] {
            let options = Options {
                mode,
                auto_levels: true,
                ..Options::default()
            };
            let out = process(&img, &options).unwrap();
            assert_eq!(out.dimensions(), (48, 32), "{mode:?}");
        }
    }
}

//! Halo-free luminance sharpening.
//!
//! A classic unsharp mask on luma only (so colours do not fringe) with two
//! safeguards: a soft threshold that leaves faint noise alone, and an overshoot
//! limiter that keeps the result within the local brightness range, which is
//! what prevents the bright/dark halos ordinary sharpening produces.

use rayon::prelude::*;

use crate::buffer::ImageF32;
use crate::filters::{gaussian_blur, local_extrema};

/// Detail smaller than this (in 0..1 luma units) is treated as noise.
const THRESHOLD: f32 = 0.006;
/// How far beyond the local min/max the result may go.
const OVERSHOOT: f32 = 0.02;

/// Sharpens `img` in place. `amount` 0.5 adds half of the extracted detail;
/// `sigma` is the radius of detail to enhance, in output pixels.
pub fn sharpen(img: &mut ImageF32, amount: f32, sigma: f32) {
    if amount <= 0.0 || img.data.is_empty() {
        return;
    }
    let (w, h) = (img.width, img.height);
    let luma = img.luma_plane();
    let blurred = gaussian_blur(&luma, w, h, sigma);
    let reach = (sigma.round() as usize).max(1);
    let (lo, hi) = local_extrema(&luma, w, h, reach);

    img.data.par_iter_mut().enumerate().for_each(|(k, p)| {
        let l = luma[k];
        let detail = l - blurred[k];
        let gate = ((detail.abs() - THRESHOLD) / THRESHOLD).clamp(0.0, 1.0);
        if gate == 0.0 {
            return;
        }
        let target = (l + amount * detail * gate).clamp(lo[k] - OVERSHOOT, hi[k] + OVERSHOOT);
        let delta = target - l;
        for c in &mut p[..3] {
            *c = (*c + delta).clamp(0.0, 1.0);
        }
    });
}

/// Detail radius appropriate for an image enlarged by `scale`.
pub fn sigma_for_scale(scale: f32) -> f32 {
    (0.5 * scale).clamp(0.7, 2.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp_edge() -> ImageF32 {
        let (w, h) = (32, 4);
        let mut img = ImageF32::new(w, h);
        for y in 0..h {
            for x in 0..w {
                // A soft (smoothstep) edge, like the ones upscaling produces.
                let t = ((x as f32 - 12.0) / 8.0).clamp(0.0, 1.0);
                let v = t * t * (3.0 - 2.0 * t) * 0.6 + 0.2;
                img.data[y * w + x] = [v, v, v, 1.0];
            }
        }
        img
    }

    #[test]
    fn steepens_edges_without_halos() {
        let mut img = ramp_edge();
        let before = img.clone();
        sharpen(&mut img, 1.5, 1.5);
        // Second row of the 32 pixel wide image.
        let row = |im: &ImageF32, x: usize| im.data[32 + x][0];
        // More contrast across the edge...
        assert!(row(&img, 19) - row(&img, 13) > row(&before, 19) - row(&before, 13) + 0.01);
        // ...but never far outside the original range.
        for p in &img.data {
            assert!(
                p[0] >= 0.2 - OVERSHOOT - 1e-4 && p[0] <= 0.8 + OVERSHOOT + 1e-4,
                "{p:?}"
            );
        }
    }

    #[test]
    fn flat_image_is_untouched() {
        let mut img = ImageF32 {
            width: 10,
            height: 10,
            data: vec![[0.3, 0.5, 0.7, 1.0]; 100],
        };
        sharpen(&mut img, 1.0, 1.0);
        assert!(img.data.iter().all(|p| *p == [0.3, 0.5, 0.7, 1.0]));
    }
}

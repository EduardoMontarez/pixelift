//! Automatic contrast stretch.

use rayon::prelude::*;

use crate::buffer::{ImageF32, luma};

const BINS: usize = 1024;
/// Fraction of darkest / brightest pixels allowed to clip.
const CLIP: f64 = 0.005;
/// Never stretch contrast by more than this factor.
const MAX_GAIN: f32 = 1.6;

/// Stretches the luma range so the darkest 0.5% become black and the brightest
/// 0.5% white. The same linear mapping is applied to R, G and B so hues stay put.
/// Returns `true` if the image was changed.
pub fn auto_levels(img: &mut ImageF32) -> bool {
    let mut hist = [0u64; BINS];
    let mut total = 0u64;
    for p in img.data.iter().filter(|p| p[3] > 0.5) {
        let bin = (luma(p).clamp(0.0, 1.0) * (BINS - 1) as f32).round() as usize;
        hist[bin] += 1;
        total += 1;
    }
    if total == 0 {
        return false;
    }
    let clip = (total as f64 * CLIP) as u64;

    let mut acc = 0;
    let mut lo_bin = 0;
    for (i, n) in hist.iter().enumerate() {
        acc += n;
        if acc > clip {
            lo_bin = i;
            break;
        }
    }
    acc = 0;
    let mut hi_bin = BINS - 1;
    for (i, n) in hist.iter().enumerate().rev() {
        acc += n;
        if acc > clip {
            hi_bin = i;
            break;
        }
    }

    let mut lo = lo_bin as f32 / (BINS - 1) as f32;
    let mut hi = hi_bin as f32 / (BINS - 1) as f32;
    if hi - lo < 0.1 || (lo < 0.004 && hi > 0.996) {
        // Nearly flat image (stretching would explode noise) or already full range.
        return false;
    }
    if 1.0 / (hi - lo) > MAX_GAIN {
        let mid = (lo + hi) * 0.5;
        let half = 0.5 / MAX_GAIN;
        lo = (mid - half).max(0.0);
        hi = (lo + 2.0 * half).min(1.0);
        lo = hi - 2.0 * half;
    }
    let gain = 1.0 / (hi - lo);
    img.data.par_iter_mut().for_each(|p| {
        for c in &mut p[..3] {
            *c = ((*c - lo) * gain).clamp(0.0, 1.0);
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretches_washed_out_image() {
        let mut img = ImageF32::new(100, 1);
        for (x, p) in img.data.iter_mut().enumerate() {
            let v = 0.15 + 0.7 * x as f32 / 99.0;
            *p = [v, v, v, 1.0];
        }
        assert!(auto_levels(&mut img));
        assert!(img.data[0][0] < 0.05);
        assert!(img.data[99][0] > 0.95);
    }

    #[test]
    fn leaves_full_range_image_alone() {
        let mut img = ImageF32::new(256, 1);
        for (x, p) in img.data.iter_mut().enumerate() {
            let v = x as f32 / 255.0;
            *p = [v, v, v, 1.0];
        }
        assert!(!auto_levels(&mut img));
    }
}

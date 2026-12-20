//! Separable high quality resampling with optional anti-ringing.

use std::f64::consts::PI;

use rayon::prelude::*;

use crate::buffer::ImageF32;

/// Interpolation kernel used for smooth (photo / art) resizing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    /// Sharpest result, slight ringing on hard edges (tamed by anti-ringing).
    #[default]
    Lanczos3,
    /// Sharp bicubic, a little softer than Lanczos.
    CatmullRom,
    /// Soft bicubic with almost no ringing.
    Mitchell,
    /// Plain linear interpolation.
    Bilinear,
}

impl Filter {
    fn support(self) -> f64 {
        match self {
            Filter::Lanczos3 => 3.0,
            Filter::CatmullRom | Filter::Mitchell => 2.0,
            Filter::Bilinear => 1.0,
        }
    }

    fn eval(self, x: f64) -> f64 {
        let x = x.abs();
        match self {
            Filter::Lanczos3 => {
                if x < 1e-9 {
                    1.0
                } else if x < 3.0 {
                    sinc(x) * sinc(x / 3.0)
                } else {
                    0.0
                }
            }
            Filter::CatmullRom => cubic(x, 0.0, 0.5),
            Filter::Mitchell => cubic(x, 1.0 / 3.0, 1.0 / 3.0),
            Filter::Bilinear => (1.0 - x).max(0.0),
        }
    }
}

fn sinc(x: f64) -> f64 {
    let px = PI * x;
    px.sin() / px
}

/// Mitchell–Netravali family of cubics.
fn cubic(x: f64, b: f64, c: f64) -> f64 {
    let (x2, x3) = (x * x, x * x * x);
    if x < 1.0 {
        ((12.0 - 9.0 * b - 6.0 * c) * x3 + (-18.0 + 12.0 * b + 6.0 * c) * x2 + (6.0 - 2.0 * b))
            / 6.0
    } else if x < 2.0 {
        ((-b - 6.0 * c) * x3
            + (6.0 * b + 30.0 * c) * x2
            + (-12.0 * b - 48.0 * c) * x
            + (8.0 * b + 24.0 * c))
            / 6.0
    } else {
        0.0
    }
}

/// Weights contributing to one output sample.
struct Taps {
    start: usize,
    weights: Vec<f32>,
    /// The two source samples closest to the output position (for anti-ringing).
    near: (usize, usize),
}

fn compute_taps(src: usize, dst: usize, filter: Filter) -> Vec<Taps> {
    let ratio = src as f64 / dst as f64;
    // When shrinking, widen the kernel so every source pixel contributes.
    let fscale = ratio.max(1.0);
    let support = filter.support() * fscale;
    (0..dst)
        .map(|i| {
            let center = (i as f64 + 0.5) * ratio;
            let lo = ((center - support).floor().max(0.0) as usize).min(src - 1);
            let hi = ((center + support).ceil() as usize).clamp(lo + 1, src);
            let mut weights: Vec<f32> = (lo..hi)
                .map(|j| filter.eval((j as f64 + 0.5 - center) / fscale) as f32)
                .collect();
            let sum: f32 = weights.iter().sum();
            let nearest = ((center - 0.5).round().max(0.0) as usize).min(src - 1);
            if sum.abs() > 1e-6 {
                weights.iter_mut().for_each(|w| *w /= sum);
            } else {
                weights.iter_mut().for_each(|w| *w = 0.0);
                weights[nearest - lo] = 1.0;
            }
            let n0 = ((center - 0.5).floor().max(0.0) as usize).min(src - 1);
            let n1 = (n0 + 1).min(src - 1);
            Taps {
                start: lo,
                weights,
                near: (n0, n1),
            }
        })
        .collect()
}

#[inline]
fn finish(acc: &mut [f32; 4], a: &[f32; 4], b: &[f32; 4], antiring: f32) {
    if antiring > 0.0 {
        for c in 0..4 {
            let lo = a[c].min(b[c]);
            let hi = a[c].max(b[c]);
            let clamped = acc[c].clamp(lo, hi);
            acc[c] += (clamped - acc[c]) * antiring;
        }
    }
    acc[3] = acc[3].clamp(0.0, 1.0);
    for c in 0..3 {
        // Premultiplied colour can never exceed alpha.
        acc[c] = acc[c].clamp(0.0, acc[3]);
    }
}

fn resample_h(src: &ImageF32, dst_w: usize, filter: Filter, antiring: f32) -> ImageF32 {
    let taps = compute_taps(src.width, dst_w, filter);
    let antiring = if dst_w > src.width { antiring } else { 0.0 };
    let mut out = ImageF32::new(dst_w, src.height);
    out.data
        .par_chunks_mut(dst_w)
        .zip(src.data.par_chunks(src.width))
        .for_each(|(orow, srow)| {
            for (o, t) in orow.iter_mut().zip(&taps) {
                let mut acc = [0.0f32; 4];
                for (p, &wgt) in srow[t.start..].iter().zip(&t.weights) {
                    for c in 0..4 {
                        acc[c] += p[c] * wgt;
                    }
                }
                finish(&mut acc, &srow[t.near.0], &srow[t.near.1], antiring);
                *o = acc;
            }
        });
    out
}

fn resample_v(src: &ImageF32, dst_h: usize, filter: Filter, antiring: f32) -> ImageF32 {
    let taps = compute_taps(src.height, dst_h, filter);
    let antiring = if dst_h > src.height { antiring } else { 0.0 };
    let w = src.width;
    let mut out = ImageF32::new(w, dst_h);
    out.data
        .par_chunks_mut(w)
        .zip(taps.par_iter())
        .for_each(|(orow, t)| {
            for (k, &wgt) in t.weights.iter().enumerate() {
                for (o, p) in orow.iter_mut().zip(src.row(t.start + k)) {
                    for c in 0..4 {
                        o[c] += p[c] * wgt;
                    }
                }
            }
            let (ra, rb) = (src.row(t.near.0), src.row(t.near.1));
            for ((o, a), b) in orow.iter_mut().zip(ra).zip(rb) {
                finish(o, a, b, antiring);
            }
        });
    out
}

/// Resizes a straight-alpha image to `w × h`.
///
/// Resampling happens on premultiplied colour so transparent pixels never
/// bleed into visible ones. `antiring` (0..=1) clamps overshoot of the
/// kernel's negative lobes against the nearest source pixels when enlarging.
pub fn resize(img: &ImageF32, w: usize, h: usize, filter: Filter, antiring: f32) -> ImageF32 {
    if img.width == w && img.height == h {
        return img.clone();
    }
    let antiring = antiring.clamp(0.0, 1.0);
    let mut work = img.clone();
    work.premultiply();
    if work.width != w {
        work = resample_h(&work, w, filter, antiring);
    }
    if work.height != h {
        work = resample_v(&work, h, filter, antiring);
    }
    work.unpremultiply();
    work
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, px: [f32; 4]) -> ImageF32 {
        ImageF32 {
            width: w,
            height: h,
            data: vec![px; w * h],
        }
    }

    #[test]
    fn weights_sum_to_one() {
        for filter in [
            Filter::Lanczos3,
            Filter::CatmullRom,
            Filter::Mitchell,
            Filter::Bilinear,
        ] {
            for (s, d) in [(10, 25), (25, 10), (1, 4), (7, 7), (3, 1)] {
                for t in compute_taps(s, d, filter) {
                    let sum: f32 = t.weights.iter().sum();
                    assert!((sum - 1.0).abs() < 1e-4, "{filter:?} {s}->{d}: {sum}");
                }
            }
        }
    }

    #[test]
    fn solid_colour_stays_solid() {
        let img = solid(9, 7, [0.2, 0.4, 0.6, 1.0]);
        for filter in [Filter::Lanczos3, Filter::Mitchell] {
            let out = resize(&img, 31, 20, filter, 0.5);
            assert_eq!((out.width, out.height), (31, 20));
            for p in &out.data {
                for (c, want) in p.iter().zip([0.2, 0.4, 0.6, 1.0]) {
                    assert!((c - want).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn transparent_pixels_do_not_darken_edges() {
        let mut img = solid(8, 8, [0.0, 0.0, 0.0, 0.0]);
        for y in 0..8 {
            for x in 0..4 {
                img.data[y * 8 + x] = [1.0, 1.0, 1.0, 1.0];
            }
        }
        let out = resize(&img, 32, 32, Filter::Lanczos3, 1.0);
        for p in &out.data {
            if p[3] > 0.05 {
                assert!(p[0] > 0.98, "edge colour darkened: {p:?}");
            }
        }
    }

    #[test]
    fn full_antiring_removes_overshoot() {
        // Mid-grey step so overshoot is not hidden by clamping to [0, 1].
        let mut img = solid(16, 1, [0.25, 0.25, 0.25, 1.0]);
        for p in &mut img.data[8..] {
            *p = [0.75, 0.75, 0.75, 1.0];
        }
        let range = |im: &ImageF32| {
            im.data
                .iter()
                .fold((1.0f32, 0.0f32), |(lo, hi), p| (lo.min(p[0]), hi.max(p[0])))
        };
        let (lo, hi) = range(&resize(&img, 64, 1, Filter::Lanczos3, 0.0));
        assert!(lo < 0.24 && hi > 0.76, "expected ringing, got {lo}..{hi}");
        let (lo, hi) = range(&resize(&img, 64, 1, Filter::Lanczos3, 1.0));
        assert!(lo >= 0.2499 && hi <= 0.7501, "ringing left: {lo}..{hi}");
    }
}

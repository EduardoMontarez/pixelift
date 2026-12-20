//! Low level single-channel filters on `f32` planes.

use rayon::prelude::*;

const BAND: usize = 64;

/// Mean filter with a `(2r+1)²` window. Windows are clipped at the borders and
/// normalized by the number of pixels actually covered. Runs in O(1) per pixel.
pub fn box_filter(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    debug_assert_eq!(src.len(), w * h);
    if r == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }

    // Horizontal pass: sliding window per row.
    let mut tmp = vec![0.0f32; w * h];
    tmp.par_chunks_mut(w)
        .zip(src.par_chunks(w))
        .for_each(|(out, row)| {
            let mut acc = 0.0f64;
            let mut hi = r.min(w - 1);
            for v in &row[..=hi] {
                acc += *v as f64;
            }
            let mut lo = 0usize;
            for (x, o) in out.iter_mut().enumerate() {
                let want_lo = x.saturating_sub(r);
                let want_hi = (x + r).min(w - 1);
                while hi < want_hi {
                    hi += 1;
                    acc += row[hi] as f64;
                }
                while lo < want_lo {
                    acc -= row[lo] as f64;
                    lo += 1;
                }
                *o = (acc / (hi - lo + 1) as f64) as f32;
            }
        });

    // Vertical pass: sliding window of rows, processed in independent bands.
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w * BAND)
        .enumerate()
        .for_each(|(band, oband)| {
            let y_start = band * BAND;
            let rows = oband.len() / w;
            let mut acc = vec![0.0f64; w];
            let mut lo = y_start.saturating_sub(r);
            let mut hi = (y_start + r).min(h - 1);
            for yy in lo..=hi {
                for (a, v) in acc.iter_mut().zip(&tmp[yy * w..(yy + 1) * w]) {
                    *a += *v as f64;
                }
            }
            for k in 0..rows {
                let y = y_start + k;
                let want_lo = y.saturating_sub(r);
                let want_hi = (y + r).min(h - 1);
                while hi < want_hi {
                    hi += 1;
                    for (a, v) in acc.iter_mut().zip(&tmp[hi * w..(hi + 1) * w]) {
                        *a += *v as f64;
                    }
                }
                while lo < want_lo {
                    for (a, v) in acc.iter_mut().zip(&tmp[lo * w..(lo + 1) * w]) {
                        *a -= *v as f64;
                    }
                    lo += 1;
                }
                let inv = 1.0 / (hi - lo + 1) as f64;
                for (o, a) in oband[k * w..(k + 1) * w].iter_mut().zip(&acc) {
                    *o = (*a * inv) as f32;
                }
            }
        });
    out
}

fn gaussian_kernel(sigma: f32) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil().max(1.0) as usize;
    let mut k: Vec<f32> = (0..=2 * radius)
        .map(|i| {
            let x = i as f32 - radius as f32;
            (-(x * x) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    k
}

/// Separable Gaussian blur with clamp-to-edge borders.
pub fn gaussian_blur(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    debug_assert_eq!(src.len(), w * h);
    if sigma <= 0.0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let kernel = gaussian_kernel(sigma);
    let radius = kernel.len() / 2;

    let mut tmp = vec![0.0f32; w * h];
    tmp.par_chunks_mut(w)
        .zip(src.par_chunks(w))
        .for_each(|(out, row)| {
            for (x, o) in out.iter_mut().enumerate() {
                let mut acc = 0.0;
                for (i, k) in kernel.iter().enumerate() {
                    let sx = (x + i).saturating_sub(radius).min(w - 1);
                    acc += row[sx] * k;
                }
                *o = acc;
            }
        });

    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, orow)| {
        for (i, k) in kernel.iter().enumerate() {
            let sy = (y + i).saturating_sub(radius).min(h - 1);
            for (o, v) in orow.iter_mut().zip(&tmp[sy * w..(sy + 1) * w]) {
                *o += v * k;
            }
        }
    });
    out
}

/// Per-pixel minimum and maximum over a `(2r+1)²` window (separable).
pub fn local_extrema(src: &[f32], w: usize, h: usize, r: usize) -> (Vec<f32>, Vec<f32>) {
    let pass_h = |src: &[f32]| -> (Vec<f32>, Vec<f32>) {
        let mut mn = vec![0.0f32; w * h];
        let mut mx = vec![0.0f32; w * h];
        mn.par_chunks_mut(w)
            .zip(mx.par_chunks_mut(w))
            .zip(src.par_chunks(w))
            .for_each(|((mn, mx), row)| {
                for x in 0..w {
                    let window = &row[x.saturating_sub(r)..=(x + r).min(w - 1)];
                    mn[x] = window.iter().copied().fold(f32::INFINITY, f32::min);
                    mx[x] = window.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                }
            });
        (mn, mx)
    };
    let pass_v = |src: &[f32], take_min: bool| -> Vec<f32> {
        let mut out = vec![0.0f32; w * h];
        out.par_chunks_mut(w).enumerate().for_each(|(y, orow)| {
            let y0 = y.saturating_sub(r);
            let y1 = (y + r).min(h - 1);
            orow.copy_from_slice(&src[y0 * w..(y0 + 1) * w]);
            for yy in y0 + 1..=y1 {
                for (o, v) in orow.iter_mut().zip(&src[yy * w..(yy + 1) * w]) {
                    *o = if take_min { o.min(*v) } else { o.max(*v) };
                }
            }
        });
        out
    };
    let (mn, mx) = pass_h(src);
    (pass_v(&mn, true), pass_v(&mx, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_box(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
        let mut out = vec![0.0; w * h];
        for y in 0..h {
            for x in 0..w {
                let (mut s, mut n) = (0.0, 0.0);
                for yy in y.saturating_sub(r)..=(y + r).min(h - 1) {
                    for xx in x.saturating_sub(r)..=(x + r).min(w - 1) {
                        s += src[yy * w + xx];
                        n += 1.0;
                    }
                }
                out[y * w + x] = s / n;
            }
        }
        out
    }

    #[test]
    fn box_filter_matches_naive() {
        let (w, h) = (37, 150);
        let src: Vec<f32> = (0..w * h)
            .map(|i| ((i * 7919) % 101) as f32 / 100.0)
            .collect();
        for r in [1, 2, 5] {
            let fast = box_filter(&src, w, h, r);
            let slow = naive_box(&src, w, h, r);
            for (a, b) in fast.iter().zip(&slow) {
                assert!((a - b).abs() < 1e-5, "r={r}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn gaussian_preserves_constant() {
        let src = vec![0.25f32; 20 * 10];
        for v in gaussian_blur(&src, 20, 10, 1.5) {
            assert!((v - 0.25).abs() < 1e-5);
        }
    }

    #[test]
    fn extrema_find_window_range() {
        let mut src = vec![0.5f32; 9 * 9];
        src[4 * 9 + 4] = 1.0;
        let (mn, mx) = local_extrema(&src, 9, 9, 1);
        assert_eq!(mx[3 * 9 + 3], 1.0);
        assert_eq!(mx[2 * 9 + 2], 0.5);
        assert_eq!(mn[4 * 9 + 4], 0.5);
    }
}

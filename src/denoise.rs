//! Edge-preserving noise and compression-artifact reduction.
//!
//! Uses the guided filter (He et al., 2010) in YCbCr space: luma is smoothed
//! gently with itself as the guide, chroma is smoothed more strongly using luma
//! as the guide so colour noise and JPEG chroma blotches disappear while colour
//! edges that coincide with brightness edges stay crisp. Cost is O(1) per pixel
//! regardless of radius.

use rayon::prelude::*;

use crate::buffer::ImageF32;
use crate::filters::box_filter;

fn guided_filter(guide: &[f32], src: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Vec<f32> {
    let mean_i = box_filter(guide, w, h, r);
    let mean_p = box_filter(src, w, h, r);
    let ip: Vec<f32> = guide.par_iter().zip(src).map(|(i, p)| i * p).collect();
    let ii: Vec<f32> = guide.par_iter().map(|i| i * i).collect();
    let mean_ip = box_filter(&ip, w, h, r);
    let mean_ii = box_filter(&ii, w, h, r);
    drop((ip, ii));

    let (a, b): (Vec<f32>, Vec<f32>) = (0..w * h)
        .into_par_iter()
        .map(|k| {
            let var = (mean_ii[k] - mean_i[k] * mean_i[k]).max(0.0);
            let cov = mean_ip[k] - mean_i[k] * mean_p[k];
            let a = cov / (var + eps);
            (a, mean_p[k] - a * mean_i[k])
        })
        .unzip();
    let mean_a = box_filter(&a, w, h, r);
    let mean_b = box_filter(&b, w, h, r);
    guide
        .par_iter()
        .zip(mean_a.par_iter().zip(&mean_b))
        .map(|(i, (a, b))| a * i + b)
        .collect()
}

/// Reduces noise with the given strength (0 = off, 1 = strong).
pub fn denoise(img: &mut ImageF32, strength: f32) {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.0 || img.data.is_empty() {
        return;
    }
    let (w, h) = (img.width, img.height);

    // BT.601 full range YCbCr on the sRGB encoded values.
    let mut y = Vec::with_capacity(w * h);
    let mut cb = Vec::with_capacity(w * h);
    let mut cr = Vec::with_capacity(w * h);
    for p in &img.data {
        let l = 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2];
        y.push(l);
        cb.push((p[2] - l) * 0.564);
        cr.push((p[0] - l) * 0.713);
    }

    let radius = 1 + (2.0 * s).ceil() as usize;
    let sigma = 0.008 + 0.06 * s;
    let eps_luma = sigma * sigma;
    let eps_chroma = eps_luma * 4.0;

    let y2 = guided_filter(&y, &y, w, h, radius, eps_luma);
    let cb2 = guided_filter(&y, &cb, w, h, radius + 1, eps_chroma);
    let cr2 = guided_filter(&y, &cr, w, h, radius + 1, eps_chroma);

    img.data.par_iter_mut().enumerate().for_each(|(k, p)| {
        let l = y2[k];
        let r = l + 1.402 * cr2[k];
        let b = l + 1.773 * cb2[k];
        let g = (l - 0.299 * r - 0.114 * b) / 0.587;
        p[0] = r.clamp(0.0, 1.0);
        p[1] = g.clamp(0.0, 1.0);
        p[2] = b.clamp(0.0, 1.0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noisy_edge() -> ImageF32 {
        let (w, h) = (40, 40);
        let mut img = ImageF32::new(w, h);
        let mut seed = 12345u32;
        for (i, p) in img.data.iter_mut().enumerate() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let noise = ((seed >> 16) % 1000) as f32 / 1000.0 * 0.08 - 0.04;
            let base = if i % w < w / 2 { 0.2 } else { 0.8 };
            *p = [base + noise, base + noise, base + noise, 1.0];
        }
        img
    }

    fn row_std(img: &ImageF32, x0: usize, x1: usize) -> f32 {
        let vals: Vec<f32> = (0..img.height)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| img.data[y * img.width + x][0])
            .collect();
        let mean = vals.iter().sum::<f32>() / vals.len() as f32;
        (vals.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / vals.len() as f32).sqrt()
    }

    #[test]
    fn removes_noise_but_keeps_edge() {
        let mut img = noisy_edge();
        let before = row_std(&img, 2, 15);
        denoise(&mut img, 0.6);
        let after = row_std(&img, 2, 15);
        assert!(after < before * 0.6, "noise {before} -> {after}");
        // The edge between the halves must remain sharp.
        let left = img.data[20 * 40 + 18][0];
        let right = img.data[20 * 40 + 21][0];
        assert!(right - left > 0.45, "edge blurred: {left} vs {right}");
    }
}

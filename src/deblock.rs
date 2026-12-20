//! JPEG block artifact reduction.
//!
//! JPEG compresses 8×8 blocks independently, so at low quality smooth areas
//! turn into visible tiles. Upscaling magnifies those tiles. This filter looks
//! at every block boundary and, where both sides are flat but there is a small
//! step between them, spreads that step into a gentle ramp. Real edges (large
//! steps or textured neighbourhoods) are left untouched.

use rayon::prelude::*;

use crate::buffer::{ImageF32, luma};

const BLOCK: usize = 8;

struct Params {
    /// Largest luma step across a boundary still considered an artifact.
    alpha: f32,
    /// Largest variation allowed inside each side of the boundary.
    beta: f32,
    /// How much of the step to redistribute (0..1).
    gain: f32,
}

/// Correction applied to p2, p1, p0, q0, q1, q2 as a fraction of the step.
/// Turns a hard step into a seven-segment ramp.
const RAMP: [f32; 6] = [
    1.0 / 8.0,
    2.0 / 8.0,
    3.0 / 8.0,
    -3.0 / 8.0,
    -2.0 / 8.0,
    -1.0 / 8.0,
];

fn filter_line(px: &mut [[f32; 4]], idx: [usize; 6], p: &Params) {
    let l: [f32; 6] = idx.map(|i| luma(&px[i]));
    let step = l[3] - l[2];
    if step.abs() < 1e-4 || step.abs() > p.alpha {
        return;
    }
    let flat = |a: f32, b: f32| (a - b).abs() <= p.beta;
    if !(flat(l[0], l[1]) && flat(l[1], l[2]) && flat(l[3], l[4]) && flat(l[4], l[5])) {
        return;
    }
    for c in 0..3 {
        let d = px[idx[3]][c] - px[idx[2]][c];
        if d.abs() > p.alpha * 1.5 {
            continue; // a real colour edge
        }
        for (k, &i) in idx.iter().enumerate() {
            px[i][c] = (px[i][c] + d * RAMP[k] * p.gain).clamp(0.0, 1.0);
        }
    }
}

/// Smooths 8×8 JPEG block boundaries with the given strength (0..=1).
pub fn deblock(img: &mut ImageF32, strength: f32) {
    let s = strength.clamp(0.0, 1.0);
    let (w, h) = (img.width, img.height);
    if s <= 0.0 || w < 2 * BLOCK || h < 2 * BLOCK {
        return;
    }
    let p = Params {
        alpha: 0.03 + 0.09 * s,
        beta: 0.008 + 0.022 * s,
        gain: 0.5 + 0.5 * s,
    };

    // Vertical boundaries: filter horizontally across columns x-1 | x.
    img.data.par_chunks_mut(w).for_each(|row| {
        for x in (BLOCK..w - 2).step_by(BLOCK) {
            filter_line(row, [x - 3, x - 2, x - 1, x, x + 1, x + 2], &p);
        }
    });

    // Horizontal boundaries: rows y-3..=y+2 around y = 8, 16, ...
    // Starting the chunks at row 5 puts each boundary's six rows in one chunk.
    let (_, rest) = img.data.split_at_mut(5 * w);
    rest.par_chunks_mut(BLOCK * w).for_each(|chunk| {
        let rows = chunk.len() / w;
        if rows < 6 {
            return;
        }
        for x in 0..w {
            filter_line(chunk, [0, 1, 2, 3, 4, 5].map(|r| r * w + x), &p);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A smooth gradient flattened into 8×8 tiles, like a heavily compressed JPEG.
    fn tiled_gradient(w: usize, h: usize) -> ImageF32 {
        let mut img = ImageF32::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let v = 0.3 + 0.2 * ((x / BLOCK) as f32 * BLOCK as f32 + 3.5) / w as f32;
                img.data[y * w + x] = [v, v, v, 1.0];
            }
        }
        img
    }

    #[test]
    fn softens_block_steps() {
        let mut img = tiled_gradient(64, 16);
        let step_before = img.data[16][0] - img.data[15][0];
        deblock(&mut img, 0.6);
        let step_after = img.data[16][0] - img.data[15][0];
        assert!(step_before > 0.0);
        assert!(
            step_after < step_before * 0.5,
            "{step_before} -> {step_after}"
        );
    }

    #[test]
    fn keeps_real_edges() {
        let mut img = ImageF32::new(32, 32);
        for (i, p) in img.data.iter_mut().enumerate() {
            let v = if i % 32 < 16 { 0.2 } else { 0.8 };
            *p = [v, v, v, 1.0];
        }
        let before = img.clone();
        deblock(&mut img, 1.0);
        assert_eq!(img.data, before.data);
    }
}

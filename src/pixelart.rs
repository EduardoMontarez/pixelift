//! Pixel art detection and edge-preserving integer scalers (Scale2x / Scale3x).

use std::collections::HashSet;

use image::RgbaImage;
use rayon::prelude::*;

fn to_u32(img: &RgbaImage) -> Vec<u32> {
    img.as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            // Hidden colours of transparent pixels must not make two
            // invisible pixels compare as different.
            if p[3] == 0 { 0 } else { u32::from_le_bytes(*p) }
        })
        .collect()
}

fn from_u32(w: usize, h: usize, px: &[u32]) -> RgbaImage {
    let raw = px.iter().flat_map(|v| v.to_le_bytes()).collect();
    RgbaImage::from_raw(w as u32, h as u32, raw).expect("buffer length matches dimensions")
}

/// Neighbourhood accessor with clamp-to-edge.
struct Grid<'a> {
    px: &'a [u32],
    w: usize,
    h: usize,
}

impl Grid<'_> {
    #[inline]
    fn at(&self, x: isize, y: isize) -> u32 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }
}

/// Scale2x (AdvMAME2x): doubles the size, rounding diagonal edges without
/// introducing any new colours.
fn scale2x(px: &[u32], w: usize, h: usize) -> Vec<u32> {
    let g = Grid { px, w, h };
    let ow = w * 2;
    let mut out = vec![0u32; ow * h * 2];
    out.par_chunks_mut(ow * 2)
        .enumerate()
        .for_each(|(y, rows)| {
            let (r0, r1) = rows.split_at_mut(ow);
            let y = y as isize;
            for x in 0..w {
                let xi = x as isize;
                let e = g.at(xi, y);
                let b = g.at(xi, y - 1);
                let d = g.at(xi - 1, y);
                let f = g.at(xi + 1, y);
                let hh = g.at(xi, y + 1);
                let (mut e0, mut e1, mut e2, mut e3) = (e, e, e, e);
                if b != hh && d != f {
                    if d == b {
                        e0 = d;
                    }
                    if b == f {
                        e1 = f;
                    }
                    if d == hh {
                        e2 = d;
                    }
                    if hh == f {
                        e3 = f;
                    }
                }
                r0[2 * x] = e0;
                r0[2 * x + 1] = e1;
                r1[2 * x] = e2;
                r1[2 * x + 1] = e3;
            }
        });
    out
}

/// Scale3x (AdvMAME3x): triples the size without introducing new colours.
fn scale3x(px: &[u32], w: usize, h: usize) -> Vec<u32> {
    let g = Grid { px, w, h };
    let ow = w * 3;
    let mut out = vec![0u32; ow * h * 3];
    out.par_chunks_mut(ow * 3)
        .enumerate()
        .for_each(|(y, rows)| {
            let (r0, rest) = rows.split_at_mut(ow);
            let (r1, r2) = rest.split_at_mut(ow);
            let y = y as isize;
            for x in 0..w {
                let xi = x as isize;
                let a = g.at(xi - 1, y - 1);
                let b = g.at(xi, y - 1);
                let c = g.at(xi + 1, y - 1);
                let d = g.at(xi - 1, y);
                let e = g.at(xi, y);
                let f = g.at(xi + 1, y);
                let gg = g.at(xi - 1, y + 1);
                let hh = g.at(xi, y + 1);
                let i = g.at(xi + 1, y + 1);
                let mut o = [e; 9];
                if b != hh && d != f {
                    o[0] = if d == b { d } else { e };
                    o[1] = if (d == b && e != c) || (b == f && e != a) {
                        b
                    } else {
                        e
                    };
                    o[2] = if b == f { f } else { e };
                    o[3] = if (d == b && e != gg) || (d == hh && e != a) {
                        d
                    } else {
                        e
                    };
                    o[5] = if (b == f && e != i) || (hh == f && e != c) {
                        f
                    } else {
                        e
                    };
                    o[6] = if d == hh { d } else { e };
                    o[7] = if (d == hh && e != i) || (hh == f && e != gg) {
                        hh
                    } else {
                        e
                    };
                    o[8] = if hh == f { f } else { e };
                }
                r0[3 * x..3 * x + 3].copy_from_slice(&o[0..3]);
                r1[3 * x..3 * x + 3].copy_from_slice(&o[3..6]);
                r2[3 * x..3 * x + 3].copy_from_slice(&o[6..9]);
            }
        });
    out
}

fn nearest(px: &[u32], w: usize, h: usize, ow: usize, oh: usize) -> Vec<u32> {
    let mut out = vec![0u32; ow * oh];
    out.par_chunks_mut(ow).enumerate().for_each(|(y, row)| {
        let sy = ((y as u64 * h as u64) / oh as u64) as usize;
        let src = &px[sy * w..(sy + 1) * w];
        for (x, o) in row.iter_mut().enumerate() {
            *o = src[((x as u64 * w as u64) / ow as u64) as usize];
        }
    });
    out
}

/// Splits `n` into the largest product of 2s and 3s not exceeding it.
fn integer_steps(n: u32) -> Vec<u32> {
    let mut best = (1u32, 0u32, 0u32);
    let mut p2 = 1u32;
    for a in 0..32 {
        if p2 > n {
            break;
        }
        let mut p = p2;
        for b in 0..32 {
            if p > n {
                break;
            }
            if p > best.0 {
                best = (p, a, b);
            }
            p = p.saturating_mul(3);
        }
        p2 = p2.saturating_mul(2);
    }
    let mut steps = vec![2; best.1 as usize];
    steps.extend(std::iter::repeat_n(3, best.2 as usize));
    steps
}

/// Detects images that were enlarged with nearest-neighbour, returning the
/// size of the uniform blocks (1 when the image is not blocky).
pub fn detect_block_size(img: &RgbaImage) -> u32 {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = to_u32(img);
    for k in (2..=16usize).rev() {
        if w % k != 0 || h % k != 0 || w / k < 4 || h / k < 4 {
            continue;
        }
        // Tolerate a tiny amount of noise (e.g. a stray cursor or watermark).
        let limit = w * h / 500;
        let mut mismatches = 0;
        let mut ok = true;
        'outer: for y in 0..h {
            let base = (y / k * k) * w;
            for x in 0..w {
                if px[y * w + x] != px[base + x / k * k] {
                    mismatches += 1;
                    if mismatches > limit {
                        ok = false;
                        break 'outer;
                    }
                }
            }
        }
        if ok {
            return k as u32;
        }
    }
    1
}

fn shrink_blocks(px: &[u32], w: usize, h: usize, k: usize) -> Vec<u32> {
    let (nw, nh) = (w / k, h / k);
    let mut out = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        for x in 0..nw {
            out.push(px[(y * k) * w + x * k]);
        }
    }
    out
}

/// Statistics used to tell pixel art from photographic content.
#[derive(Clone, Copy, Debug)]
pub struct Analysis {
    /// Number of distinct colours (capped at 4097).
    pub colors: usize,
    /// Fraction of neighbouring pixel pairs that are exactly equal.
    pub equal_ratio: f32,
    /// Fraction of neighbouring pairs that differ only slightly (gradients, noise).
    pub smooth_ratio: f32,
    /// Size of nearest-neighbour blocks, 1 if none.
    pub block: u32,
    /// Size of the image after undoing nearest-neighbour blocks.
    pub native_size: (u32, u32),
}

pub fn analyze(img: &RgbaImage) -> Analysis {
    let block = detect_block_size(img);
    let (mut w, mut h) = (img.width() as usize, img.height() as usize);
    let mut px = to_u32(img);
    if block > 1 {
        px = shrink_blocks(&px, w, h, block as usize);
        w /= block as usize;
        h /= block as usize;
    }

    let mut colors = HashSet::new();
    for &p in &px {
        colors.insert(p);
        if colors.len() > 4096 {
            break;
        }
    }

    let diff = |a: u32, b: u32| -> u32 {
        let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
        (0..4)
            .map(|i| a[i].abs_diff(b[i]) as u32)
            .max()
            .unwrap_or(0)
    };
    let (mut pairs, mut equal, mut smooth) = (0u64, 0u64, 0u64);
    let mut visit = |a: u32, b: u32| {
        pairs += 1;
        match diff(a, b) {
            0 => equal += 1,
            1..=12 => smooth += 1,
            _ => {}
        }
    };
    for y in 0..h {
        for x in 0..w {
            let p = px[y * w + x];
            if x + 1 < w {
                visit(p, px[y * w + x + 1]);
            }
            if y + 1 < h {
                visit(p, px[(y + 1) * w + x]);
            }
        }
    }
    let pairs = pairs.max(1) as f32;
    Analysis {
        colors: colors.len(),
        equal_ratio: equal as f32 / pairs,
        smooth_ratio: smooth as f32 / pairs,
        block,
        native_size: (w as u32, h as u32),
    }
}

/// Heuristic: few colours, large flat areas, hard edges and a small native size.
pub fn looks_like_pixel_art(img: &RgbaImage) -> bool {
    let a = analyze(img);
    let (nw, nh) = a.native_size;
    a.colors <= 256
        && a.smooth_ratio < 0.1
        && (a.block > 1 || (nw.max(nh) <= 1024 && a.equal_ratio >= 0.4))
}

/// Enlarges pixel art to exactly `ow × oh` using Scale2x/Scale3x steps
/// followed, if needed, by nearest-neighbour for the remaining fraction.
/// Images that were already enlarged with nearest-neighbour are first reduced
/// to their native resolution.
pub fn upscale(img: &RgbaImage, ow: u32, oh: u32) -> RgbaImage {
    let (mut w, mut h) = (img.width() as usize, img.height() as usize);
    let mut px = to_u32(img);
    let k = detect_block_size(img) as usize;
    if k > 1 && ow as usize >= w && oh as usize >= h {
        px = shrink_blocks(&px, w, h, k);
        w /= k;
        h /= k;
    }

    let factor = (ow as usize / w).min(oh as usize / h).max(1) as u32;
    for step in integer_steps(factor) {
        px = if step == 2 {
            scale2x(&px, w, h)
        } else {
            scale3x(&px, w, h)
        };
        w *= step as usize;
        h *= step as usize;
    }
    let (ow, oh) = (ow as usize, oh as usize);
    if (w, h) != (ow, oh) {
        px = nearest(&px, w, h, ow, oh);
    }
    from_u32(ow, oh, &px)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const BLACK: Rgba<u8> = Rgba([0, 0, 0, 255]);
    const WHITE: Rgba<u8> = Rgba([255, 255, 255, 255]);

    /// A diagonal staircase: the classic case Scale2x smooths.
    fn staircase(n: u32) -> RgbaImage {
        RgbaImage::from_fn(n, n, |x, y| if x > y { WHITE } else { BLACK })
    }

    #[test]
    fn steps_use_largest_power_product() {
        assert_eq!(integer_steps(1), Vec::<u32>::new());
        assert_eq!(integer_steps(2), vec![2]);
        assert_eq!(integer_steps(4), vec![2, 2]);
        assert_eq!(integer_steps(5), vec![2, 2]);
        assert_eq!(integer_steps(6), vec![2, 3]);
        assert_eq!(integer_steps(9), vec![3, 3]);
    }

    #[test]
    fn scale2x_keeps_palette_and_smooths_diagonal() {
        let img = staircase(8);
        let out = upscale(&img, 16, 16);
        assert_eq!(out.dimensions(), (16, 16));
        assert!(out.pixels().all(|p| *p == BLACK || *p == WHITE));
        // Nearest-neighbour would produce 2x2 steps; Scale2x fills the inner corner.
        let nn = image::imageops::resize(&img, 16, 16, image::imageops::FilterType::Nearest);
        assert_ne!(out, nn);
    }

    #[test]
    fn scale3x_and_fractional_sizes() {
        let img = staircase(6);
        assert_eq!(upscale(&img, 18, 18).dimensions(), (18, 18));
        assert_eq!(upscale(&img, 20, 15).dimensions(), (20, 15));
    }

    #[test]
    fn detects_nearest_neighbour_blocks() {
        let img = staircase(8);
        let big = image::imageops::resize(&img, 32, 32, image::imageops::FilterType::Nearest);
        assert_eq!(detect_block_size(&big), 4);
        assert_eq!(detect_block_size(&img), 1);
    }

    #[test]
    fn classifies_content() {
        let mut sprite = RgbaImage::from_pixel(32, 32, Rgba([0, 0, 0, 0]));
        for y in 8..24 {
            for x in 8..24 {
                sprite.put_pixel(
                    x,
                    y,
                    if (x + y) % 7 == 0 {
                        BLACK
                    } else {
                        Rgba([200, 40, 40, 255])
                    },
                );
            }
        }
        assert!(looks_like_pixel_art(&sprite));

        let photo = RgbaImage::from_fn(64, 64, |x, y| {
            let v = ((x * 3 + y * 2) % 256) as u8;
            Rgba([v, v.wrapping_add((x % 5) as u8), v / 2 + (y % 3) as u8, 255])
        });
        assert!(!looks_like_pixel_art(&photo));
    }
}

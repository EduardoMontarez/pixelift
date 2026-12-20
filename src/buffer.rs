//! Floating-point RGBA working buffer shared by the smooth (photo/art) pipeline.

use image::RgbaImage;
use rayon::prelude::*;

use crate::filters::box_filter;

/// An RGBA image with `f32` channels in `0.0..=1.0`.
///
/// Colour channels are sRGB encoded. Alpha is straight (not premultiplied)
/// unless a function explicitly says otherwise.
#[derive(Clone, Debug)]
pub struct ImageF32 {
    pub width: usize,
    pub height: usize,
    pub data: Vec<[f32; 4]>,
}

/// Rec. 709 luma of an sRGB encoded pixel.
#[inline]
pub fn luma(p: &[f32; 4]) -> f32 {
    0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

impl ImageF32 {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            data: vec![[0.0; 4]; width * height],
        }
    }

    pub fn from_rgba8(img: &RgbaImage) -> Self {
        const INV: f32 = 1.0 / 255.0;
        let data = img
            .as_raw()
            .par_chunks_exact(4)
            .map(|p| {
                [
                    p[0] as f32 * INV,
                    p[1] as f32 * INV,
                    p[2] as f32 * INV,
                    p[3] as f32 * INV,
                ]
            })
            .collect();
        Self {
            width: img.width() as usize,
            height: img.height() as usize,
            data,
        }
    }

    pub fn to_rgba8(&self) -> RgbaImage {
        let raw: Vec<u8> = self
            .data
            .par_iter()
            .flat_map_iter(|p| p.map(to_u8))
            .collect();
        RgbaImage::from_raw(self.width as u32, self.height as u32, raw)
            .expect("buffer length matches dimensions")
    }

    #[inline]
    pub fn row(&self, y: usize) -> &[[f32; 4]] {
        &self.data[y * self.width..(y + 1) * self.width]
    }

    /// True if any pixel is not fully opaque.
    pub fn has_transparency(&self) -> bool {
        self.data.par_iter().any(|p| p[3] < 0.999)
    }

    pub fn premultiply(&mut self) {
        self.data.par_iter_mut().for_each(|p| {
            p[0] *= p[3];
            p[1] *= p[3];
            p[2] *= p[3];
        });
    }

    pub fn unpremultiply(&mut self) {
        self.data.par_iter_mut().for_each(|p| {
            if p[3] > 1e-6 {
                let inv = 1.0 / p[3];
                p[0] = (p[0] * inv).min(1.0);
                p[1] = (p[1] * inv).min(1.0);
                p[2] = (p[2] * inv).min(1.0);
            } else {
                *p = [0.0; 4];
            }
        });
    }

    /// Luma plane of the image.
    pub fn luma_plane(&self) -> Vec<f32> {
        self.data.par_iter().map(luma).collect()
    }

    /// Gives fully transparent pixels the colour of nearby visible pixels.
    ///
    /// The colour of an invisible pixel is arbitrary (often black). Filters that
    /// look at neighbourhoods (denoise, sharpen) would otherwise drag that hidden
    /// colour into the visible edge and create dark or bright fringes.
    pub fn bleed_transparent(&mut self) {
        let (w, h) = (self.width, self.height);
        let mut pending: Vec<bool> = self.data.iter().map(|p| p[3] <= 0.0).collect();
        if !pending.iter().any(|&t| t) {
            return;
        }

        // Normalized convolution: blur(premultiplied colour) / blur(alpha).
        let plane = |c: usize| -> Vec<f32> {
            self.data
                .par_iter()
                .map(|p| if c == 3 { p[3] } else { p[c] * p[3] })
                .collect()
        };
        let planes: Vec<Vec<f32>> = (0..4).map(plane).collect();

        for radius in [2, 6, 18] {
            let blurred: Vec<Vec<f32>> =
                planes.iter().map(|p| box_filter(p, w, h, radius)).collect();
            let mut remaining = false;
            for (i, todo) in pending.iter_mut().enumerate() {
                if !*todo {
                    continue;
                }
                let a = blurred[3][i];
                if a > 1e-4 {
                    let px = &mut self.data[i];
                    px[0] = (blurred[0][i] / a).min(1.0);
                    px[1] = (blurred[1][i] / a).min(1.0);
                    px[2] = (blurred[2][i] / a).min(1.0);
                    *todo = false;
                } else {
                    remaining = true;
                }
            }
            if !remaining {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_is_lossless() {
        let img = RgbaImage::from_fn(7, 5, |x, y| {
            image::Rgba([x as u8 * 30, y as u8 * 50, 7, 200])
        });
        assert_eq!(ImageF32::from_rgba8(&img).to_rgba8(), img);
    }

    #[test]
    fn bleed_fills_hidden_colour_from_neighbours() {
        let mut img = ImageF32::new(8, 1);
        for (x, p) in img.data.iter_mut().enumerate() {
            *p = if x < 4 {
                [1.0, 0.0, 0.0, 1.0]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            };
        }
        img.bleed_transparent();
        let p = img.data[5];
        assert!(p[0] > 0.99 && p[3] == 0.0, "{p:?}");
    }
}

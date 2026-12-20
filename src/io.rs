//! Loading and saving still images.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbImage, RgbaImage};

use crate::Result;

/// File extensions pixelift can read.
pub const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "qoi", "tga", "ico", "pnm", "ppm",
    "pgm", "pbm", "pam",
];

/// Whether `path` has an extension pixelift can read.
pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Loads any supported image as 8-bit RGBA. For animations only the first frame is read.
pub fn load(path: impl AsRef<Path>) -> Result<RgbaImage> {
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(4 * 1024 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.to_rgba8())
}

/// Composites onto white for formats without an alpha channel.
fn flatten(img: &RgbaImage) -> RgbImage {
    RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y).0;
        let a = p[3] as u32;
        let mix = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
        image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])])
    })
}

/// Saves `img` as `format`. `jpeg_quality` (1..=100) is used for JPEG only.
pub fn save(
    img: &RgbaImage,
    path: impl AsRef<Path>,
    format: ImageFormat,
    jpeg_quality: u8,
) -> Result<()> {
    let path = path.as_ref();
    match format {
        ImageFormat::Jpeg => {
            let mut out = BufWriter::new(File::create(path)?);
            let encoder = JpegEncoder::new_with_quality(&mut out, jpeg_quality.clamp(1, 100));
            DynamicImage::ImageRgb8(flatten(img)).write_with_encoder(encoder)?;
        }
        ImageFormat::Pnm => {
            DynamicImage::ImageRgb8(flatten(img)).save_with_format(path, format)?;
        }
        _ => img.save_with_format(path, format)?,
    }
    Ok(())
}

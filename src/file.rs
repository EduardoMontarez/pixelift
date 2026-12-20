//! Processing whole files: choosing output names and formats, and running the
//! right pipeline for still images and animated GIFs. Shared by the CLI and
//! the desktop app.

use std::path::{Path, PathBuf};

use image::ImageFormat;

use crate::anim::{self, GifOptions};
use crate::{Kind, Options, Result, enhance, io, target_size};

/// Format implied by a file's extension.
pub fn format_of(path: &Path) -> Option<ImageFormat> {
    ImageFormat::from_path(path).ok()
}

pub fn is_gif(path: &Path) -> bool {
    format_of(path) == Some(ImageFormat::Gif)
}

/// Extension to use when saving `input` as `format`: the input's own
/// extension if the format is unchanged (keeps `.jpeg` as `.jpeg`).
pub fn extension_for(format: ImageFormat, input: &Path) -> String {
    let original = input.extension().and_then(|e| e.to_str()).unwrap_or("");
    if format_of(input) == Some(format) && !original.is_empty() {
        return original.to_string();
    }
    format
        .extensions_str()
        .first()
        .copied()
        .unwrap_or("png")
        .to_string()
}

/// `dir/photo.jpg` → `dir/photo_pixelift.jpg` (extension follows `format`).
pub fn output_beside(input: &Path, suffix: &str, format: ImageFormat) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    input.with_file_name(format!("{stem}{suffix}.{}", extension_for(format, input)))
}

/// Supported images in `dir`, sorted by path. Files whose name ends with
/// `skip_suffix` (earlier results) are left out.
pub fn find_images(
    dir: &Path,
    recursive: bool,
    skip_suffix: &str,
) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if recursive {
                found.extend(find_images(&path, recursive, skip_suffix)?);
            }
        } else if io::is_supported(&path) {
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if skip_suffix.is_empty() || !stem.ends_with(skip_suffix) {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// Encoder settings for saving results.
#[derive(Clone, Copy, Debug)]
pub struct SaveOptions {
    /// JPEG quality 1..=100.
    pub jpeg_quality: u8,
    pub gif: GifOptions,
}

impl Default for SaveOptions {
    fn default() -> Self {
        Self {
            jpeg_quality: 92,
            gif: GifOptions::default(),
        }
    }
}

/// What happened to one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub input_size: (u32, u32),
    pub output_size: (u32, u32),
    pub kind: Kind,
    /// Number of frames for animated output.
    pub frames: Option<usize>,
    /// A GIF was saved in a still format, so only its first frame was used.
    pub first_frame_only: bool,
}

/// Enhances `input` and writes it to `output` as `format`.
///
/// JPEG inputs get deblocking unless `options.deblock` is set explicitly.
/// `progress(done, total)` reports frames for animated GIFs.
pub fn process_file(
    input: &Path,
    output: &Path,
    format: ImageFormat,
    options: &Options,
    save: SaveOptions,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<Report> {
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }

    if is_gif(input) && format == ImageFormat::Gif {
        let summary = anim::enhance_gif(input, output, options, save.gif, progress)?;
        return Ok(Report {
            input_size: summary.input_size,
            output_size: summary.output_size,
            kind: summary.kind,
            frames: Some(summary.frames),
            first_frame_only: false,
        });
    }

    let img = io::load(input)?;
    let mut options = options.clone();
    if options.deblock.is_none() && format_of(input) == Some(ImageFormat::Jpeg) {
        options.deblock = Some(0.5);
    }
    let plan = options.plan_for(&img);
    let (w, h) = target_size(options.size, img.width(), img.height())?;
    let out = enhance(&img, &plan, w, h);
    io::save(&out, output, format, save.jpeg_quality)?;
    Ok(Report {
        input_size: img.dimensions(),
        output_size: (w, h),
        kind: plan.kind,
        frames: None,
        first_frame_only: is_gif(input),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_names() {
        let p = Path::new("dir/photo.jpeg");
        assert_eq!(
            output_beside(p, "_x", ImageFormat::Jpeg),
            Path::new("dir/photo_x.jpeg")
        );
        assert_eq!(
            output_beside(p, "_x", ImageFormat::Png),
            Path::new("dir/photo_x.png")
        );
    }
}

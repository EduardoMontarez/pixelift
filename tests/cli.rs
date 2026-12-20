//! End-to-end tests that run the compiled `pixelift` binary.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

use image::{Rgba, RgbaImage};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pixelift-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn pixelift(args: &[&str]) -> std::process::Output {
    let out = Command::new(env!("CARGO_BIN_EXE_pixelift"))
        .args(args)
        .output()
        .unwrap();
    if !out.status.success() {
        panic!(
            "pixelift {args:?} failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    out
}

fn path_str(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn photo_like(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let r = (x * 255 / w) as u8;
        let g = (y * 255 / h) as u8;
        let b = ((x * y) % 97) as u8 + 80;
        Rgba([r, g, b, 255])
    })
}

/// Writes a small 3 frame animation: a 4x4 block moving over a background.
fn write_test_gif(path: &Path, transparent: bool) {
    let (w, h) = (16u16, 12u16);
    let mut encoder = gif::Encoder::new(File::create(path).unwrap(), w, h, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for i in 0..3u16 {
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let inside = x >= 2 + i * 4 && x < 6 + i * 4 && (4..8).contains(&y);
                let px = match (inside, transparent) {
                    (true, _) => [220, 40, 40, 255],
                    (false, true) => [0, 0, 0, 0],
                    (false, false) => [20, 30, 90, 255],
                };
                pixels.extend_from_slice(&px);
            }
        }
        let mut frame = gif::Frame::from_rgba_speed(w, h, &mut pixels, 10);
        frame.delay = 7 + i;
        frame.dispose = gif::DisposalMethod::Background;
        encoder.write_frame(&frame).unwrap();
    }
}

/// Decodes a GIF into (width, height, delays, composited frames).
fn read_gif(path: &Path) -> (u32, u32, Vec<u16>, Vec<RgbaImage>) {
    let file = File::open(path).unwrap();
    let decoder = image::codecs::gif::GifDecoder::new(std::io::BufReader::new(file)).unwrap();
    use image::{AnimationDecoder, ImageDecoder};
    let (w, h) = decoder.dimensions();
    let frames = decoder.into_frames().collect_frames().unwrap();
    let delays = frames
        .iter()
        .map(|f| {
            let (num, den) = f.delay().numer_denom_ms();
            (num / den / 10) as u16
        })
        .collect();
    let images = frames.into_iter().map(|f| f.into_buffer()).collect();
    (w, h, delays, images)
}

#[test]
fn upscales_png_next_to_input() {
    let dir = temp_dir("png");
    let input = dir.join("photo.png");
    photo_like(40, 30).save(&input).unwrap();

    pixelift(&[path_str(&input), "-q"]);
    let out = image::open(dir.join("photo_pixelift.png")).unwrap();
    assert_eq!((out.width(), out.height()), (80, 60));
}

#[test]
fn explicit_output_file_and_format_conversion() {
    let dir = temp_dir("convert");
    let input = dir.join("photo.png");
    photo_like(50, 20).save(&input).unwrap();
    let output = dir.join("result.jpg");

    pixelift(&[path_str(&input), "-o", path_str(&output), "-W", "200", "-q"]);
    let out = image::open(&output).unwrap();
    assert_eq!((out.width(), out.height()), (200, 80));
}

#[test]
fn processes_folder_into_output_dir() {
    let dir = temp_dir("folder");
    let src = dir.join("in");
    std::fs::create_dir_all(src.join("sub")).unwrap();
    photo_like(10, 10).save(src.join("a.png")).unwrap();
    photo_like(12, 8)
        .save(src.join("sub").join("b.bmp"))
        .unwrap();
    std::fs::write(src.join("notes.txt"), "not an image").unwrap();
    let out_dir = dir.join("out");

    pixelift(&[
        path_str(&src),
        "-r",
        "-o",
        path_str(&out_dir),
        "-s",
        "3",
        "-f",
        "png",
        "-q",
    ]);
    assert_eq!(image::open(out_dir.join("a.png")).unwrap().width(), 30);
    assert_eq!(
        image::open(out_dir.join("sub").join("b.png"))
            .unwrap()
            .width(),
        36
    );
}

#[test]
fn existing_outputs_are_skipped_unless_overwrite() {
    let dir = temp_dir("skip");
    let input = dir.join("img.png");
    photo_like(8, 8).save(&input).unwrap();
    let output = dir.join("img_pixelift.png");
    std::fs::write(&output, b"placeholder").unwrap();

    pixelift(&[path_str(&input), "-q"]);
    assert_eq!(std::fs::read(&output).unwrap(), b"placeholder");

    pixelift(&[path_str(&input), "-q", "-y"]);
    assert_eq!(image::open(&output).unwrap().width(), 16);
}

#[test]
fn animated_gif_keeps_frames_and_timing() {
    let dir = temp_dir("gif");
    let input = dir.join("anim.gif");
    write_test_gif(&input, false);

    pixelift(&[path_str(&input), "-s", "4", "-q"]);
    let (w, h, delays, frames) = read_gif(&dir.join("anim_pixelift.gif"));
    assert_eq!((w, h), (64, 48));
    assert_eq!(delays, vec![7, 8, 9]);
    // The block must have moved: frames differ, and pixel mode keeps colours exact.
    assert_ne!(frames[0], frames[2]);
    assert_eq!(frames[2].get_pixel(60, 20).0, [20, 30, 90, 255]);
    assert_eq!(frames[2].get_pixel(48, 20).0, [220, 40, 40, 255]);
}

#[test]
fn transparent_gif_stays_transparent() {
    let dir = temp_dir("gif-alpha");
    let input = dir.join("sprite.gif");
    write_test_gif(&input, true);

    pixelift(&[path_str(&input), "-s", "2", "-m", "photo", "-q"]);
    let (_, _, _, frames) = read_gif(&dir.join("sprite_pixelift.gif"));
    assert_eq!(frames.len(), 3);
    for frame in &frames {
        assert_eq!(
            frame.get_pixel(0, 0).0[3],
            0,
            "background should be transparent"
        );
    }
    // Frame 0's block must be cleared again in frame 2.
    assert_eq!(frames[2].get_pixel(8, 12).0[3], 0);
    assert_eq!(frames[0].get_pixel(8, 12).0[3], 255);
}

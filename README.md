# <img src="assets/icon.png" width="40" alt=""> pixelift

[![CI](https://github.com/EduardoMontarez/pixelift/actions/workflows/ci.yml/badge.svg)](https://github.com/EduardoMontarez/pixelift/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**English** · [Türkçe](README.tr.md)

A fast desktop app and command-line tool (and Rust library) that **upscales and enhances images and
animated GIFs**. No AI model downloads, no GPU, no Python: just two small programs.

![The pixelift desktop app](docs/app.png)

- **Photos and artwork**: Lanczos / bicubic upscaling with anti-ringing, edge-preserving denoise,
  JPEG block removal and halo-free sharpening.
- **Pixel art**: detected automatically and enlarged with Scale2x / Scale3x, so edges stay crisp and
  no new colours appear. Pixel art that was already blown up with nearest-neighbour is reduced to
  its native resolution first.
- **Animated GIFs**: every frame is processed. Timing, looping and transparency are kept, and
  disposal methods are handled correctly.
- **Batch processing**: point it at folders (optionally recursive), and it keeps the folder structure.
- **Fast**: multithreaded. A 2400×1500 → 4800×3000 upscale takes under half a second on a
  20-thread desktop CPU.

## Quick start

**Windows**

1. Open the [latest release](https://github.com/EduardoMontarez/pixelift/releases/latest) and
   download the file that ends in `windows-msvc.zip`.
2. Right-click the zip, choose **Extract All**, and open the extracted folder.
3. Double-click `pixelift-gui.exe`. If Windows says "Windows protected your PC", click
   **More info**, then **Run anyway** ([why this happens](#about-the-windows-warning)).
4. Drag your images, GIFs or a whole folder into the window, or click the empty area to pick files.
5. Pick a size (2× is the default) and press **Enhance**.
6. When a file shows **Done**, press **Compare** and drag the slider to see the original and the
   result side by side. **Show in folder** opens the folder with the new file selected.

The results are saved next to the originals as `name_pixelift.png` (or `.jpg`, `.gif` and so on).
The originals are never changed.

**macOS and Linux**

Download the `.tar.gz` for your system from the same page (`aarch64-apple-darwin` for Apple
silicon Macs, `x86_64-apple-darwin` for Intel Macs, `x86_64-unknown-linux-gnu` for Linux), extract
it and start the app from a terminal:

```sh
tar xzf pixelift-*.tar.gz
cd pixelift-*/
./pixelift-gui
```

If macOS refuses to open it because the developer can't be verified, run
`xattr -d com.apple.quarantine pixelift-gui pixelift` in that folder once.

## Before and after

A 320×200 JPEG (quality 45) enlarged 4×. The crops are shown at 100%.

| Nearest neighbour | Bilinear | **pixelift** |
|:---:|:---:|:---:|
| ![](docs/sun_nearest.png) | ![](docs/sun_bilinear.png) | ![](docs/sun_pixelift.png) |
| ![](docs/fence_nearest.png) | ![](docs/fence_bilinear.png) | ![](docs/fence_pixelift.png) |

A 32×32 pixel-art GIF enlarged 6× (pixelift detected it as pixel art automatically):

| Original | Nearest neighbour | **pixelift** |
|:---:|:---:|:---:|
| ![](docs/ball.gif) | ![](docs/ball_nearest.gif) | ![](docs/ball_pixelift.gif) |

All samples are generated procedurally by `cargo run --release --example samples`.

## Desktop app settings

| Setting | What it does |
|---|---|
| **Size** | How much bigger the result is. 1× keeps the size and only cleans the image up. **Custom** takes any value from 1× to 8×. |
| **Content** | **Automatic** spots pixel art and treats everything else as a photo. **Drawing / anime** gives illustrations and screenshots cleaner lines. **Pixel art** keeps sprites and retro graphics crisp, with no new colours. |
| **Sharpness** | How strongly edges are sharpened. 0 turns it off. |
| **Noise removal** | Smooths grain and compression noise. Higher values look cleaner but softer. |
| **Auto contrast** | Stretches the brightness range of faded or washed-out images. |
| **Format** | Keep the original format, or save as PNG, JPG, WebP or GIF. |
| **Save to** | Next to the original, or into a folder you choose. |
| **Overwrite existing files** | Replaces earlier results with the same name. Turn it off to skip them instead. |
| **Advanced** | Resampling filter, halo suppression, JPEG block removal, GIF colour quality and JPEG quality. The defaults suit most images, and **Reset to defaults** puts them back. |

The app is in English and Turkish. It follows the system language; **EN / TR** in the title bar
switches it, and the `PIXELIFT_LANG=en` or `PIXELIFT_LANG=tr` environment variable sets it at start.

Every release download contains two programs: `pixelift-gui`, the desktop app, and `pixelift`, the
command-line tool described [below](#command-line).

### About the Windows warning

The programs are not code-signed, because a signing certificate costs money. Windows SmartScreen
warns about new unsigned programs the first time they run. The release files are built from this
source code by GitHub Actions, and every build is listed on the
[Actions](https://github.com/EduardoMontarez/pixelift/actions) page. You can also build them
yourself, as shown below.

## Other ways to install

**With Cargo** (Rust 1.88 or newer):

```sh
cargo install --git https://github.com/EduardoMontarez/pixelift pixelift       # command-line tool
cargo install --git https://github.com/EduardoMontarez/pixelift pixelift-gui   # desktop app
```

**From source**:

```sh
git clone https://github.com/EduardoMontarez/pixelift
cd pixelift
cargo build --release --workspace   # target/release/pixelift and target/release/pixelift-gui
```

On Linux, building the desktop app needs the X11/Wayland development packages, for example
`sudo apt install libxkbcommon-dev libgl1-mesa-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev`.

## Command line

```sh
pixelift photo.jpg                        # 2× upscale, writes photo_pixelift.jpg
pixelift photo.jpg -s 4 -o big.png        # 4× upscale, save as PNG
pixelift sprite.gif -s 6                  # pixel-art GIF, detected automatically
pixelift anime.png -m art -s 2            # illustrations: stronger cleanup, crisper lines
pixelift noisy.jpg -s 1 --denoise 0.6     # clean up without resizing
pixelift scans/ -r -o out/ -W 3000        # every image in scans/ and sub-folders, 3000 px wide
pixelift old.jpg --auto-levels -f webp    # fix washed-out contrast, convert to WebP
```

When you don't pass `-o`, pixelift writes next to the input and adds `_pixelift` to the file name.
Existing files are skipped unless you pass `-y`.

If you double-click `pixelift.exe` on Windows, it opens the desktop app when `pixelift-gui.exe` is in
the same folder. Otherwise it asks for images in a console window. You can also drop images straight
onto `pixelift.exe`.

### Options

| Option | Description |
|---|---|
| `-s, --scale <FACTOR>` | Upscale factor, e.g. `2`, `4`, `1.5`. Use `1` to enhance without resizing. Default `2`. |
| `-W, --width <PX>` / `-H, --height <PX>` | Target size, keeping the aspect ratio. With both, the image fits inside the box. |
| `--stretch` | With `-W` and `-H`, use exactly that size even if the image is distorted. |
| `-m, --mode <MODE>` | `auto` (default), `photo`, `art` or `pixel`. |
| `--filter <FILTER>` | `lanczos3` (default), `catmull-rom`, `mitchell`, `bilinear`. |
| `--sharpen <0-3>` | Sharpening amount. Defaults: photo 0.5, art 0.8, pixel 0. |
| `--denoise <0-1>` | Noise and artifact removal. Defaults: photo 0.15, art 0.45, pixel 0. |
| `--deblock <0-1>` | JPEG block removal. Defaults to 0.5 for JPEG inputs. |
| `--antiring <0-1>` | Halo suppression when enlarging. Defaults: photo 0.5, art 0.85. |
| `--auto-levels` | Stretch contrast automatically. |
| `-f, --format <FMT>` | `png`, `jpg`, `webp`, `gif`, `bmp`, `tiff`, `qoi`, `tga`. The default keeps the input format. |
| `-o, --output <PATH>` | Output file (for a single input) or folder. |
| `-r, --recursive` | Include sub-folders. |
| `-y, --overwrite` | Overwrite existing files. |
| `--jpeg-quality <1-100>` | Default 92. |
| `--gif-quality <1-100>` | GIF colour quantization quality. Default 80. Higher is slower. |
| `--suffix <TEXT>` | Name suffix used when writing next to the input. Default `_pixelift`. |
| `-j, --jobs <N>` | Number of threads. Defaults to all cores. |
| `-q, --quiet` | Only print errors. |

Supported input formats: PNG, JPEG, WebP, GIF, BMP, TIFF, QOI, TGA, ICO, PNM.

## How it works

**Photo / art mode**, in order:

1. **Deblocking** (JPEG inputs): at each 8×8 block boundary, if both sides are flat but there is a
   small step between them, the step is spread into a smooth ramp. Real edges are left alone.
2. **Denoising**: a [guided filter](https://kaiminghe.github.io/eccv10/) in YCbCr space. Brightness
   is smoothed gently. Colour is smoothed more strongly, with brightness as the guide, so colour
   noise and JPEG colour blotches disappear but edges stay sharp. It runs at the source resolution,
   before artifacts get magnified.
3. **Resampling**: a separable Lanczos3 or bicubic filter applied to premultiplied alpha, so
   transparent pixels never leak into visible edges. *Anti-ringing* clamps the overshoot of the
   kernel's negative lobes to the nearest source pixels, which removes the halos Lanczos is known for.
4. **Sharpening**: an unsharp mask on luma only, so colours don't fringe. A soft threshold ignores
   noise, and an overshoot limiter keeps every pixel close to its local min/max, so edges get crisper
   without bright or dark outlines.

**Pixel mode**: pixelift first checks whether the image is made of uniform N×N blocks (art that was
already enlarged with nearest-neighbour) and reduces it to its native resolution. It then applies
Scale2x / Scale3x steps (2×, 3×, 4×, 6×, 8×, 9×, …) and uses nearest-neighbour for any remaining
fraction. Every output colour comes from the original palette.

**Auto mode** uses pixel mode when an image has at most 256 colours, mostly hard edges, almost no
smooth gradients and either a small native size or nearest-neighbour blocks. Everything else gets
photo mode.

**GIFs**: frames are composited exactly as a browser shows them (with every disposal method),
enhanced in parallel batches, re-quantized with NeuQuant, and written with the original delays and
loop count. For opaque animations, only the region that changed since the previous frame is stored,
which keeps file sizes down.

## Library

```rust
use pixelift::{Mode, Options, Size};

let img = pixelift::io::load("input.jpg")?;
let options = Options {
    mode: Mode::Auto,
    size: Size::Scale(2.0),
    deblock: Some(0.5),
    ..Options::default()
};
let out = pixelift::process(&img, &options)?;
out.save("output.png")?;

// Animated GIFs
pixelift::anim::enhance_gif(
    "in.gif".as_ref(),
    "out.gif".as_ref(),
    &options,
    Default::default(),
    &|done, total| println!("{done}/{total}"),
)?;
```

## Limitations

- pixelift uses classical signal-processing algorithms. It makes images sharper and cleaner, but it
  can't invent detail that was never there the way AI super-resolution (e.g. Real-ESRGAN) can. An
  optional AI backend is on the roadmap.
- Metadata (EXIF, ICC profiles) is not copied to the output.
- Animated WebP and APNG are read as still images (first frame).
- WebP output is lossless.

## Contributing

Issues and pull requests are welcome. Before you send a PR, please run:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## License

[MIT](LICENSE)

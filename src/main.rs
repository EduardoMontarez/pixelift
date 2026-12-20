mod desktop;

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, ValueEnum};
use image::ImageFormat;
use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};

use pixelift::anim::{self, GifOptions};
use pixelift::{Filter, Mode, Options, Size};

/// Upscale and enhance images and animated GIFs.
///
/// Examples:
///   pixelift photo.jpg                      2x upscale, writes photo_pixelift.jpg
///   pixelift sprite.gif -s 4 -m pixel       crisp 4x pixel-art upscale of a GIF
///   pixelift scans/ -r -o out/ -W 3000      every image in scans/, 3000 px wide
///   pixelift noisy.png -s 1 --denoise 0.6   clean up without resizing
#[derive(Parser, Debug)]
#[command(name = "pixelift", version, about, verbatim_doc_comment)]
struct Cli {
    /// Image files or folders to process
    #[arg(required = true, value_name = "INPUT")]
    inputs: Vec<PathBuf>,

    /// Output file (single input) or folder [default: next to the input]
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,

    /// Upscale factor, e.g. 2, 4 or 1.5; use 1 to enhance without resizing [default: 2]
    #[arg(short, long, value_name = "FACTOR", conflicts_with_all = ["width", "height"])]
    scale: Option<f32>,

    /// Target width in pixels (keeps the aspect ratio)
    #[arg(short = 'W', long, value_name = "PX", value_parser = clap::value_parser!(u32).range(1..))]
    width: Option<u32>,

    /// Target height in pixels (keeps the aspect ratio)
    #[arg(short = 'H', long, value_name = "PX", value_parser = clap::value_parser!(u32).range(1..))]
    height: Option<u32>,

    /// With --width and --height: stretch to exactly that size instead of fitting inside it
    #[arg(long, requires_all = ["width", "height"])]
    stretch: bool,

    /// Content type; auto detects pixel art and treats everything else as a photo
    #[arg(short, long, value_enum, default_value_t = CliMode::Auto)]
    mode: CliMode,

    /// Resampling filter for photo/art mode
    #[arg(long, value_enum, default_value_t = CliFilter::Lanczos3)]
    filter: CliFilter,

    /// Sharpening amount, 0 = off [default: photo 0.5, art 0.8, pixel 0]
    #[arg(long, value_name = "0-3")]
    sharpen: Option<f32>,

    /// Noise and compression artifact removal [default: photo 0.15, art 0.45, pixel 0]
    #[arg(long, value_name = "0-1")]
    denoise: Option<f32>,

    /// Halo suppression when enlarging [default: photo 0.5, art 0.85]
    #[arg(long, value_name = "0-1")]
    antiring: Option<f32>,

    /// JPEG block artifact removal [default: 0.5 for JPEG inputs, otherwise 0]
    #[arg(long, value_name = "0-1")]
    deblock: Option<f32>,

    /// Stretch contrast automatically
    #[arg(long)]
    auto_levels: bool,

    /// Output format [default: same as the input, or from the --output extension]
    #[arg(short, long, value_enum)]
    format: Option<CliFormat>,

    /// JPEG quality
    #[arg(long, value_name = "1-100", default_value_t = 92, value_parser = clap::value_parser!(u8).range(1..=100))]
    jpeg_quality: u8,

    /// GIF colour quality; higher looks better but is slower
    #[arg(long, value_name = "1-100", default_value_t = 80, value_parser = clap::value_parser!(u8).range(1..=100))]
    gif_quality: u8,

    /// Also process images in sub-folders
    #[arg(short, long)]
    recursive: bool,

    /// Overwrite existing output files
    #[arg(short = 'y', long)]
    overwrite: bool,

    /// Suffix added to file names when writing next to the input
    #[arg(long, default_value = "_pixelift")]
    suffix: String,

    /// Number of worker threads [default: all cores]
    #[arg(short, long, value_name = "N")]
    jobs: Option<usize>,

    /// Only print errors
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliMode {
    Auto,
    Photo,
    Art,
    Pixel,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliFilter {
    Lanczos3,
    CatmullRom,
    Mitchell,
    Bilinear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum CliFormat {
    Png,
    Jpg,
    Webp,
    Gif,
    Bmp,
    Tiff,
    Qoi,
    Tga,
}

impl CliFormat {
    fn image_format(self) -> ImageFormat {
        match self {
            CliFormat::Png => ImageFormat::Png,
            CliFormat::Jpg => ImageFormat::Jpeg,
            CliFormat::Webp => ImageFormat::WebP,
            CliFormat::Gif => ImageFormat::Gif,
            CliFormat::Bmp => ImageFormat::Bmp,
            CliFormat::Tiff => ImageFormat::Tiff,
            CliFormat::Qoi => ImageFormat::Qoi,
            CliFormat::Tga => ImageFormat::Tga,
        }
    }
}

struct Job {
    input: PathBuf,
    output: PathBuf,
    format: ImageFormat,
}

fn main() -> ExitCode {
    let from_explorer = desktop::started_from_explorer();
    let ok = if from_explorer && std::env::args_os().len() <= 1 {
        // Double-clicked: ask for files instead of failing and closing.
        interactive(&mut std::io::stdin().lock())
    } else {
        let ok = match Cli::try_parse() {
            Ok(cli) => execute(&cli),
            Err(e) => {
                let _ = e.print();
                !e.use_stderr()
            }
        };
        // Files dropped onto the exe: keep the window open to show results.
        if from_explorer {
            desktop::pause();
        }
        ok
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn execute(cli: &Cli) -> bool {
    match run(cli) {
        Ok(ok) => ok,
        Err(e) => {
            eprintln!("error: {e:#}");
            false
        }
    }
}

/// Simple prompt-driven mode for people who start pixelift by double-clicking.
fn interactive(input: &mut impl BufRead) -> bool {
    println!(
        "pixelift {} - upscale and enhance images and animated GIFs",
        env!("CARGO_PKG_VERSION")
    );
    println!("Results are saved next to the originals with \"_pixelift\" added to the name.");
    let mut all_ok = true;
    loop {
        println!("\nDrag images or folders into this window and press Enter (just Enter quits).");
        let Some(line) = desktop::read_line(input, "> ") else {
            break;
        };
        let paths = desktop::split_paths(&line);
        if paths.is_empty() {
            break;
        }
        let scale = loop {
            let Some(answer) = desktop::read_line(input, "Scale factor [2]: ") else {
                return all_ok;
            };
            if answer.is_empty() {
                break 2.0;
            }
            match answer.replace(',', ".").parse::<f32>() {
                Ok(s) if s > 0.0 && s <= 16.0 => break s,
                _ => println!("Please enter a number between 0 and 16, for example 2 or 4."),
            }
        };
        let mut args = vec!["pixelift".to_string()];
        args.extend(paths);
        args.extend(["-s".to_string(), scale.to_string(), "-y".to_string()]);
        all_ok &= match Cli::try_parse_from(&args) {
            Ok(cli) => execute(&cli),
            Err(e) => {
                let _ = e.print();
                false
            }
        };
    }
    all_ok
}

fn options_from(cli: &Cli) -> Result<Options> {
    let size = match (cli.scale, cli.width, cli.height) {
        (_, Some(w), Some(h)) if cli.stretch => Size::Exact(w, h),
        (_, Some(w), Some(h)) => Size::Fit(w, h),
        (_, Some(w), None) => Size::Width(w),
        (_, None, Some(h)) => Size::Height(h),
        (Some(s), None, None) => {
            if !(s.is_finite() && s > 0.0 && s <= 16.0) {
                bail!("--scale must be greater than 0 and at most 16");
            }
            Size::Scale(s)
        }
        (None, None, None) => Size::Scale(2.0),
    };
    let check = |name: &str, v: Option<f32>, max: f32| -> Result<Option<f32>> {
        match v {
            Some(x) if !(0.0..=max).contains(&x) => bail!("--{name} must be between 0 and {max}"),
            other => Ok(other),
        }
    };
    Ok(Options {
        mode: match cli.mode {
            CliMode::Auto => Mode::Auto,
            CliMode::Photo => Mode::Photo,
            CliMode::Art => Mode::Art,
            CliMode::Pixel => Mode::Pixel,
        },
        size,
        filter: match cli.filter {
            CliFilter::Lanczos3 => Filter::Lanczos3,
            CliFilter::CatmullRom => Filter::CatmullRom,
            CliFilter::Mitchell => Filter::Mitchell,
            CliFilter::Bilinear => Filter::Bilinear,
        },
        denoise: check("denoise", cli.denoise, 1.0)?,
        sharpen: check("sharpen", cli.sharpen, 3.0)?,
        antiring: check("antiring", cli.antiring, 1.0)?,
        deblock: check("deblock", cli.deblock, 1.0)?,
        auto_levels: cli.auto_levels,
    })
}

fn format_of(path: &Path) -> Option<ImageFormat> {
    ImageFormat::from_path(path).ok()
}

fn extension_for(format: ImageFormat, input: &Path) -> String {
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

/// Expands folders into image files. Returns `(file, folder it was found in)`.
fn collect_inputs(cli: &Cli) -> Result<Vec<(PathBuf, Option<PathBuf>)>> {
    fn walk(dir: &Path, recursive: bool, suffix: &str, out: &mut Vec<PathBuf>) -> Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .with_context(|| format!("cannot read folder {}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                if recursive {
                    walk(&path, recursive, suffix, out)?;
                }
            } else if pixelift::io::is_supported(&path) {
                // Skip our own earlier results.
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if suffix.is_empty() || !stem.ends_with(suffix) {
                    out.push(path);
                }
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    for input in &cli.inputs {
        if input.is_dir() {
            let mut found = Vec::new();
            walk(input, cli.recursive, &cli.suffix, &mut found)?;
            files.extend(found.into_iter().map(|f| (f, Some(input.clone()))));
        } else if input.is_file() {
            files.push((input.clone(), None));
        } else {
            bail!("{} does not exist", input.display());
        }
    }
    Ok(files)
}

fn plan_jobs(cli: &Cli) -> Result<Vec<Job>> {
    let inputs = collect_inputs(cli)?;
    if inputs.is_empty() {
        bail!(
            "no supported images found (supported: {})",
            pixelift::io::EXTENSIONS.join(", ")
        );
    }
    let forced = cli.format.map(CliFormat::image_format);

    // A single file with an explicit output file name.
    if let (Some(out), [(input, None)]) = (&cli.output, inputs.as_slice())
        && !out.is_dir()
        && out.extension().is_some()
    {
        let format = forced
            .or_else(|| format_of(out))
            .with_context(|| format!("unknown output format for {}", out.display()))?;
        return Ok(vec![Job {
            input: input.clone(),
            output: out.clone(),
            format,
        }]);
    }

    let mut jobs = Vec::new();
    for (input, base) in inputs {
        let format = match forced.or_else(|| format_of(&input)) {
            Some(f) => f,
            None => bail!("unknown format for {}", input.display()),
        };
        let ext = extension_for(format, &input);
        let stem = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image");
        let output = match &cli.output {
            Some(dir) => {
                let relative = base
                    .as_ref()
                    .and_then(|b| input.strip_prefix(b).ok())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from(input.file_name().unwrap_or_default()));
                dir.join(relative).with_extension(&ext)
            }
            None => input.with_file_name(format!("{stem}{}.{ext}", cli.suffix)),
        };
        jobs.push(Job {
            input,
            output,
            format,
        });
    }
    Ok(jobs)
}

fn is_gif(path: &Path) -> bool {
    format_of(path) == Some(ImageFormat::Gif)
}

fn describe(elapsed: Duration) -> String {
    let s = elapsed.as_secs_f64();
    if s < 10.0 {
        format!("{s:.2}s")
    } else {
        format!("{s:.0}s")
    }
}

fn run_job(job: &Job, cli: &Cli, options: &Options, mp: &MultiProgress) -> Result<String> {
    let started = Instant::now();
    if let Some(dir) = job.output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }

    if is_gif(&job.input) && job.format == ImageFormat::Gif {
        let bar = mp.add(ProgressBar::new(0));
        bar.set_style(
            ProgressStyle::with_template("  frames [{bar:30.cyan/blue}] {pos}/{len} {eta}")
                .expect("valid template")
                .progress_chars("=> "),
        );
        let progress = |done: usize, total: usize| {
            bar.set_length(total as u64);
            bar.set_position(done as u64);
        };
        let gif_options = GifOptions {
            quality: cli.gif_quality,
        };
        let result = anim::enhance_gif(&job.input, &job.output, options, gif_options, &progress);
        bar.finish_and_clear();
        mp.remove(&bar);
        let summary = result?;
        return Ok(format!(
            "{} → {}  {}×{} → {}×{}  {} frames, {}  {}",
            job.input.display(),
            job.output.display(),
            summary.input_size.0,
            summary.input_size.1,
            summary.output_size.0,
            summary.output_size.1,
            summary.frames,
            summary.kind,
            describe(started.elapsed()),
        ));
    }

    let img = pixelift::io::load(&job.input)?;
    let mut options = options.clone();
    if options.deblock.is_none() && format_of(&job.input) == Some(ImageFormat::Jpeg) {
        options.deblock = Some(0.5);
    }
    let plan = options.plan_for(&img);
    let (w, h) = pixelift::target_size(options.size, img.width(), img.height())?;
    let out = pixelift::enhance(&img, &plan, w, h);
    pixelift::io::save(&out, &job.output, job.format, cli.jpeg_quality)?;
    let note = if is_gif(&job.input) {
        "  (first frame only)"
    } else {
        ""
    };
    Ok(format!(
        "{} → {}  {}×{} → {}×{}  {}  {}{note}",
        job.input.display(),
        job.output.display(),
        img.width(),
        img.height(),
        w,
        h,
        plan.kind,
        describe(started.elapsed()),
    ))
}

fn run(cli: &Cli) -> Result<bool> {
    if let Some(n) = cli.jobs {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n.max(1))
            .build_global()
            .context("cannot configure the thread pool")?;
    }
    let options = options_from(cli)?;
    let jobs = plan_jobs(cli)?;

    let mp = MultiProgress::with_draw_target(if cli.quiet {
        ProgressDrawTarget::hidden()
    } else {
        ProgressDrawTarget::stderr()
    });
    let overall = (jobs.len() > 1).then(|| {
        let bar = mp.add(ProgressBar::new(jobs.len() as u64));
        bar.set_style(
            ProgressStyle::with_template("[{bar:30.green/white}] {pos}/{len} {wide_msg}")
                .expect("valid template")
                .progress_chars("=> "),
        );
        bar
    });

    let (mut ok, mut failed, mut skipped) = (0, 0, 0);
    for job in &jobs {
        if let Some(bar) = &overall {
            bar.set_message(job.input.display().to_string());
        }
        if job.output.exists() && !cli.overwrite {
            skipped += 1;
            if !cli.quiet {
                mp.suspend(|| {
                    eprintln!(
                        "skip {} (exists, use -y to overwrite)",
                        job.output.display()
                    )
                });
            }
        } else if same_file(&job.input, &job.output) {
            failed += 1;
            mp.suspend(|| {
                eprintln!(
                    "error: {} would overwrite its own input",
                    job.input.display()
                )
            });
        } else {
            match run_job(job, cli, &options, &mp) {
                Ok(line) => {
                    ok += 1;
                    if !cli.quiet {
                        mp.suspend(|| println!("{line}"));
                    }
                }
                Err(e) => {
                    failed += 1;
                    mp.suspend(|| eprintln!("error: {}: {e:#}", job.input.display()));
                }
            }
        }
        if let Some(bar) = &overall {
            bar.inc(1);
        }
    }
    if let Some(bar) = overall {
        bar.finish_and_clear();
    }
    if !cli.quiet && jobs.len() > 1 {
        println!("done: {ok} processed, {skipped} skipped, {failed} failed");
    }
    Ok(failed == 0)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_mode_processes_dropped_file() {
        let dir = std::env::temp_dir().join(format!("pixelift-interactive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("with space")).unwrap();
        let input = dir.join("with space").join("pic.png");
        image::RgbaImage::from_pixel(10, 6, image::Rgba([90, 120, 200, 255]))
            .save(&input)
            .unwrap();

        // Dropped path (quoted, as Windows does), an invalid answer, then "3", then quit.
        let typed = format!("\"{}\"\nabc\n3\n\n", input.display());
        assert!(interactive(&mut typed.as_bytes()));
        let out = image::open(dir.join("with space").join("pic_pixelift.png")).unwrap();
        assert_eq!((out.width(), out.height()), (30, 18));
    }
}

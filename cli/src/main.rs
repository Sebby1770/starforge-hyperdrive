//! Renders Starforge links to images and video, without a browser.

mod draw;
mod finish;
mod link;

use std::fs::File;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use link::{Link, SCENES};
use starforge_hyperdrive::MAX_FRAME_EDGE;

const HELP: &str = "\
Renders Starforge links to images and video, without a browser.

Usage:
  starforge still <link> [options]    Save one frame as a PNG
  starforge video <link> [options]    Save a clip, using ffmpeg
  starforge scenes                    List the scenes
  starforge bench                     Time every scene on this machine

<link> is a link copied from the page, only its query, or the name of a scene:
  starforge still titan --size 4k
  starforge video \"mode=singularity&seed=7&hue=40\" --seconds 20 -o loop.mp4

Options:
  -o, --output FILE   Where to save. For video, - writes raw RGBA to stdout
  --size SIZE         WIDTHxHEIGHT, native, hd, 4k, phone or square [hd]
  --time SECONDS      The moment to draw or start from [the link's, or 6]
  --raw               The engine's own pixels, without glow or colour grade
  --seconds N         Length of a video [10]
  --fps N             Frame rate of a video [60]
";

/// The page's image sizes.
const SIZES: [(&str, (u32, u32)); 5] = [
    ("native", (1280, 784)),
    ("hd", (1920, 1080)),
    ("4k", (3840, 2160)),
    ("phone", (1440, 3120)),
    ("square", (2048, 2048)),
];

#[derive(Debug, PartialEq)]
struct Options {
    link: Link,
    output: Option<String>,
    size: (u32, u32),
    raw: bool,
    seconds: f64,
    fps: f64,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();

    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("starforge: {problem}");
            ExitCode::FAILURE
        }
    }
}

fn run(arguments: &[String]) -> Result<(), String> {
    let (command, rest) = match arguments.split_first() {
        Some((command, rest)) => (command.as_str(), rest),
        None => ("help", arguments),
    };
    let command = if rest.iter().any(|word| word == "--help" || word == "-h") {
        "help"
    } else {
        command
    };

    match command {
        "still" => still(&Options::parse(rest)?),
        "video" => video(&Options::parse(rest)?),
        "bench" => {
            bench();
            Ok(())
        }
        "scenes" => {
            println!("{}", SCENES.join("\n"));
            Ok(())
        }
        "help" | "-h" | "--help" => {
            print!("{HELP}");
            Ok(())
        }
        _ => Err(format!(
            "there is no \"{command}\" command. Run \"starforge help\" to see them."
        )),
    }
}

impl Options {
    fn parse(arguments: &[String]) -> Result<Self, String> {
        let mut link = None;
        let mut time = None;
        let mut output = None;
        let mut size = parse_size("hd")?;
        let mut raw = false;
        let mut seconds = 10.0;
        let mut fps = 60.0;
        let mut rest = arguments.iter();

        while let Some(argument) = rest.next() {
            let mut value = || {
                rest.next()
                    .ok_or_else(|| format!("{argument} needs a value."))
            };

            match argument.as_str() {
                "-o" | "--output" => output = Some(value()?.clone()),
                "--size" => size = parse_size(value()?)?,
                "--time" => time = Some(parse_number(argument, value()?, 0.0, 36_000.0)?),
                "--seconds" => seconds = parse_number(argument, value()?, 0.0, 3600.0)?,
                "--fps" => fps = parse_number(argument, value()?, 1.0, 240.0)?,
                "--raw" => raw = true,
                _ if argument.starts_with("--") => {
                    return Err(format!("there is no {argument} option."));
                }
                _ if link.is_some() => {
                    return Err(format!(
                        "one link at a time, please: \"{argument}\" is a second one."
                    ));
                }
                _ => link = Some(Link::parse(argument)?),
            }
        }

        let mut link = link.ok_or("say what to draw: a link, or the name of a scene.")?;
        if let Some(time) = time {
            link.moment_ms = time * 1000.0;
        }

        Ok(Self {
            link,
            output,
            size,
            raw,
            seconds,
            fps,
        })
    }

    /// Fill `frame` with the picture `seconds` after the starting moment.
    fn draw(&self, seconds: f64, frame: &mut [u8]) {
        let moment = self.link.moment_ms + seconds * 1000.0 * self.link.speed;
        draw::draw(&self.link.picture(self.size), moment as f32, frame);

        if !self.raw {
            let (width, height) = self.size;
            finish::finish(frame, width as usize, height as usize, self.link.glow);
        }
    }

    fn blank_frame(&self) -> Vec<u8> {
        vec![0; self.size.0 as usize * self.size.1 as usize * 4]
    }
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    if let Some((_, size)) = SIZES.iter().find(|(name, _)| *name == text) {
        return Ok(*size);
    }

    let edge = |text: &str| {
        text.parse()
            .ok()
            .filter(|edge| (1..=MAX_FRAME_EDGE).contains(edge))
    };
    text.split_once('x')
        .and_then(|(width, height)| Some((edge(width)?, edge(height)?)))
        .ok_or_else(|| {
            let names: Vec<_> = SIZES.iter().map(|(name, _)| *name).collect();
            format!(
                "\"{text}\" is not a size. Use WIDTHxHEIGHT up to {MAX_FRAME_EDGE}, or one of: {}.",
                names.join(", ")
            )
        })
}

fn parse_number(option: &str, text: &str, min: f64, max: f64) -> Result<f64, String> {
    text.parse()
        .ok()
        .filter(|value| (min..=max).contains(value))
        .ok_or_else(|| format!("{option} takes a number from {min} to {max}, not \"{text}\"."))
}

fn still(options: &Options) -> Result<(), String> {
    let started = Instant::now();
    let path = options
        .output
        .clone()
        .unwrap_or_else(|| format!("{}.png", options.link.name()));
    let mut frame = options.blank_frame();
    options.draw(0.0, &mut frame);
    save_png(&path, options.size, &frame).map_err(|error| format!("{path}: {error}"))?;

    let (width, height) = options.size;
    println!(
        "Saved {path}, {width} × {height}, in {:.1} s.",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

fn save_png(path: &str, (width, height): (u32, u32), frame: &[u8]) -> io::Result<()> {
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    // Every pixel is opaque, so the alpha channel carries nothing.
    let rgb: Vec<u8> = frame
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[red, green, blue, _]| [red, green, blue])
        .collect();
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgb)?;
    writer.finish()?;
    Ok(())
}

fn video(options: &Options) -> Result<(), String> {
    let path = options
        .output
        .clone()
        .unwrap_or_else(|| format!("{}.mp4", options.link.name()));
    let frames = (options.seconds * options.fps).round().max(1.0) as u32;

    if path == "-" {
        return write_frames(options, frames, io::stdout().lock())
            .map_err(|error| format!("writing to standard output: {error}"));
    }

    let (width, height) = options.size;
    if width % 2 == 1 || height % 2 == 1 {
        return Err(format!(
            "video needs an even width and height, not {width}x{height}."
        ));
    }

    let started = Instant::now();
    let mut encoder = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba"])
        .args(["-video_size", &format!("{width}x{height}")])
        .args(["-framerate", &options.fps.to_string(), "-i", "-"])
        .args(encoder_arguments(&path))
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => {
                "video needs ffmpeg, which is not installed. See ffmpeg.org.".to_owned()
            }
            _ => format!("ffmpeg did not start: {error}"),
        })?;

    let input = encoder.stdin.take().expect("its input is piped");
    // If ffmpeg stops early, its own message says why; ours would only hide it.
    let written = write_frames(options, frames, input);
    let status = encoder.wait().map_err(|error| format!("ffmpeg: {error}"))?;

    if !status.success() {
        return Err(format!("ffmpeg could not write {path}."));
    }
    written.map_err(|error| format!("sending frames to ffmpeg: {error}"))?;

    println!(
        "Saved {path}, {width} × {height}, {frames} frames, in {:.1} s.",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// ffmpeg settings for a file type, or its own defaults for one not listed.
fn encoder_arguments(path: &str) -> &'static [&'static str] {
    // Without these, ffmpeg converts with the standard-definition matrix, and
    // players then show HD video with the colours slightly off.
    const COLOUR: &str = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p";

    match Path::new(path).extension().and_then(|kind| kind.to_str()) {
        Some("mp4" | "mov" | "mkv") => &[
            "-vf",
            COLOUR,
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-c:v",
            "libx264",
            "-crf",
            "16",
            "-movflags",
            "+faststart",
        ],
        Some("webm") => &[
            "-vf",
            COLOUR,
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-c:v",
            "libvpx-vp9",
            "-crf",
            "20",
            "-b:v",
            "0",
            "-row-mt",
            "1",
        ],
        _ => &[],
    }
}

fn write_frames(options: &Options, frames: u32, mut output: impl Write) -> io::Result<()> {
    let mut frame = options.blank_frame();
    let progress = io::stderr().is_terminal();

    for index in 0..frames {
        options.draw(f64::from(index) / options.fps, &mut frame);
        output.write_all(&frame)?;

        if progress {
            eprint!("\rFrame {} of {frames}", index + 1);
        }
    }

    if progress {
        eprintln!();
    }
    output.flush()
}

fn bench() {
    let size = (1920, 1080);
    let mut frame = vec![0; 1920 * 1080 * 4];
    println!(
        "One 1920 × 1080 frame on {} threads, without glow:",
        draw::threads()
    );

    for name in SCENES {
        let picture = Link::parse(name)
            .expect("every listed scene parses")
            .picture(size);
        // The best of several, since anything else the machine does only adds.
        let best = (0..5)
            .map(|_| {
                let started = Instant::now();
                draw::draw(&picture, 6000.0, &mut frame);
                started.elapsed().as_secs_f64() * 1000.0
            })
            .fold(f64::INFINITY, f64::min);
        println!("  {name:<12} {best:6.1} ms  {:5.0} fps", 1000.0 / best);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(text: &str) -> Result<Options, String> {
        let words: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
        Options::parse(&words)
    }

    #[test]
    fn help_is_never_an_error() {
        for line in ["", "help", "--help", "still --help", "video titan -h"] {
            let words: Vec<String> = line.split_whitespace().map(String::from).collect();
            assert_eq!(run(&words), Ok(()), "{line}");
        }
    }

    #[test]
    fn sizes_match_the_page() {
        let page = include_str!("../../web/src/instrument-state.ts");
        for (name, (width, height)) in SIZES {
            let line = page
                .lines()
                .find(|line| line.contains(&format!("{{ id: \"{name}\"")))
                .unwrap();
            assert!(
                line.contains(&format!("width: {width}, height: {height}")),
                "{name}"
            );
        }
    }

    #[test]
    fn options_are_read_in_any_order() {
        let parsed = options("--size 640x360 mode=titan&t=500 --raw -o a.png --fps 30").unwrap();
        assert_eq!(parsed.size, (640, 360));
        assert_eq!(parsed.link.moment_ms, 500.0);
        assert_eq!(parsed.output.as_deref(), Some("a.png"));
        assert!(parsed.raw);
        assert_eq!(parsed.fps, 30.0);
        assert_eq!(options("titan --time 2.5").unwrap().link.moment_ms, 2500.0);
    }

    #[test]
    fn mistakes_are_explained() {
        for (text, word) in [
            ("", "link"),
            ("titan --size 0x5", "size"),
            ("titan --size 9000x5", "8192"),
            ("titan --size", "needs a value"),
            ("titan --fps fast", "fast"),
            ("titan --loud", "--loud"),
            ("titan shard", "second"),
        ] {
            let problem = options(text).unwrap_err();
            assert!(problem.contains(word), "{text:?} gave {problem:?}");
        }
        assert!(run(&["draw".to_owned()]).unwrap_err().contains("draw"));
    }

    #[test]
    fn frames_follow_the_link_speed_and_clock() {
        let clip = options("mode=aurora&speed=200&t=1000 --size 32x20 --raw --fps 10").unwrap();
        let mut frames = Vec::new();
        write_frames(&clip, 3, &mut frames).unwrap();
        let mut expected = clip.blank_frame();
        // Two frames in, at double speed: 1000 + 2 * 100 * 2.
        draw::draw(&clip.link.picture((32, 20)), 1400.0, &mut expected);
        assert_eq!(frames.len(), expected.len() * 3);
        assert!(frames[expected.len() * 2..] == expected);
    }

    #[test]
    fn a_saved_still_reads_back_as_drawn() {
        let path = std::env::temp_dir().join(format!("starforge-{}.png", std::process::id()));
        let mut still = options("titan --size 90x50").unwrap();
        still.output = Some(path.to_str().unwrap().to_owned());
        super::still(&still).unwrap();

        let decoder = png::Decoder::new(io::BufReader::new(File::open(&path).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut rgb).unwrap();
        std::fs::remove_file(&path).unwrap();

        let mut frame = still.blank_frame();
        still.draw(0.0, &mut frame);
        assert_eq!(rgb.len(), 90 * 50 * 3);
        assert!(
            rgb.chunks(3)
                .zip(frame.chunks(4))
                .all(|(saved, drawn)| saved == &drawn[..3])
        );
    }
}

//! What a file is (length, size, streams) and the previews the window shows: a waveform, a
//! filmstrip of keyframes, and a still of an image or of a PDF's first page.

use std::ffi::OsString;
use std::io::{Cursor, Read};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader};
use serde::Serialize;

use crate::{Error, ffmpeg, images};

/// What the window shows about a file. Each fact is missing when the file has no such thing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Facts {
    /// Seconds.
    pub duration: Option<f64>,
    /// As shown: a phone video recorded upright reads as portrait.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<u32>,
    pub pages: Option<usize>,
    /// The whole file's bitrate, kilobits a second.
    pub bitrate_kbps: Option<u32>,
}

/// The facts in `ffmpeg -hide_banner -i INPUT`'s output: the duration, and the first video
/// stream (cover art aside) and the first audio stream.
pub fn parse_probe(stderr: &str) -> Facts {
    let mut facts = Facts::default();
    // Whether the lines being read belong to the video stream the facts describe.
    let mut in_video = false;
    for line in stderr.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Duration: ") {
            facts.duration = rest.split(',').next().and_then(parse_clock);
            facts.bitrate_kbps = rest.split(", ").find_map(|part| {
                part.strip_prefix("bitrate: ")?
                    .strip_suffix(" kb/s")?
                    .parse()
                    .ok()
            });
        } else if let Some((_, grid)) = line.split_once(": Tile Grid: ")
            && line.starts_with("Stream group #")
        {
            // The tiles of a phone photo, which ffmpeg joins into this one picture.
            read_video(grid, &mut facts);
            in_video = true;
        } else if line.starts_with("Stream #") {
            in_video = false;
            if let Some((_, video)) = line.split_once(": Video: ") {
                if facts.video_codec.is_none() && !video.contains("(attached pic)") {
                    read_video(video, &mut facts);
                    in_video = true;
                }
            } else if let Some((_, audio)) = line.split_once(": Audio: ")
                && facts.audio_codec.is_none()
            {
                read_audio(audio, &mut facts);
            }
        } else if in_video && quarter_turn(line) {
            (facts.width, facts.height) = (facts.height, facts.width);
        }
    }
    facts
}

/// `00:03:42.00` -> 222.0; `N/A` -> None.
fn parse_clock(text: &str) -> Option<f64> {
    let mut parts = text.trim().split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    Some(h.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?)
}

/// `hevc (Rext) (hvc1 / 0x31637668), gbrp(pc, ...), 3840x2160 [SAR 1:1 DAR 16:9], 537 kb/s, 30 fps, ...`
fn read_video(text: &str, facts: &mut Facts) {
    facts.video_codec = text
        .split_whitespace()
        .next()
        .map(|codec| codec.trim_end_matches(',').to_owned());
    let size = text
        .split([' ', ','])
        .filter_map(|word| word.split_once('x'))
        // A size, not a hexadecimal tag like 0x31637668.
        .filter(|(w, _)| !w.starts_with('0'))
        .find_map(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    if let Some((width, height)) = size {
        (facts.width, facts.height) = (Some(width), Some(height));
    }
    facts.fps = text
        .split(',')
        .find_map(|part| part.trim().strip_suffix(" fps")?.parse().ok());
}

/// `aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 103 kb/s`
fn read_audio(text: &str, facts: &mut Facts) {
    facts.audio_codec = text
        .split_whitespace()
        .next()
        .map(|codec| codec.trim_end_matches(',').to_owned());
    let mut parts = text.split(',').map(str::trim);
    facts.audio_channels = parts
        .find(|part| part.ends_with(" Hz"))
        .and_then(|_| parts.next())
        .and_then(channel_count);
}

/// `stereo` -> 2, `5.1(side)` -> 6, `3 channels` -> 3.
fn channel_count(layout: &str) -> Option<u32> {
    if let Some(count) = layout.strip_suffix(" channels") {
        return count.parse().ok();
    }
    let name = layout.split('(').next().unwrap_or(layout);
    Some(match name {
        "mono" => 1,
        "stereo" => 2,
        "2.1" | "3.0" => 3,
        "quad" | "4.0" | "3.1" => 4,
        "5.0" | "4.1" => 5,
        "5.1" | "6.0" | "hexagonal" => 6,
        "6.1" | "7.0" => 7,
        "7.1" | "octagonal" => 8,
        _ => return None,
    })
}

/// `Display Matrix: rotation of -90.00 degrees`: the picture is shown turned a quarter.
fn quarter_turn(line: &str) -> bool {
    let Some((_, rest)) = line.split_once("rotation of ") else {
        return false;
    };
    let degrees: f64 = rest
        .split_whitespace()
        .next()
        .and_then(|d| d.parse().ok())
        .unwrap_or(0.0);
    (degrees.abs() - 90.0).abs() < 1.0 || (degrees.abs() - 270.0).abs() < 1.0
}

fn extension(input: &Path) -> String {
    input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

/// The facts of `input`: pages of a PDF, the size of an image from its header, else what ffmpeg reads.
pub fn facts(ffmpeg: &Path, input: &Path) -> Result<Facts, Error> {
    let ext = extension(input);
    if ext == "pdf" {
        return Ok(Facts {
            pages: Some(images::pdf_page_count(input)?),
            ..Facts::default()
        });
    }
    if images::IMAGE_INPUTS.contains(&ext.as_str())
        && !images::FFMPEG_DECODED.contains(&ext.as_str())
    {
        let (width, height) = image_size(input, &ext)?;
        return Ok(Facts {
            width: Some(width),
            height: Some(height),
            ..Facts::default()
        });
    }
    let output = ffmpeg::new_command(ffmpeg)
        .arg("-hide_banner")
        .arg("-i")
        .arg(input)
        .stdin(Stdio::null())
        .output()
        .map_err(|source| Error::Spawn {
            path: ffmpeg.to_path_buf(),
            source,
        })?;
    // ffmpeg exits with an error without an output file; whether it read the input shows in the text.
    let text = String::from_utf8_lossy(&output.stderr);
    if !text.contains("Input #0") {
        let reason = text
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default();
        return Err(Error::Probe(reason.trim().to_owned()));
    }
    Ok(parse_probe(&text))
}

/// The size of an image as shown, read from its header where the format allows.
fn image_size(input: &Path, ext: &str) -> Result<(u32, u32), Error> {
    if matches!(ext, "svg" | "dds") || images::CAMERA_RAW.contains(&ext) {
        let img = images::decode(input, ext)?;
        return Ok((img.width(), img.height()));
    }
    let mut decoder = ImageReader::open(input)?
        .with_guessed_format()?
        .into_decoder()?;
    let (width, height) = decoder.dimensions();
    Ok(match decoder.orientation()? {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    })
}

/// The loudest sample of each of `count` equal stretches, from 0 to 1.
pub fn peaks_from_samples(samples: &[i16], count: usize) -> Vec<f32> {
    let levels: Vec<u16> = samples.iter().map(|s| s.unsigned_abs()).collect();
    loudest(&levels, count)
        .into_iter()
        .map(|level| f32::from(level) / 32768.0)
        .collect()
}

/// The largest level of each of `count` equal stretches; a stretch past the end is 0.
fn loudest(levels: &[u16], count: usize) -> Vec<u16> {
    (0..count)
        .map(|i| {
            let start = i * levels.len() / count;
            let end = ((i + 1) * levels.len() / count)
                .max(start + 1)
                .min(levels.len());
            levels
                .get(start..end)
                .and_then(|part| part.iter().max().copied())
                .unwrap_or(0)
        })
        .collect()
}

/// Samples per level kept while reading: 8 ms of sound, so an hour of it is 450,000 levels.
const BLOCK: usize = 64;

/// `count` peaks of `input`'s sound, from 0 to 1. The sound is read as 8 kHz mono and folded
/// into blocks as it arrives, so a long file never sits in memory.
pub fn waveform(ffmpeg: &Path, input: &Path, count: usize) -> Result<Vec<f32>, Error> {
    let mut levels = Vec::new();
    let (mut block_max, mut in_block) = (0u16, 0usize);
    let mut odd_byte: Option<u8> = None;
    let mut args = os(&["-v", "error", "-i"]);
    args.push(input.as_os_str().to_owned());
    args.extend(os(&[
        "-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1",
    ]));
    run(ffmpeg, args, |bytes| {
        let mut bytes = bytes.iter().copied();
        loop {
            let low = match odd_byte.take() {
                Some(byte) => byte,
                None => match bytes.next() {
                    Some(byte) => byte,
                    None => break,
                },
            };
            let Some(high) = bytes.next() else {
                odd_byte = Some(low);
                break;
            };
            block_max = block_max.max(i16::from_le_bytes([low, high]).unsigned_abs());
            in_block += 1;
            if in_block == BLOCK {
                levels.push(block_max);
                (block_max, in_block) = (0, 0);
            }
        }
    })?;
    if in_block > 0 {
        levels.push(block_max);
    }
    Ok(loudest(&levels, count)
        .into_iter()
        .map(|level| f32::from(level) / 32768.0)
        .collect())
}

/// Runs ffmpeg and hands its output to `on_stdout` as it comes; fails with ffmpeg's error text.
fn run(ffmpeg: &Path, args: Vec<OsString>, mut on_stdout: impl FnMut(&[u8])) -> Result<(), Error> {
    let mut child = ffmpeg::new_command(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| Error::Spawn {
            path: ffmpeg.to_path_buf(),
            source,
        })?;
    // Read stderr apart, or ffmpeg could block on a full stderr pipe while stdout waits.
    let stderr = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_string(&mut text);
        }
        text
    });
    if let Some(mut stdout) = child.stdout.take() {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match stdout.read(&mut buffer)? {
                0 => break,
                read => on_stdout(&buffer[..read]),
            }
        }
    }
    let status = child.wait()?;
    let stderr = errors.join().unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        Err(Error::Ffmpeg { status, stderr })
    }
}

/// `count` JPEG frames `width` pixels wide, spread evenly over `duration` seconds of `input`.
/// Each is the first keyframe from its moment on: decoding keyframes only keeps an hour-long 4K
/// video fast. One ffmpeg process runs per core, up to 16.
pub fn filmstrip(
    ffmpeg: &Path,
    input: &Path,
    duration: f64,
    count: usize,
    width: u32,
) -> Result<Vec<Vec<u8>>, Error> {
    let moments: Vec<f64> = (0..count)
        .map(|i| duration * (i as f64 + 0.5) / count as f64)
        .collect();
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().min(16));
    let chunk = moments.len().div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = moments
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .map(|&at| frame(ffmpeg, input, at, width))
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        let mut frames = Vec::with_capacity(count);
        for handle in handles {
            frames.extend(
                handle
                    .join()
                    .map_err(|_| Error::Probe("a preview worker stopped".to_owned()))??,
            );
        }
        Ok(frames)
    })
}

/// The first keyframe from `at` seconds on, as a JPEG `width` pixels wide at most: quick, for
/// thumbnails and the filmstrip. Past a video's last keyframe, as in a screen recording with one at
/// the start, it is that last keyframe, from decoding keyframes only: decoding every frame up to
/// `at` would take minutes on a long recording.
pub fn frame(ffmpeg: &Path, input: &Path, at: f64, width: u32) -> Result<Vec<u8>, Error> {
    let at_text = format!("{at:.3}");
    let keyframes = ["-skip_frame", "nokey", "-discard", "nokey"];
    // One decoding thread: a lone keyframe decodes no faster with more, and each costs memory
    // (a 4K grab peaks at 80 MB instead of 430), so the filmstrip can run one ffmpeg per core.
    let jpeg = grab(
        ffmpeg,
        input,
        width,
        &[&keyframes[..], &["-threads", "1", "-ss", &at_text]].concat(),
        false,
    )?;
    if !jpeg.is_empty() {
        return Ok(jpeg);
    }
    let before = [&keyframes[..], &["-t", &at_text]].concat();
    picture_at(grab(ffmpeg, input, width, &before, true)?, at)
}

/// The frame shown `at` seconds in, as a JPEG `width` pixels wide at most: what a trim made there
/// starts with.
pub fn exact_frame(ffmpeg: &Path, input: &Path, at: f64, width: u32) -> Result<Vec<u8>, Error> {
    picture_at(
        grab(ffmpeg, input, width, &["-ss", &format!("{at:.3}")], false)?,
        at,
    )
}

fn picture_at(jpeg: Vec<u8>, at: f64) -> Result<Vec<u8>, Error> {
    if jpeg.is_empty() {
        return Err(Error::Probe(format!("no picture at {at:.1} s")));
    }
    Ok(jpeg)
}

/// The first frame decoded with the input options `reading`, or the last one when `last`.
fn grab(
    ffmpeg: &Path,
    input: &Path,
    width: u32,
    reading: &[&str],
    last: bool,
) -> Result<Vec<u8>, Error> {
    let mut args = os(&["-v", "error"]);
    args.extend(os(reading));
    args.push("-i".into());
    args.push(input.as_os_str().to_owned());
    // A smaller picture keeps its size; `reverse` holds the (small) frames and gives the last first.
    let reverse = if last { "reverse," } else { "" };
    let filter = format!("scale='min({width},iw)':-2,{reverse}format=yuvj420p");
    args.extend(os(&[
        "-an",
        "-frames:v",
        "1",
        "-vf",
        &filter,
        "-q:v",
        "5",
        "-f",
        "image2pipe",
        "-c:v",
        "mjpeg",
        "pipe:1",
    ]));
    let mut jpeg = Vec::new();
    run(ffmpeg, args, |bytes| jpeg.extend_from_slice(bytes))?;
    Ok(jpeg)
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// A JPEG `width` pixels wide at most of an image, or of a PDF's first page.
pub fn still(ffmpeg: &Path, input: &Path, width: u32) -> Result<Vec<u8>, Error> {
    let ext = extension(input);
    let img = if ext == "pdf" {
        images::pdf_first_page(input, width)?
    } else if images::FFMPEG_DECODED.contains(&ext.as_str()) {
        // ffmpeg joins a phone photo's tiles, or a picture and its transparency, with a filter
        // graph of its own that takes no filter of ours: it decodes, and the scaling is done here.
        let args = os(&["-v", "error", "-i"])
            .into_iter()
            .chain([input.as_os_str().to_owned()])
            .chain(os(&[
                "-frames:v",
                "1",
                "-f",
                "image2pipe",
                "-c:v",
                "png",
                "pipe:1",
            ]))
            .collect();
        let mut png = Vec::new();
        run(ffmpeg, args, |bytes| png.extend_from_slice(bytes))?;
        image::load_from_memory_with_format(&png, image::ImageFormat::Png)?
    } else {
        images::decode(input, &ext)?
    };
    let small = if img.width() > width {
        img.resize(width, u32::MAX, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut jpeg = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(small.to_rgb8()).write_to(&mut jpeg, image::ImageFormat::Jpeg)?;
    Ok(jpeg.into_inner())
}

/// The arguments of a copy the window can play: H.264 at most 720 tall with AAC stereo in MP4, or
/// AAC alone in M4A, with its index first so it plays while it is read.
pub fn playback_copy_args(input: &Path, output: &Path, sound_only: bool) -> Vec<String> {
    // The default log level, not `-v error`: `run_pass` reads the input's duration from it.
    let mut args = vec!["-y".to_owned(), "-progress".to_owned(), "pipe:1".to_owned()];
    args.extend(["-i".to_owned(), input.to_string_lossy().into_owned()]);
    let streams: &[&str] = if sound_only {
        &["-map", "0:a:0"]
    } else {
        &[
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            // H.264 in 4:2:0 needs an even height; a 4:2:0 picture is what every window plays.
            "-vf",
            "scale=-2:'min(720,ih)',crop=iw:trunc(ih/2)*2",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "28",
        ]
    };
    let sound = [
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        "-ac",
        "2",
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ];
    args.extend(streams.iter().chain(&sound).map(|a| (*a).to_owned()));
    args.push(output.to_string_lossy().into_owned());
    args
}

/// Makes a copy of `input` the window can play at `output`, telling the fraction done. A failed
/// or cancelled copy leaves no file.
pub fn playback_copy(
    ffmpeg: &Path,
    input: &Path,
    output: &Path,
    sound_only: bool,
    cancel: &AtomicBool,
    on_fraction: impl FnMut(f32),
) -> Result<(), Error> {
    if let Some(path) = [input, output].into_iter().find(|p| p.to_str().is_none()) {
        return Err(Error::NonUtf8Path(path.to_path_buf()));
    }
    let pass = ffmpeg::Pass {
        name: "Playback copy",
        args: playback_copy_args(input, output, sound_only),
        file_to_delete: None,
    };
    let result = crate::job::run_pass(ffmpeg, &pass, None, cancel, on_fraction);
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_copy_args_ask_for_a_quick_h264_that_plays_from_the_start() {
        let args = playback_copy_args(Path::new("in.avi"), Path::new("out.mp4"), false);
        for wanted in ["libx264", "ultrafast", "+faststart", "aac", "128k"] {
            assert!(
                args.iter().any(|a| a == wanted),
                "{wanted} missing from {args:?}"
            );
        }
        assert!(args.iter().any(|a| a.contains("min(720,ih)")));
    }

    /// `ffmpeg -hide_banner -i` of a 4K HEVC .mov with AAC stereo, 3 min 42 s long.
    const SAMPLE_MOV: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'Tatil 2026.mov':
  Metadata:
    major_brand     : qt
    minor_version   : 512
    compatible_brands: qt
    encoder         : Lavf63.16.100
  Duration: 00:03:42.00, start: 0.000000, bitrate: 685 kb/s
  Stream #0:0[0x1]: Video: hevc (Rext) (hvc1 / 0x31637668), gbrp(pc, gbr/unknown/unknown, progressive), 3840x2160 [SAR 1:1 DAR 16:9], 537 kb/s, 30 fps, 30 tbr, 15360 tbn (default)
    Metadata:
      handler_name    : VideoHandler
      vendor_id       : FFMP
      encoder         : Lavc63.24.100 libx265
  Stream #0:1[0x2]: Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 103 kb/s (default)
    Metadata:
      handler_name    : SoundHandler
      vendor_id       : [0][0][0][0]
At least one output file must be specified
";

    const SAMPLE_M4A_IN_MP4: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'audio.mp4':
  Metadata:
    major_brand     : isom
    minor_version   : 512
    compatible_brands: isomiso2mp41
    encoder         : Lavf63.16.100
  Duration: 00:00:01.00, start: 0.000000, bitrate: 115 kb/s
  Stream #0:0[0x1](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 103 kb/s (default)
    Metadata:
      handler_name    : SoundHandler
At least one output file must be specified
";

    const SAMPLE_MP3_WITH_COVER: &str = "Input #0, mp3, from 'cover.mp3':
  Duration: 00:00:00.03, start: 0.025056, bitrate: 439 kb/s
  Stream #0:0: Audio: mp3 (mp3float), 44100 Hz, mono, fltp, 64 kb/s, start 0.025057
  Stream #0:1: Video: mjpeg (Baseline), yuvj420p(pc, bt470bg/unknown/unknown), 300x300 [SAR 1:1 DAR 1:1], 90k tbr, 90k tbn, start 0.025056 (attached pic)
";

    const SAMPLE_PHONE_UPRIGHT: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'rot.mp4':
  Duration: 00:00:01.00, start: 0.000000, bitrate: 213 kb/s
  Stream #0:0[0x1](und): Video: h264 (High 4:4:4 Predictive) (avc1 / 0x31637661), yuv444p(progressive), 320x240 [SAR 1:1 DAR 4:3], 205 kb/s, 25 fps, 25 tbr, 12800 tbn (default)
    Metadata:
      handler_name    : VideoHandler
    Side data:
      Display Matrix: rotation of 90.00 degrees
";

    #[test]
    fn probe_reads_duration_size_rate_and_codecs() {
        let f = parse_probe(SAMPLE_MOV);
        assert_eq!(f.duration, Some(222.0));
        assert_eq!((f.width, f.height), (Some(3840), Some(2160)));
        assert_eq!(f.fps, Some(30.0));
        assert_eq!(f.video_codec.as_deref(), Some("hevc"));
        assert_eq!(
            (f.audio_codec.as_deref(), f.audio_channels),
            (Some("aac"), Some(2))
        );
    }

    #[test]
    fn probe_reads_the_overall_bitrate() {
        assert_eq!(parse_probe(SAMPLE_MOV).bitrate_kbps, Some(685));
    }

    /// A phone photo is a grid of tiles that ffmpeg 9 lists as one stream group.
    #[test]
    fn a_tile_grid_is_one_picture() {
        let grid = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'IMG_0001.heic':
  Duration: N/A, start: 0.000000, bitrate: N/A
  Stream group #0:0[0x3f1]: Tile Grid: hevc (Main) (hvc1 / 0x31637668), yuv420p(tv), 2560x1440 (default)";
        let f = parse_probe(grid);
        assert_eq!(
            (f.video_codec.as_deref(), f.width, f.height),
            (Some("hevc"), Some(2560), Some(1440))
        );
    }

    #[test]
    fn probe_of_audio_only_mp4_has_no_video() {
        let f = parse_probe(SAMPLE_M4A_IN_MP4);
        assert_eq!((f.width, f.video_codec), (None, None));
        assert_eq!(f.audio_codec.as_deref(), Some("aac"));
    }

    #[test]
    fn probe_of_an_mp3_with_cover_art_has_no_video() {
        let f = parse_probe(SAMPLE_MP3_WITH_COVER);
        assert_eq!((f.width, f.video_codec), (None, None));
        assert_eq!(f.audio_channels, Some(1));
    }

    #[test]
    fn probe_of_an_upright_phone_video_reads_as_portrait() {
        let f = parse_probe(SAMPLE_PHONE_UPRIGHT);
        assert_eq!((f.width, f.height), (Some(240), Some(320)));
    }

    #[test]
    fn probe_of_an_unreadable_file_knows_nothing() {
        assert_eq!(
            parse_probe("x.bin: Invalid data found when processing input\n"),
            Facts::default()
        );
    }

    #[test]
    fn peaks_take_the_loudest_sample_of_each_bucket() {
        assert_eq!(
            peaks_from_samples(&[0, 16384, -32768, 0], 2),
            vec![0.5, 1.0]
        );
    }

    #[test]
    fn peaks_of_too_few_samples_still_have_the_count() {
        assert_eq!(peaks_from_samples(&[16384], 3).len(), 3);
    }
}

//! The ffmpeg command lines a preset builds. Port of the C# app's `ConversionJob_FFMPEG`
//! (`FillFFMpegArgumentsList` and `ConversionJob_FFMPEG.Converters.cs`).
//!
//! Encoder options are assembled as text exactly like the C# app and then split into arguments,
//! so the two can be compared line by line; file paths are always passed as single arguments.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::fit::{self, Fit};
use crate::preset::{EncodingMode, Preset, Settings, VideoEncodingSpeed};
use crate::{Error, OutputType};

const MP3_METADATA_ARGS: &str = "-id3v2_version 3 -write_id3v1 1";
const AAC_METADATA_ARGS: &str = "-write_apetag 1";
/// Where a measuring pass writes its output: nowhere.
pub(crate) const NULL_DEVICE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

/// GPU encoder for H.264 (mp4, mkv). Other outputs ignore it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HwAccel {
    #[default]
    Off,
    Cuda,
    Amf,
}

/// One ffmpeg run. Gif takes two: a palette, then the gif.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    pub name: &'static str,
    pub args: Vec<String>,
    /// Intermediate file to remove once all passes are done.
    pub file_to_delete: Option<PathBuf>,
}

/// A part of the input to convert: from `start`, `length` seconds long.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Trim {
    pub start: f64,
    pub length: f64,
}

/// What one file's conversion adds to its preset.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Extra {
    pub trim: Option<Trim>,
    /// Bitrates that fit a target size; formats [`fit::offered`] leaves out ignore them.
    pub fit: Option<Fit>,
}

/// A command for ffmpeg that opens no console window: the app is a window, ffmpeg a console program.
pub(crate) fn new_command(exe: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(exe);
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    Command::new(exe)
}

/// `chosen`, else `$MORVIO_FFMPEG`, else an ffmpeg next to this executable, else `ffmpeg` from PATH.
pub fn locate(chosen: Option<PathBuf>) -> PathBuf {
    let exe_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    chosen
        .or_else(|| std::env::var_os("MORVIO_FFMPEG").map(PathBuf::from))
        .or_else(|| {
            let beside = std::env::current_exe().ok()?.with_file_name(exe_name);
            beside.is_file().then_some(beside)
        })
        .unwrap_or_else(|| PathBuf::from("ffmpeg"))
}

/// The ffmpeg passes that convert `input` into `output` with `preset` and this file's `extra`.
/// `temp_dir` holds intermediate files (the gif palette); it must be private to this job.
pub fn passes(
    preset: &Preset,
    input: &Path,
    output: &Path,
    temp_dir: &Path,
    hw: HwAccel,
    extra: Extra,
) -> Result<Vec<Pass>, Error> {
    let s = &preset.settings;
    let input = path_arg(input)?;
    let output = path_arg(output)?;

    if s.enable_ffmpeg_custom_command {
        // A custom command overrides every other setting, the trim too.
        let args = command(
            "",
            &input,
            &Cut::default(),
            &s.ffmpeg_custom_command,
            &output,
        );
        return Ok(vec![Pass {
            name: "Conversion",
            args,
            file_to_delete: None,
        }]);
    }

    let cut = cut_args(extra.trim)?;
    if let Some(fit) = extra.fit
        && fit::offered(preset.output)
    {
        return fit_passes(preset, &input, &output, temp_dir, &cut, fit);
    }
    let conversion = |pre_input: &str, encoder_args: &str| Pass {
        name: "Conversion",
        args: command(pre_input, &input, &cut, encoder_args, &output),
        file_to_delete: None,
    };

    let pass = match preset.output {
        OutputType::Aac => {
            let q = aac_quality(s.audio_bitrate)?;
            conversion(
                "",
                &format!("-c:a aac -q:a {q} {} {AAC_METADATA_ARGS}", channel_args(s)),
            )
        }
        OutputType::Avi => {
            let audio = if s.enable_audio {
                format!(
                    "-c:a libmp3lame -qscale:a {}",
                    mp3_vbr_quality(s.audio_bitrate)?
                )
            } else {
                "-an".to_owned()
            };
            let vf = encapsulate("-vf", &transform_args(preset.output, s, HwAccel::Off));
            let q = 31 - s.video_quality;
            conversion(
                "",
                &format!("-c:v mpeg4 -vtag xvid -qscale:v {q} {audio} {vf} {MP3_METADATA_ARGS}"),
            )
        }
        OutputType::Flac => conversion("", &format!("-compression_level 12 {}", channel_args(s))),
        OutputType::Gif => return gif_passes(preset, s, &input, &output, temp_dir, &cut),
        OutputType::Mp3 => {
            let encoder = match s.audio_encoding_mode {
                EncodingMode::Mp3Vbr => format!(
                    "-codec:a libmp3lame -q:a {} {} {MP3_METADATA_ARGS}",
                    mp3_vbr_quality(s.audio_bitrate)?,
                    channel_args(s)
                ),
                EncodingMode::Mp3Cbr => format!(
                    "-codec:a libmp3lame -b:a {}k {} {MP3_METADATA_ARGS}",
                    s.audio_bitrate,
                    channel_args(s)
                ),
                // The C# app passes no encoder options for other modes; ffmpeg then uses its defaults.
                _ => String::new(),
            };
            conversion("", &encoder)
        }
        OutputType::Mkv | OutputType::Mp4 => {
            let vf = encapsulate("-vf", &transform_args(preset.output, s, hw));
            let audio = if s.enable_audio {
                format!("-c:a aac -qscale:a {}", aac_quality(s.audio_bitrate)?)
            } else {
                "-an".to_owned()
            };
            let qp = 51 - s.video_quality;
            let speed = s.video_encoding_speed;
            let (codec, codec_args, hw_args) = match hw {
                HwAccel::Off => (
                    "libx264",
                    format!("-preset {} -crf {qp}", x264_preset(speed)),
                    "",
                ),
                HwAccel::Cuda => (
                    "h264_nvenc",
                    format!("-preset {} -rc constqp -qp {qp}", nvenc_preset(speed)),
                    "-hwaccel cuda -hwaccel_output_format cuda",
                ),
                HwAccel::Amf => (
                    "h264_amf",
                    format!(
                        "-usage transcoding -quality {} -qp_i {qp} -qp_p {qp} -qp_b {}",
                        amf_quality(speed),
                        (qp + 2).min(51)
                    ),
                    "",
                ),
            };
            conversion(hw_args, &format!("-c:v {codec} {codec_args} {audio} {vf}"))
        }
        OutputType::Ogg => {
            let q = ogg_vbr_quality(s.audio_bitrate)?;
            conversion(
                "",
                &format!("-vn -codec:a libvorbis -qscale:a {q} {}", channel_args(s)),
            )
        }
        OutputType::Ogv => {
            let vf = encapsulate("-vf", &transform_args(preset.output, s, HwAccel::Off));
            let audio = if s.enable_audio {
                format!(
                    "-codec:a libvorbis -qscale:a {}",
                    ogg_vbr_quality(s.audio_bitrate)?
                )
            } else {
                "-an".to_owned()
            };
            conversion(
                "",
                &format!(
                    "-codec:v libtheora -qscale:v {} {audio} {vf}",
                    s.video_quality
                ),
            )
        }
        OutputType::Wav => {
            let codec = wav_codec(s.audio_encoding_mode)?;
            conversion("", &format!("-acodec {codec} {}", channel_args(s)))
        }
        OutputType::Webm => {
            let quality = if s.video_quality == 63 {
                // Maximum quality becomes lossless.
                "-lossless 1".to_owned()
            } else {
                format!("-crf {} -b:v 0", 63 - s.video_quality)
            };
            let vf = encapsulate("-vf", &transform_args(preset.output, s, HwAccel::Off));
            let audio = if s.enable_audio {
                format!(
                    "-c:a libvorbis -qscale:a {}",
                    ogg_vbr_quality(s.audio_bitrate)?
                )
            } else {
                "-an".to_owned()
            };
            conversion("", &format!("-c:v libvpx-vp9 {quality} {audio} {vf}"))
        }
        OutputType::Avif
        | OutputType::Ico
        | OutputType::Jpg
        | OutputType::Pdf
        | OutputType::Png
        | OutputType::Webp => {
            return Err(Error::NotSupportedYet(format!(
                "{} output is not supported yet",
                preset.output.extension()
            )));
        }
    };

    Ok(vec![pass])
}

fn gif_passes(
    preset: &Preset,
    s: &Settings,
    input: &str,
    output: &str,
    temp_dir: &Path,
    cut: &Cut,
) -> Result<Vec<Pass>, Error> {
    // http://blog.pkh.me/p/21-high-quality-gif-with-ffmpeg.html
    let file_name = Path::new(input)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let palette = temp_dir.join(format!("{file_name} - palette.png"));
    let palette_arg = path_arg(&palette)?;

    let mut transform = transform_args(preset.output, s, HwAccel::Off);
    if !transform.is_empty() {
        transform.push(',');
    }
    transform.push_str(&format!("fps={}", s.video_frames_per_second));

    let index_colors = Pass {
        name: "Indexing colors",
        args: command(
            "",
            input,
            cut,
            &format!("-vf \"{transform},palettegen\""),
            &palette_arg,
        ),
        file_to_delete: Some(palette),
    };
    // `-n -progress pipe:1 [-ss S] -i <input> -i <palette> [-t L] -lavfi "...,paletteuse" <output>`
    let mut args = split_args("-n -progress pipe:1");
    args.extend(cut.before_input.iter().cloned());
    args.extend([
        "-i".to_owned(),
        input.to_owned(),
        "-i".to_owned(),
        palette_arg,
    ]);
    args.extend(cut.after_inputs.iter().cloned());
    args.extend(split_args(&format!("-lavfi \"{transform},paletteuse\"")));
    args.push(output.to_owned());
    let gif = Pass {
        name: "Conversion",
        args,
        file_to_delete: None,
    };
    Ok(vec![index_colors, gif])
}

/// Fit to size: sound at a fixed bitrate in one pass; video in two passes at the fitted bitrate, the
/// first only measuring. The GPU setting is ignored: x264 and VP9 make the two-pass files.
fn fit_passes(
    preset: &Preset,
    input: &str,
    output: &str,
    temp_dir: &Path,
    cut: &Cut,
    fit: Fit,
) -> Result<Vec<Pass>, Error> {
    let s = &preset.settings;
    let channels = channel_args(s);
    let audio_kbps = fit.audio_kbps;
    let one_pass = |encoder_args: String| {
        vec![Pass {
            name: "Conversion",
            args: command("", input, cut, &encoder_args, output),
            file_to_delete: None,
        }]
    };
    let (video_codec, audio_codec) = match preset.output {
        OutputType::Mp3 => {
            return Ok(one_pass(format!(
                "-codec:a libmp3lame -b:a {audio_kbps}k {channels} {MP3_METADATA_ARGS}"
            )));
        }
        OutputType::Aac => {
            return Ok(one_pass(format!(
                "-c:a aac -b:a {audio_kbps}k {channels} {AAC_METADATA_ARGS}"
            )));
        }
        OutputType::Ogg => {
            return Ok(one_pass(format!(
                "-vn -codec:a libvorbis -b:a {audio_kbps}k {channels}"
            )));
        }
        OutputType::Webm => ("libvpx-vp9", "libvorbis"),
        _ => ("libx264", "aac"),
    };
    let audio = if audio_kbps > 0 {
        format!("-c:a {audio_codec} -b:a {audio_kbps}k {channels}")
    } else {
        "-an".to_owned()
    };
    if fit.video_kbps == 0 {
        // Sound alone in a video format.
        return Ok(one_pass(format!("-vn {audio}")));
    }
    let speed = match preset.output {
        OutputType::Webm => String::new(),
        _ => format!("-preset {}", x264_preset(s.video_encoding_speed)),
    };
    let video = format!("-c:v {video_codec} {speed} -b:v {}k", fit.video_kbps);
    let vf = encapsulate("-vf", &transform_args(preset.output, s, HwAccel::Off));
    let log = path_arg(&temp_dir.join("fit"))?;
    let pass = |number: &str, overwrite: &str, rest: &str, target: &str| {
        let mut args = split_args(&format!("{overwrite} -progress pipe:1"));
        args.extend(cut.before_input.iter().cloned());
        args.extend(["-i".to_owned(), input.to_owned()]);
        args.extend(cut.after_inputs.iter().cloned());
        args.extend(split_args(&video));
        args.extend(["-pass", number, "-passlogfile"].map(str::to_owned));
        args.push(log.clone());
        args.extend(split_args(rest));
        args.push(target.to_owned());
        args
    };
    Ok(vec![
        Pass {
            name: "Measuring",
            // `-y`: the null device always exists.
            args: pass("1", "-y", &format!("-an {vf} -f null"), NULL_DEVICE),
            file_to_delete: None,
        },
        Pass {
            name: "Conversion",
            args: pass("2", "-n", &format!("{audio} {vf}"), output),
            file_to_delete: None,
        },
    ])
}

/// The arguments of a trim: `-ss START` seeks before the input is read, and `-t LENGTH` after the
/// inputs limits the output (`-to` would count from the cut point once `-ss` comes first).
#[derive(Default)]
struct Cut {
    before_input: Vec<String>,
    after_inputs: Vec<String>,
}

fn cut_args(trim: Option<Trim>) -> Result<Cut, Error> {
    let Some(Trim { start, length }) = trim else {
        return Ok(Cut::default());
    };
    if !(start.is_finite() && start >= 0.0) {
        return Err(invalid("trim start", start));
    }
    if !(length.is_finite() && length > 0.0) {
        return Err(invalid("trim length", length));
    }
    Ok(Cut {
        before_input: vec!["-ss".to_owned(), format!("{start:.3}")],
        after_inputs: vec!["-t".to_owned(), format!("{length:.3}")],
    })
}

/// `-n -progress pipe:1 {pre_input} [-ss S] -i <input> [-t L] {encoder_args} <output>`, as the C#
/// app builds it apart from the trim.
fn command(
    pre_input: &str,
    input: &str,
    cut: &Cut,
    encoder_args: &str,
    output: &str,
) -> Vec<String> {
    let mut args = split_args("-n -progress pipe:1");
    args.extend(split_args(pre_input));
    args.extend(cut.before_input.iter().cloned());
    args.extend(["-i".to_owned(), input.to_owned()]);
    args.extend(cut.after_inputs.iter().cloned());
    args.extend(split_args(encoder_args));
    args.push(output.to_owned());
    args
}

fn path_arg(path: &Path) -> Result<String, Error> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::NonUtf8Path(path.to_path_buf()))
}

fn encapsulate(option: &str, args: &str) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!("{option} \"{args}\"")
    }
}

fn channel_args(s: &Settings) -> String {
    if s.audio_channel_count > 0 {
        format!("-ac {}", s.audio_channel_count)
    } else {
        String::new()
    }
}

/// The `-vf` filter chain: scale, rotation and, for H.264, yuv420p.
fn transform_args(output: OutputType, s: &Settings, hw: HwAccel) -> String {
    let h264 = matches!(output, OutputType::Mkv | OutputType::Mp4);
    let scale = dotnet_format(s.video_scale);
    let mut filters = Vec::new();

    if s.video_max_height > 0 {
        // Not in the C# app: the width keeps the aspect, both sides stay even (H.264 needs it), and
        // a smaller video is not enlarged.
        let size = format!("-2:'trunc(min(ih,{})/2)*2'", s.video_max_height);
        filters.push(match (h264, hw) {
            (true, HwAccel::Cuda) => format!("scale_cuda={size}:format=yuv420p"),
            _ => format!("scale={size}"),
        });
    } else if h264 {
        // H.264 needs even frame sizes.
        filters.push(match hw {
            HwAccel::Cuda => {
                format!("scale_cuda=trunc(iw*{scale}/2)*2:trunc(ih*{scale}/2)*2:format=yuv420p")
            }
            _ => format!("scale=trunc(iw*{scale}/2)*2:trunc(ih*{scale}/2)*2"),
        });
    } else if (s.video_scale - 1.0).abs() >= 0.005 {
        filters.push(format!("scale=iw*{scale}:ih*{scale}"));
    }

    let rotation = s.video_rotation;
    if (rotation - 90.0).abs() <= 0.05 {
        filters.push("transpose=2".to_owned());
    } else if (rotation - 180.0).abs() <= 0.05 {
        filters.push("vflip,hflip".to_owned());
    } else if (rotation - 270.0).abs() <= 0.05 {
        filters.push("transpose=1".to_owned());
    }
    // Other angles are ignored, as in the C# app.

    if h264 && hw != HwAccel::Cuda {
        // yuv420p for players that support nothing else; scale_cuda already sets it.
        filters.push("format=yuv420p".to_owned());
    }
    if output == OutputType::Webm {
        // Not in the C# app: from a gif, ffmpeg 9 picks gbrap frames, which the VP9 encoder rejects.
        filters.push("format=yuv420p".to_owned());
    }

    filters.join(",")
}

/// Formats like .NET's `float.ToString("#.##")`: up to two decimals, no trailing zeros,
/// no leading zero (`0.5` -> `.5`, `1` -> `1`, `0` -> empty).
fn dotnet_format(value: f32) -> String {
    let rounded = (f64::from(value) * 100.0).round() / 100.0;
    if rounded == 0.0 {
        return String::new();
    }

    let text = format!("{rounded:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    match text.strip_prefix("-0.") {
        Some(rest) => format!("-.{rest}"),
        None => text
            .strip_prefix("0.")
            .map_or_else(|| text.to_owned(), |rest| format!(".{rest}")),
    }
}

/// Splits a command line the way the Windows C runtime does for ffmpeg: whitespace separates
/// arguments, double quotes group them, and backslashes only escape a following quote.
pub fn split_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut quoted = false;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut count = 1;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    count += 1;
                }
                if chars.peek() == Some(&'"') {
                    current.extend(std::iter::repeat_n('\\', count / 2));
                    if count % 2 == 1 {
                        current.push('"');
                        chars.next();
                    }
                } else {
                    current.extend(std::iter::repeat_n('\\', count));
                }
                in_arg = true;
            }
            '"' => {
                if quoted && chars.peek() == Some(&'"') {
                    current.push('"');
                    chars.next();
                } else {
                    quoted = !quoted;
                }
                in_arg = true;
            }
            c if c.is_whitespace() && !quoted => {
                if in_arg {
                    args.push(std::mem::take(&mut current));
                    in_arg = false;
                }
            }
            c => {
                current.push(c);
                in_arg = true;
            }
        }
    }

    if in_arg {
        args.push(current);
    }
    args
}

fn invalid(setting: &'static str, value: impl ToString) -> Error {
    Error::InvalidSetting {
        setting,
        value: value.to_string(),
    }
}

// https://trac.ffmpeg.org/wiki/Encode/MP3
fn mp3_vbr_quality(bitrate: i32) -> Result<i32, Error> {
    Ok(match bitrate {
        245 => 0,
        225 => 1,
        190 => 2,
        175 => 3,
        165 => 4,
        130 => 5,
        115 => 6,
        100 => 7,
        85 => 8,
        65 => 9,
        _ => return Err(invalid("audio_bitrate", bitrate)),
    })
}

// http://wiki.hydrogenaud.io/index.php?title=Recommended_Ogg_Vorbis
fn ogg_vbr_quality(bitrate: i32) -> Result<i32, Error> {
    Ok(match bitrate {
        500 => 10,
        320 => 9,
        256 => 8,
        224 => 7,
        192 => 6,
        160 => 5,
        128 => 4,
        112 => 3,
        96 => 2,
        80 => 1,
        64 => 0,
        48 => -1,
        32 => -2,
        _ => return Err(invalid("audio_bitrate", bitrate)),
    })
}

// Measured by the C# app's author, see its Resources/FFMPEG retro engineering.ods.
fn aac_quality(bitrate: i32) -> Result<&'static str, Error> {
    Ok(match bitrate {
        460 => "3.9",
        340 => "3",
        256 => "2.2",
        224 => "1.9",
        192 => "1.6",
        155 => "1.3",
        128 => "1",
        112 => "0.9",
        96 => "0.75",
        80 => "0.6",
        64 => "0.45",
        48 => "0.3",
        32 => "0.2",
        16 => "0.1",
        _ => return Err(invalid("audio_bitrate", bitrate)),
    })
}

fn wav_codec(mode: EncodingMode) -> Result<&'static str, Error> {
    Ok(match mode {
        EncodingMode::Wav8 => "pcm_s8le",
        EncodingMode::Wav16 => "pcm_s16le",
        EncodingMode::Wav24 => "pcm_s24le",
        EncodingMode::Wav32 => "pcm_s32le",
        other => return Err(invalid("audio_encoding_mode", format!("{other:?}"))),
    })
}

fn x264_preset(speed: VideoEncodingSpeed) -> &'static str {
    match speed {
        VideoEncodingSpeed::UltraFast => "ultrafast",
        VideoEncodingSpeed::SuperFast => "superfast",
        VideoEncodingSpeed::VeryFast => "veryfast",
        VideoEncodingSpeed::Faster => "faster",
        VideoEncodingSpeed::Fast => "fast",
        VideoEncodingSpeed::Medium => "medium",
        VideoEncodingSpeed::Slow => "slow",
        VideoEncodingSpeed::Slower => "slower",
        VideoEncodingSpeed::VerySlow => "veryslow",
    }
}

fn nvenc_preset(speed: VideoEncodingSpeed) -> &'static str {
    match speed {
        VideoEncodingSpeed::UltraFast => "p1",
        VideoEncodingSpeed::SuperFast => "p2",
        VideoEncodingSpeed::VeryFast => "p3",
        VideoEncodingSpeed::Faster | VideoEncodingSpeed::Fast | VideoEncodingSpeed::Medium => "p4",
        VideoEncodingSpeed::Slow => "p5",
        VideoEncodingSpeed::Slower => "p6",
        VideoEncodingSpeed::VerySlow => "p7",
    }
}

fn amf_quality(speed: VideoEncodingSpeed) -> &'static str {
    match speed {
        VideoEncodingSpeed::UltraFast
        | VideoEncodingSpeed::SuperFast
        | VideoEncodingSpeed::VeryFast
        | VideoEncodingSpeed::Faster
        | VideoEncodingSpeed::Fast => "speed",
        VideoEncodingSpeed::Medium | VideoEncodingSpeed::Slow => "balanced",
        VideoEncodingSpeed::Slower | VideoEncodingSpeed::VerySlow => "quality",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(output: OutputType) -> Preset {
        crate::preset::defaults()
            .unwrap()
            .into_iter()
            .find(|p| p.output == output)
            .unwrap()
    }

    fn trimmed(output: OutputType, start: f64, length: f64) -> Result<Vec<Pass>, Error> {
        let extra = Extra {
            trim: Some(Trim { start, length }),
            ..Extra::default()
        };
        let input = Path::new("/videos/Tatil.mov");
        let output_path = Path::new("/videos/Tatil.out");
        passes(
            &preset(output),
            input,
            output_path,
            Path::new("/tmp/job"),
            HwAccel::Off,
            extra,
        )
    }

    #[test]
    fn trim_seeks_before_the_input_and_limits_the_length_after_it() {
        let args = &trimmed(OutputType::Mp4, 12.5, 198.0).unwrap()[0].args;
        let i = args.iter().position(|a| a == "-i").unwrap();
        assert_eq!(&args[i - 2..i], ["-ss", "12.500"]);
        assert_eq!(&args[i + 2..i + 4], ["-t", "198.000"]);
    }

    #[test]
    fn trim_applies_to_both_gif_passes() {
        let passes = trimmed(OutputType::Gif, 1.0, 2.0).unwrap();
        for pass in &passes {
            let i = pass.args.iter().position(|a| a == "-i").unwrap();
            assert_eq!(&pass.args[i - 2..i], ["-ss", "1.000"], "{}", pass.name);
            assert!(
                pass.args.windows(2).any(|w| w == ["-t", "2.000"]),
                "{}",
                pass.name
            );
        }
    }

    #[test]
    fn trim_length_comes_after_every_input() {
        // An option before `-i` applies to that input: `-t` before the palette would cut the palette.
        let gif = &trimmed(OutputType::Gif, 1.0, 2.0).unwrap()[1].args;
        let last_input = gif.iter().rposition(|a| a == "-i").unwrap();
        let t = gif.iter().position(|a| a == "-t").unwrap();
        assert!(t > last_input + 1, "{gif:?}");
    }

    #[test]
    fn trim_with_no_length_is_refused() {
        assert!(matches!(
            trimmed(OutputType::Mp4, 5.0, 0.0),
            Err(Error::InvalidSetting { .. })
        ));
    }

    #[test]
    fn trim_before_the_start_is_refused() {
        assert!(matches!(
            trimmed(OutputType::Mp3, -1.0, 4.0),
            Err(Error::InvalidSetting { .. })
        ));
    }

    fn fitted(output: OutputType, hw: HwAccel, audio_kbps: u32) -> Vec<Pass> {
        let extra = Extra {
            fit: Some(Fit {
                video_kbps: 851,
                audio_kbps,
            }),
            ..Extra::default()
        };
        let input = Path::new("/videos/Tatil.mov");
        passes(
            &preset(output),
            input,
            Path::new("/videos/Tatil.mp4"),
            Path::new("/tmp/job"),
            hw,
            extra,
        )
        .unwrap()
    }

    #[test]
    fn fit_mp4_makes_two_x264_passes() {
        let passes = fitted(OutputType::Mp4, HwAccel::Off, 128);
        assert_eq!(passes.len(), 2);
        let first = &passes[0].args;
        assert!(first.windows(2).any(|w| w == ["-pass", "1"]), "{first:?}");
        assert!(first.iter().any(|a| a == "-an"), "{first:?}");
        assert!(first.windows(2).any(|w| w == ["-f", "null"]), "{first:?}");
        assert_eq!(first.last().unwrap(), NULL_DEVICE);
        let second = &passes[1].args;
        for pair in [
            ["-pass", "2"],
            ["-b:v", "851k"],
            ["-c:a", "aac"],
            ["-b:a", "128k"],
        ] {
            assert!(
                second.windows(2).any(|w| w == pair),
                "{pair:?} in {second:?}"
            );
        }
        assert_eq!(second.last().unwrap(), "/videos/Tatil.mp4");
    }

    #[test]
    fn fit_ignores_the_gpu_setting() {
        for pass in fitted(OutputType::Mp4, HwAccel::Cuda, 128) {
            assert!(
                pass.args.windows(2).any(|w| w == ["-c:v", "libx264"]),
                "{:?}",
                pass.args
            );
            assert!(
                !pass.args.iter().any(|a| a.contains("cuda")),
                "{:?}",
                pass.args
            );
        }
    }

    #[test]
    fn fit_without_sound_drops_the_audio_track() {
        let second = &fitted(OutputType::Mp4, HwAccel::Off, 0)[1].args;
        assert!(second.iter().any(|a| a == "-an"), "{second:?}");
    }

    #[test]
    fn fit_keeps_both_passes_logs_in_the_job_folder() {
        for pass in fitted(OutputType::Webm, HwAccel::Off, 96) {
            let log = pass.args.iter().position(|a| a == "-passlogfile").unwrap();
            assert!(
                pass.args[log + 1].starts_with("/tmp/job"),
                "{:?}",
                pass.args
            );
        }
    }

    #[test]
    fn fit_audio_uses_a_fixed_bitrate() {
        let passes = fitted(OutputType::Mp3, HwAccel::Off, 129);
        assert_eq!(passes.len(), 1);
        assert!(
            passes[0].args.windows(2).any(|w| w == ["-b:a", "129k"]),
            "{:?}",
            passes[0].args
        );
        assert!(
            !passes[0].args.iter().any(|a| a == "-q:a"),
            "{:?}",
            passes[0].args
        );
    }

    #[test]
    fn no_trim_adds_no_arguments() {
        let input = Path::new("/videos/Tatil.mov");
        let args = &passes(
            &preset(OutputType::Mp4),
            input,
            Path::new("/o.mp4"),
            Path::new("/t"),
            HwAccel::Off,
            Extra::default(),
        )
        .unwrap()[0]
            .args;
        assert!(!args.iter().any(|a| a == "-ss" || a == "-t"));
    }

    #[test]
    fn split_args_groups_quoted_text_and_drops_extra_spaces() {
        assert_eq!(
            split_args(" -vf \"a=1, b\"  -an "),
            ["-vf", "a=1, b", "-an"]
        );
    }

    #[test]
    fn split_args_keeps_backslashes_unless_they_escape_a_quote() {
        assert_eq!(
            split_args(r#"C:\x\y "a\"b" "c\\""#),
            [r"C:\x\y", "a\"b", r"c\"]
        );
    }

    #[test]
    fn split_args_keeps_empty_quoted_argument() {
        assert_eq!(split_args("a \"\" b"), ["a", "", "b"]);
    }

    #[test]
    fn dotnet_format_matches_hash_dot_hash_hash() {
        let formatted: Vec<String> = [1.0, 0.5, 0.25, 0.75, 1.5, 0.0, 2.333, -0.5]
            .map(dotnet_format)
            .into();
        assert_eq!(
            formatted,
            ["1", ".5", ".25", ".75", "1.5", "", "2.33", "-.5"]
        );
    }
}

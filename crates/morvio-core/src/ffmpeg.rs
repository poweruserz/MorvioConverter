//! The ffmpeg command lines a preset builds. Port of the C# app's `ConversionJob_FFMPEG`
//! (`FillFFMpegArgumentsList` and `ConversionJob_FFMPEG.Converters.cs`).
//!
//! Encoder options are assembled as text exactly like the C# app and then split into arguments,
//! so the two can be compared line by line; file paths are always passed as single arguments.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::preset::{EncodingMode, Preset, Settings, VideoEncodingSpeed};
use crate::{Error, OutputType};

const MP3_METADATA_ARGS: &str = "-id3v2_version 3 -write_id3v1 1";
const AAC_METADATA_ARGS: &str = "-write_apetag 1";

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

/// The ffmpeg passes that convert `input` into `output` with `preset`.
/// `temp_dir` holds intermediate files (the gif palette); it must be private to this job.
/// `chosen`, else `$MORVIO_FFMPEG`, else an ffmpeg next to this executable, else `ffmpeg` from PATH.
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

pub fn passes(
    preset: &Preset,
    input: &Path,
    output: &Path,
    temp_dir: &Path,
    hw: HwAccel,
) -> Result<Vec<Pass>, Error> {
    let s = &preset.settings;
    let input = path_arg(input)?;
    let output = path_arg(output)?;
    let conversion = |pre_input: &str, encoder_args: &str| Pass {
        name: "Conversion",
        args: command(pre_input, &input, encoder_args, &output),
        file_to_delete: None,
    };

    if s.enable_ffmpeg_custom_command {
        // A custom command overrides every other setting.
        return Ok(vec![conversion("", &s.ffmpeg_custom_command)]);
    }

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
        OutputType::Gif => return gif_passes(preset, s, &input, &output, temp_dir),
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
            &format!("-vf \"{transform},palettegen\""),
            &palette_arg,
        ),
        file_to_delete: Some(palette),
    };
    // `-n -progress pipe:1 -i <input> -i <palette> -lavfi "...,paletteuse" <output>`
    let mut args = split_args("-n -progress pipe:1");
    args.extend([
        "-i".to_owned(),
        input.to_owned(),
        "-i".to_owned(),
        palette_arg,
    ]);
    args.extend(split_args(&format!("-lavfi \"{transform},paletteuse\"")));
    args.push(output.to_owned());
    let gif = Pass {
        name: "Conversion",
        args,
        file_to_delete: None,
    };
    Ok(vec![index_colors, gif])
}

/// `-n -progress pipe:1 {pre_input} -i <input> {encoder_args} <output>`, as the C# app builds it.
fn command(pre_input: &str, input: &str, encoder_args: &str, output: &str) -> Vec<String> {
    let mut args = split_args("-n -progress pipe:1");
    args.extend(split_args(pre_input));
    args.extend(["-i".to_owned(), input.to_owned()]);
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

    if h264 {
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

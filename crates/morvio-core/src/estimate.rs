//! The size a conversion will likely have, shown before converting.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::ffmpeg::{self, Extra, HwAccel, Trim};
use crate::media::Facts;
use crate::{Error, OutputType, Preset, fit, job};

/// A video is measured at three points of the kept part, a few seconds at each.
const SAMPLE_AT: [f64; 3] = [0.25, 0.5, 0.75];
const SAMPLE_SECONDS: f64 = 2.0;

/// The likely size in bytes of converting `input` (with `facts`) with `preset`, or None when there
/// is no good guess (PDFs, custom commands). A target size is the estimate, once it is known to fit.
/// Sound at a bitrate is bitrate times length; an image is converted; a video is converted at three
/// short samples and scaled to its length. Encoders run on the CPU, whatever the GPU setting.
pub fn estimate(
    ffmpeg: &Path,
    preset: &Preset,
    input: &Path,
    facts: &Facts,
    trim: Option<Trim>,
    cancel: &AtomicBool,
) -> Result<Option<u64>, Error> {
    let s = &preset.settings;
    // A PDF's pages are separate outputs; a custom command's output is anyone's guess.
    if s.enable_ffmpeg_custom_command || preset.output == OutputType::Pdf || facts.pages.is_some() {
        return Ok(None);
    }
    let (start, length) = match (trim, facts.duration) {
        (Some(trim), _) => (trim.start, trim.length),
        (None, duration) => (0.0, duration.unwrap_or(0.0)),
    };
    if fit::wanted(preset) {
        fit::for_file(preset, facts, length)?;
        return Ok(Some(s.target_size));
    }
    match preset.output {
        OutputType::Mp3 | OutputType::Aac | OutputType::Ogg => {
            // 1 kb/s is 125 bytes a second.
            let kbps = f64::from(s.audio_bitrate.max(0));
            Ok((facts.audio_codec.is_some() && length > 0.0)
                .then_some((kbps * 125.0 * length) as u64))
        }
        OutputType::Avif
        | OutputType::Ico
        | OutputType::Jpg
        | OutputType::Png
        | OutputType::Webp => converted(ffmpeg, preset, input, cancel).map(Some),
        // A still image made into a gif, or a short clip: converted whole.
        _ if facts.duration.is_none() => converted(ffmpeg, preset, input, cancel).map(Some),
        _ if length <= SAMPLE_SECONDS * SAMPLE_AT.len() as f64 => {
            sampled(ffmpeg, preset, input, &[Trim { start, length }], cancel).map(Some)
        }
        _ => {
            let samples = SAMPLE_AT.map(|share| Trim {
                start: start + length * share - SAMPLE_SECONDS / 2.0,
                length: SAMPLE_SECONDS,
            });
            let bytes = sampled(ffmpeg, preset, input, &samples, cancel)?;
            Ok(Some(
                (bytes as f64 * length / (SAMPLE_SECONDS * samples.len() as f64)) as u64,
            ))
        }
    }
}

/// The size of the whole conversion, made in a private folder that is removed after.
fn converted(
    ffmpeg: &Path,
    preset: &Preset,
    input: &Path,
    cancel: &AtomicBool,
) -> Result<u64, Error> {
    in_private_folder(|folder| {
        let output = folder.join(format!("estimate.{}", preset.output.extension()));
        job::convert(
            ffmpeg,
            preset,
            input,
            std::slice::from_ref(&output),
            HwAccel::Off,
            None,
            cancel,
            |_, _| {},
        )?;
        Ok(fs::metadata(&output)?.len())
    })
}

/// The total size of converting each of `parts` of the input.
fn sampled(
    ffmpeg: &Path,
    preset: &Preset,
    input: &Path,
    parts: &[Trim],
    cancel: &AtomicBool,
) -> Result<u64, Error> {
    in_private_folder(|folder| {
        let mut total = 0;
        for (index, &part) in parts.iter().enumerate() {
            let output: PathBuf =
                folder.join(format!("sample {index}.{}", preset.output.extension()));
            let extra = Extra {
                trim: Some(part),
                fit: None,
            };
            for pass in ffmpeg::passes(preset, input, &output, folder, HwAccel::Off, extra)? {
                job::run_pass(ffmpeg, &pass, None, cancel, |_| {})?;
            }
            total += fs::metadata(&output)?.len();
        }
        Ok(total)
    })
}

fn in_private_folder<T>(work: impl FnOnce(&Path) -> Result<T, Error>) -> Result<T, Error> {
    let folder = job::private_temp_dir()?;
    let result = work(&folder);
    let _ = fs::remove_dir_all(&folder);
    result
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::ffmpeg::Trim;
    use crate::media::Facts;
    use crate::{OutputType, Preset, preset};

    fn recipe(output: OutputType) -> Preset {
        preset::defaults()
            .unwrap()
            .into_iter()
            .find(|p| p.output == output)
            .unwrap()
    }

    fn song(seconds: f64) -> Facts {
        Facts {
            duration: Some(seconds),
            audio_codec: Some("pcm_s16le".to_owned()),
            audio_channels: Some(2),
            ..Facts::default()
        }
    }

    fn video(seconds: f64) -> Facts {
        Facts {
            duration: Some(seconds),
            width: Some(1280),
            height: Some(720),
            video_codec: Some("h264".to_owned()),
            audio_codec: Some("aac".to_owned()),
            ..Facts::default()
        }
    }

    /// No ffmpeg runs for these: a missing program would fail the test.
    fn guess(preset: &Preset, facts: &Facts, trim: Option<Trim>) -> Result<Option<u64>, Error> {
        let nowhere = Path::new("no-ffmpeg-here");
        estimate(
            nowhere,
            preset,
            Path::new("x.wav"),
            facts,
            trim,
            &AtomicBool::new(false),
        )
    }

    #[test]
    fn audio_estimate_is_bitrate_times_length() {
        let mut mp3 = recipe(OutputType::Mp3);
        mp3.settings.audio_bitrate = 192;
        assert_eq!(guess(&mp3, &song(300.0), None).unwrap(), Some(7_200_000));
    }

    #[test]
    fn audio_estimate_counts_only_the_trim() {
        let mut mp3 = recipe(OutputType::Mp3);
        mp3.settings.audio_bitrate = 192;
        let trim = Trim {
            start: 10.0,
            length: 30.0,
        };
        assert_eq!(
            guess(&mp3, &song(300.0), Some(trim)).unwrap(),
            Some(720_000)
        );
    }

    #[test]
    fn fit_estimate_is_the_target() {
        let mut mp4 = recipe(OutputType::Mp4);
        mp4.settings.target_size = 5_000_000;
        assert_eq!(guess(&mp4, &video(40.0), None).unwrap(), Some(5_000_000));
    }

    #[test]
    fn a_target_too_small_is_refused_before_converting() {
        let mut mp4 = recipe(OutputType::Mp4);
        mp4.settings.target_size = 100_000;
        assert!(matches!(
            guess(&mp4, &video(600.0), None),
            Err(Error::FitImpossible { .. })
        ));
    }

    #[test]
    fn a_pdf_has_no_estimate() {
        let pdf = recipe(OutputType::Pdf);
        let page = Facts {
            pages: Some(1),
            ..Facts::default()
        };
        assert_eq!(guess(&pdf, &page, None).unwrap(), None);
    }
}

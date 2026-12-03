//! Fit to size: the bitrates that make a file of a given length come out under a target size.

use crate::media::Facts;
use crate::{Error, OutputType, Preset};

/// Bitrates in kilobits (1000 bits) a second. `audio_kbps` 0 means no sound track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    pub video_kbps: u32,
    pub audio_kbps: u32,
}

/// The share of the target the streams may use; the rest is left for the container's own bytes.
pub const SAFETY: f64 = 0.97;

/// Below this a picture breaks up into blocks, so a target that leaves less is refused.
const MIN_VIDEO_KBPS: u32 = 150;
/// Below this sound is mostly noise.
const MIN_AUDIO_KBPS: u32 = 32;

/// Whether `output` has a bitrate to fit: video and lossy audio formats.
pub fn offered(output: OutputType) -> bool {
    matches!(
        output,
        OutputType::Mp4
            | OutputType::Mkv
            | OutputType::Webm
            | OutputType::Mp3
            | OutputType::Aac
            | OutputType::Ogg
    )
}

/// Whether `preset` asks for a target size its format can fit.
pub fn wanted(preset: &Preset) -> bool {
    let s = &preset.settings;
    s.target_size > 0 && !s.enable_ffmpeg_custom_command && offered(preset.output)
}

/// The bitrates that fit `length` seconds of a file with `facts` into the target of `preset`:
/// the picture if the format keeps one, and the sound at the recipe's bitrate if it is kept. The
/// picture never gets more than the whole source had, so a small file is not inflated to the target.
pub fn for_file(preset: &Preset, facts: &Facts, length: f64) -> Result<Fit, Error> {
    let s = &preset.settings;
    let video_output = matches!(
        preset.output,
        OutputType::Mp4 | OutputType::Mkv | OutputType::Webm
    );
    let has_video = video_output && facts.video_codec.is_some();
    let sound = facts.audio_codec.is_some() && (!video_output || s.enable_audio);
    let audio_kbps = sound.then(|| u32::try_from(s.audio_bitrate).unwrap_or(0));
    let mut fit = bitrates(s.target_size, length, has_video, audio_kbps)?;
    if let Some(source_kbps) = facts.bitrate_kbps {
        fit.video_kbps = fit.video_kbps.min(source_kbps.max(MIN_VIDEO_KBPS));
    }
    Ok(fit)
}

/// The bitrates that fit `duration` seconds into `target_bytes`. A video gets what the sound at
/// `audio_kbps` (the recipe's, None without sound) leaves; sound alone is lowered to fit, never raised.
pub fn bitrates(
    target_bytes: u64,
    duration: f64,
    has_video: bool,
    audio_kbps: Option<u32>,
) -> Result<Fit, Error> {
    if !(duration.is_finite() && duration > 0.0) {
        return Err(Error::Probe("the file has no length to fit".to_owned()));
    }
    let total_kbps = target_bytes as f64 * 8.0 * SAFETY / duration / 1000.0;
    let refuse = |kbps: u32| Error::FitImpossible {
        needed_bytes: (f64::from(kbps) * 1000.0 * duration / 8.0 / SAFETY).ceil() as u64,
    };
    if has_video {
        let audio_kbps = audio_kbps.unwrap_or(0);
        let video_kbps = total_kbps - f64::from(audio_kbps);
        if video_kbps < f64::from(MIN_VIDEO_KBPS) {
            return Err(refuse(MIN_VIDEO_KBPS + audio_kbps));
        }
        return Ok(Fit {
            video_kbps: video_kbps as u32,
            audio_kbps,
        });
    }
    let Some(recipe_kbps) = audio_kbps else {
        return Err(Error::Probe(
            "the file has no sound or picture to fit".to_owned(),
        ));
    };
    let audio_kbps = total_kbps.min(f64::from(recipe_kbps));
    if audio_kbps < f64::from(MIN_AUDIO_KBPS) {
        return Err(refuse(MIN_AUDIO_KBPS));
    }
    Ok(Fit {
        video_kbps: 0,
        audio_kbps: audio_kbps as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_source_is_not_inflated() {
        let mut mp4 = crate::preset::defaults()
            .unwrap()
            .into_iter()
            .find(|p| p.output == OutputType::Mp4)
            .unwrap();
        mp4.settings.target_size = 25_000_000;
        let clip = Facts {
            duration: Some(10.0),
            video_codec: Some("h264".to_owned()),
            bitrate_kbps: Some(1600),
            ..Facts::default()
        };
        let fit = for_file(&mp4, &clip, 10.0).unwrap();
        assert!(fit.video_kbps <= 1600, "{fit:?}");
    }

    #[test]
    fn video_gets_what_is_left_after_the_sound() {
        assert_eq!(
            bitrates(25_000_000, 198.0, true, Some(128)).unwrap(),
            Fit {
                video_kbps: 851,
                audio_kbps: 128
            }
        );
    }

    #[test]
    fn a_target_too_small_for_the_length_is_refused() {
        assert!(matches!(
            bitrates(1_000_000, 600.0, true, Some(128)),
            Err(Error::FitImpossible { .. })
        ));
    }

    #[test]
    fn a_video_under_150_kbps_is_refused() {
        // 10 MB over 600 s is about 129 kb/s in all, under the floor even without sound.
        assert!(matches!(
            bitrates(10_000_000, 600.0, true, None),
            Err(Error::FitImpossible { .. })
        ));
    }

    #[test]
    fn audio_never_goes_above_the_recipe_bitrate() {
        assert_eq!(
            bitrates(50_000_000, 300.0, false, Some(192)).unwrap(),
            Fit {
                video_kbps: 0,
                audio_kbps: 192
            }
        );
    }

    #[test]
    fn audio_shrinks_to_fit() {
        assert_eq!(
            bitrates(5_000_000, 300.0, false, Some(192)).unwrap(),
            Fit {
                video_kbps: 0,
                audio_kbps: 129
            }
        );
    }

    #[test]
    fn a_video_without_sound_gets_it_all() {
        assert_eq!(
            bitrates(25_000_000, 198.0, true, None).unwrap(),
            Fit {
                video_kbps: 979,
                audio_kbps: 0
            }
        );
    }

    #[test]
    fn the_refusal_names_a_size_that_would_work() {
        let Err(Error::FitImpossible { needed_bytes }) =
            bitrates(1_000_000, 600.0, true, Some(128))
        else {
            panic!("refused");
        };
        assert!(
            bitrates(needed_bytes, 600.0, true, Some(128)).is_ok(),
            "{needed_bytes}"
        );
    }

    #[test]
    fn a_file_without_length_is_refused() {
        assert!(bitrates(1_000_000, 0.0, true, Some(128)).is_err());
    }

    #[test]
    fn fit_is_offered_for_formats_with_a_bitrate() {
        let offered: Vec<_> = [
            OutputType::Mp4,
            OutputType::Mkv,
            OutputType::Webm,
            OutputType::Mp3,
            OutputType::Aac,
            OutputType::Ogg,
            OutputType::Gif,
            OutputType::Avi,
            OutputType::Wav,
            OutputType::Flac,
            OutputType::Png,
        ]
        .into_iter()
        .filter(|&output| offered(output))
        .collect();
        assert_eq!(
            offered,
            [
                OutputType::Mp4,
                OutputType::Mkv,
                OutputType::Webm,
                OutputType::Mp3,
                OutputType::Aac,
                OutputType::Ogg
            ]
        );
    }
}

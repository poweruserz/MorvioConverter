//! Fit to size: the bitrates that make a file of a given length come out under a target size.

use crate::{Error, OutputType};

/// Bitrates in kilobits (1000 bits) a second. `audio_kbps` 0 means no sound track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    pub video_kbps: u32,
    pub audio_kbps: u32,
}

/// The share of the target the streams may use; the rest is left for the container's own bytes.
pub const SAFETY: f64 = 0.97;

/// Below this a picture breaks up into blocks, so a target that leaves less is refused.
const MIN_VIDEO_KBPS: u32 = 100;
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

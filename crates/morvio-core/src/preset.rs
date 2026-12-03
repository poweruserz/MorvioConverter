//! Conversion presets, as stored in TOML (`presets/default.toml` ships the defaults).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Error;

const DEFAULT_PRESETS: &str = include_str!("../presets/default.toml");

/// The file type a preset produces; its lowercase name is the output file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputType {
    Aac,
    Avi,
    Avif,
    Flac,
    Gif,
    Ico,
    Jpg,
    Mkv,
    Mp3,
    Mp4,
    Ogg,
    Ogv,
    Pdf,
    Png,
    Wav,
    Webm,
    Webp,
}

impl OutputType {
    pub const ALL: [Self; 17] = [
        Self::Aac,
        Self::Avi,
        Self::Avif,
        Self::Flac,
        Self::Gif,
        Self::Ico,
        Self::Jpg,
        Self::Mkv,
        Self::Mp3,
        Self::Mp4,
        Self::Ogg,
        Self::Ogv,
        Self::Pdf,
        Self::Png,
        Self::Wav,
        Self::Webm,
        Self::Webp,
    ];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Aac => "aac",
            Self::Avi => "avi",
            Self::Avif => "avif",
            Self::Flac => "flac",
            Self::Gif => "gif",
            Self::Ico => "ico",
            Self::Jpg => "jpg",
            Self::Mkv => "mkv",
            Self::Mp3 => "mp3",
            Self::Mp4 => "mp4",
            Self::Ogg => "ogg",
            Self::Ogv => "ogv",
            Self::Pdf => "pdf",
            Self::Png => "png",
            Self::Wav => "wav",
            Self::Webm => "webm",
            Self::Webp => "webp",
        }
    }
}

/// What happens to the input file after a successful conversion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PostAction {
    #[default]
    None,
    MoveInArchiveFolder,
    Delete,
}

/// Audio encoding; names match the C# app's `EncodingMode` so its settings import unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum EncodingMode {
    #[default]
    Wav8,
    Wav16,
    Wav24,
    Wav32,
    #[serde(rename = "Mp3VBR")]
    Mp3Vbr,
    #[serde(rename = "Mp3CBR")]
    Mp3Cbr,
    #[serde(rename = "OggVBR")]
    OggVbr,
    #[serde(rename = "AacVBR")]
    AacVbr,
}

/// x264 speed/size trade-off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum VideoEncodingSpeed {
    #[default]
    UltraFast,
    SuperFast,
    VeryFast,
    Faster,
    Fast,
    Medium,
    Slow,
    Slower,
    VerySlow,
}

/// Preset settings. Like the C# app, a missing setting reads as 0, `false`, "" or the first enum value.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub audio_encoding_mode: EncodingMode,
    pub audio_bitrate: i32,
    pub audio_channel_count: i32,
    pub image_quality: i32,
    pub image_scale: f32,
    pub image_rotation: f32,
    pub image_clamp_size_power_of2: bool,
    pub image_maximum_size: i32,
    pub video_quality: i32,
    pub video_encoding_speed: VideoEncodingSpeed,
    pub video_scale: f32,
    pub video_rotation: f32,
    pub video_frames_per_second: i32,
    pub ffmpeg_custom_command: String,
    pub enable_audio: bool,
    pub enable_video: bool,
    pub enable_ffmpeg_custom_command: bool,
    /// Not in the C# app: a video taller than this many pixels is shrunk to it; 0 keeps the scale.
    #[serde(skip_serializing_if = "is_zero")]
    pub video_max_height: i32,
    /// Not in the C# app: the size in bytes the output must fit in; 0 for any size.
    #[serde(skip_serializing_if = "is_zero")]
    pub target_size: u64,
}

/// New settings are left out when unset, so presets saved before them read and write the same.
fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// A named conversion: which inputs it takes, what it outputs and with which settings.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    /// Full name; `/` separates the menu folders, e.g. `Audio/To Mp3`.
    pub name: String,
    pub output: OutputType,
    /// Accepted input extensions, lowercase, without the dot.
    #[serde(default)]
    pub inputs: Vec<String>,
    /// Output file name template, see [`crate::output_path`].
    #[serde(default)]
    pub template: String,
    #[serde(default)]
    pub post_action: PostAction,
    #[serde(default)]
    pub settings: Settings,
}

impl Preset {
    /// The name without its folders.
    pub fn short_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }

    /// Whether files with this extension (any case, no dot) can be converted with this preset.
    pub fn accepts(&self, extension: &str) -> bool {
        self.inputs
            .iter()
            .any(|input| input.eq_ignore_ascii_case(extension))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PresetFile {
    #[serde(default, rename = "preset")]
    presets: Vec<Preset>,
}

/// Parses a preset file (`[[preset]]` tables).
pub fn parse(toml_text: &str) -> Result<Vec<Preset>, Error> {
    Ok(toml::from_str::<PresetFile>(toml_text)?.presets)
}

/// The presets Morvio ships with.
pub fn defaults() -> Result<Vec<Preset>, Error> {
    parse(DEFAULT_PRESETS)
}

/// Where the user's presets are kept: the app's settings window and `morvio import-settings` write there.
pub fn user_presets_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("Morvio").join("presets.toml"))
}

/// The user's presets file, which holds the whole list once written; the defaults until then.
// shortcut: default presets added in later versions do not reach a user who has the file; merge them on upgrade.
pub fn load() -> Result<Vec<Preset>, Error> {
    match user_presets_path() {
        Some(path) if path.is_file() => parse(&std::fs::read_to_string(path)?),
        _ => defaults(),
    }
}

/// `presets`, then the default presets they do not replace (same name), as the C# app merges them.
pub fn with_defaults(mut presets: Vec<Preset>) -> Result<Vec<Preset>, Error> {
    let defaults: Vec<Preset> = defaults()?
        .into_iter()
        .filter(|d| presets.iter().all(|p| p.name != d.name))
        .collect();
    presets.extend(defaults);
    Ok(presets)
}

/// `presets` as a preset file.
pub fn to_toml(presets: &[Preset]) -> Result<String, Error> {
    Ok(toml::to_string(&PresetFile {
        presets: presets.to_vec(),
    })?)
}

/// Writes `presets` as the user's presets file, replacing it whole so a crash cannot leave half a file.
pub fn save(presets: &[Preset]) -> Result<PathBuf, Error> {
    let path = user_presets_path().ok_or(Error::MissingFolder("config"))?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("toml.partial");
    std::fs::write(&partial, to_toml(presets)?)?;
    std::fs::rename(&partial, &path)?;
    Ok(path)
}

/// Finds a preset by exact full name, else by full or short name ignoring case.
pub fn find<'a>(presets: &'a [Preset], name: &str) -> Option<&'a Preset> {
    presets.iter().find(|p| p.name == name).or_else(|| {
        presets.iter().find(|p| {
            p.name.eq_ignore_ascii_case(name) || p.short_name().eq_ignore_ascii_case(name)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_presets_do_not_gain_zero_fields() {
        let toml = to_toml(&defaults().unwrap()[..1]).unwrap();
        assert!(!toml.contains("video_max_height"), "{toml}");
        assert!(!toml.contains("target_size"), "{toml}");
    }

    #[test]
    fn a_max_height_is_saved_when_set() {
        let mut presets = defaults().unwrap();
        presets[0].settings.video_max_height = 720;
        let toml = to_toml(&presets[..1]).unwrap();
        assert_eq!(parse(&toml).unwrap()[0].settings.video_max_height, 720);
    }

    #[test]
    fn default_presets_parse() {
        assert_eq!(defaults().map(|p| p.len()).ok(), Some(73));
    }

    #[test]
    fn missing_settings_read_as_zero_false_and_first_variant() {
        let presets = parse("[[preset]]\nname = \"x\"\noutput = \"mp3\"\n").unwrap();
        assert_eq!(presets[0].settings, Settings::default());
    }

    #[test]
    fn unknown_setting_is_rejected() {
        let text =
            "[[preset]]\nname = \"x\"\noutput = \"mp3\"\n[preset.settings]\naudio_bitrat = 1\n";
        assert!(parse(text).is_err());
    }

    #[test]
    fn presets_round_trip_through_toml() {
        let presets = defaults().unwrap();
        assert_eq!(parse(&to_toml(&presets).unwrap()).unwrap(), presets);
    }

    #[test]
    fn find_falls_back_to_short_name_ignoring_case() {
        let presets = parse("[[preset]]\nname = \"Audio/To Mp3\"\noutput = \"mp3\"\n").unwrap();
        assert_eq!(
            find(&presets, "to mp3").map(|p| p.name.as_str()),
            Some("Audio/To Mp3")
        );
    }
}

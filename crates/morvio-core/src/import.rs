//! Imports presets from the C# app's settings file (`%LocalAppData%\MorvioConverter\Settings.user.xml`).
//!
//! Mirrors how that app loads the file: each preset starts from its output type's default settings,
//! the file's values replace them, settings the output type does not use are dropped, and files
//! from older app versions are migrated.

use std::path::PathBuf;

use toml::{Table, Value};

use crate::{Error, OutputType, Preset};

/// The settings format version of the C# app this port matches; older files are migrated.
const CURRENT_VERSION: i32 = 4;

/// Where the C# app keeps the user's settings (on Windows).
pub fn csharp_settings_path() -> Option<PathBuf> {
    dirs::data_local_dir().map(|dir| dir.join("MorvioConverter").join("Settings.user.xml"))
}

/// The presets of a C# settings file; its default presets only if `include_defaults`.
pub fn presets(xml: &str, include_defaults: bool) -> Result<Vec<Preset>, Error> {
    preset_tables(xml, include_defaults)?
        .into_iter()
        .map(|table| Ok(Value::Table(table).try_into()?))
        .collect()
}

/// The settings a new preset of type `output` starts with: the ones that type uses, at their defaults.
pub fn type_settings(output: OutputType) -> Result<Table, Error> {
    type_defaults(output)
        .iter()
        .map(|&(key, raw)| {
            let (toml_key, value) = setting_value(key, raw)?;
            Ok((toml_key.to_owned(), value))
        })
        .collect()
}

fn preset_tables(xml: &str, include_defaults: bool) -> Result<Vec<Table>, Error> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| Error::SettingsXml(e.to_string()))?;
    let root = doc.root_element();
    let version = root
        .attribute("SerializationVersion")
        .and_then(|v| v.parse().ok())
        .unwrap_or(CURRENT_VERSION);

    let mut tables = Vec::new();
    for node in root
        .children()
        .filter(|n| n.has_tag_name("ConversionPreset"))
    {
        let is_default = node
            .attribute("IsDefaultSettings")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        if is_default && !include_defaults {
            continue;
        }

        let texts = |tag: &'static str| {
            node.children()
                .filter(move |n| n.has_tag_name(tag))
                .map(|n| n.text().unwrap_or_default())
        };
        // Morvio reads neither audio CDs nor GIMP files; a preset left without inputs was a CD extraction one.
        let inputs: Vec<Value> = texts("InputTypes")
            .map(str::to_lowercase)
            .filter(|ext| ext != "cda" && ext != "xcf")
            .map(Value::String)
            .collect();
        if inputs.is_empty() {
            continue;
        }

        let name = node.attribute("Name").ok_or_else(|| invalid("name", ""))?;
        let output_attr = node.attribute("OutputType").unwrap_or_default();
        let output: OutputType = Value::String(output_attr.to_lowercase())
            .try_into()
            .map_err(|_| invalid("output", output_attr))?;
        let post_action = match texts("InputPostConversionAction").next() {
            None | Some("None") => "none",
            Some("MoveInArchiveFolder") => "move_in_archive_folder",
            Some("Delete") => "delete",
            Some(other) => return Err(invalid("post_action", other)),
        };

        let mut settings: Vec<(&str, String)> = type_defaults(output)
            .iter()
            .map(|&(key, value)| (key, value.to_owned()))
            .collect();
        for setting in node.children().filter(|n| n.has_tag_name("Settings")) {
            let key = match setting.attribute("Key").unwrap_or_default() {
                // Names used by old versions of the C# app.
                "Bitrate" => "AudioBitrate",
                "Encoding" => "AudioEncodingMode",
                key => key,
            };
            // Settings the output type does not use are ignored, as in the C# app.
            if let Some(slot) = settings.iter_mut().find(|(k, _)| *k == key) {
                slot.1 = setting.attribute("Value").unwrap_or_default().to_owned();
            }
        }

        let mut settings_table = Table::new();
        for (key, raw) in settings {
            let raw = migrate(version, key, raw);
            let (toml_key, value) = setting_value(key, &raw)?;
            settings_table.insert(toml_key.to_owned(), value);
        }

        let template = texts("OutputFileNameTemplate").next().unwrap_or_default();
        tables.push(Table::from_iter([
            ("name".to_owned(), Value::from(name)),
            ("output".to_owned(), Value::from(output.extension())),
            ("inputs".to_owned(), Value::Array(inputs)),
            ("template".to_owned(), Value::from(template)),
            ("post_action".to_owned(), Value::from(post_action)),
            ("settings".to_owned(), Value::Table(settings_table)),
        ]));
    }
    Ok(tables)
}

/// The C# app's `SettingsService.Migration`.
fn migrate(version: i32, key: &str, raw: String) -> String {
    match key {
        "VideoEncodingSpeed" if version <= 2 => match raw.as_str() {
            "Ultra Fast" => "UltraFast".to_owned(),
            "Super Fast" => "SuperFast".to_owned(),
            "Very Fast" => "VeryFast".to_owned(),
            "Very Slow" => "VerySlow".to_owned(),
            _ => raw,
        },
        // Fixes scales written with a decimal comma (C# app issue #5).
        "ImageScale" | "VideoScale" if version <= 3 => raw.replace(',', "."),
        _ => raw,
    }
}

enum Kind {
    Int,
    Float,
    Bool,
    Text,
}

/// Converts a C# setting (key and text value) to its `presets.toml` key and typed value.
fn setting_value(key: &str, raw: &str) -> Result<(&'static str, Value), Error> {
    let (toml_key, kind) = match key {
        "AudioEncodingMode" => ("audio_encoding_mode", Kind::Text),
        "AudioBitrate" => ("audio_bitrate", Kind::Int),
        "AudioChannelCount" => ("audio_channel_count", Kind::Int),
        "ImageQuality" => ("image_quality", Kind::Int),
        "ImageScale" => ("image_scale", Kind::Float),
        "ImageRotation" => ("image_rotation", Kind::Float),
        "ImageClampSizePowerOf2" => ("image_clamp_size_power_of2", Kind::Bool),
        "ImageMaximumSize" => ("image_maximum_size", Kind::Int),
        "VideoQuality" => ("video_quality", Kind::Int),
        "VideoEncodingSpeed" => ("video_encoding_speed", Kind::Text),
        "VideoScale" => ("video_scale", Kind::Float),
        "VideoRotation" => ("video_rotation", Kind::Float),
        "VideoFramesPerSecond" => ("video_frames_per_second", Kind::Int),
        "FFMPEGCustomCommand" => ("ffmpeg_custom_command", Kind::Text),
        "EnableAudio" => ("enable_audio", Kind::Bool),
        "EnableVideo" => ("enable_video", Kind::Bool),
        "EnableFFMPEGCustomCommand" => ("enable_ffmpeg_custom_command", Kind::Bool),
        other => return Err(invalid("setting", other)),
    };
    let text = raw.trim();
    let value = match kind {
        Kind::Int => text.parse::<i64>().ok().map(Value::from),
        Kind::Float => text.parse::<f64>().ok().map(Value::from),
        Kind::Bool if text.eq_ignore_ascii_case("true") => Some(Value::from(true)),
        Kind::Bool if text.eq_ignore_ascii_case("false") => Some(Value::from(false)),
        Kind::Bool => None,
        Kind::Text => Some(Value::from(raw)),
    };
    value
        .map(|v| (toml_key, v))
        .ok_or_else(|| invalid(toml_key, raw))
}

/// The C# app's `ConversionPreset.InitializeDefaultSettings`: the settings each output type uses.
fn type_defaults(output: OutputType) -> &'static [(&'static str, &'static str)] {
    const FFMPEG_CUSTOM: [(&str, &str); 2] = [
        ("EnableFFMPEGCustomCommand", "False"),
        ("FFMPEGCustomCommand", ""),
    ];
    match output {
        OutputType::Aac => &[
            ("AudioBitrate", "128"),
            ("AudioChannelCount", "0"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Flac => &[
            ("AudioChannelCount", "0"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Ogg => &[
            ("AudioBitrate", "160"),
            ("AudioChannelCount", "0"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Mp3 => &[
            ("AudioEncodingMode", "Mp3VBR"),
            ("AudioBitrate", "190"),
            ("AudioChannelCount", "0"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Wav => &[
            ("AudioEncodingMode", "Wav16"),
            ("AudioChannelCount", "0"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Avi => &[
            ("EnableAudio", "True"),
            ("VideoQuality", "20"),
            ("VideoScale", "1"),
            ("VideoRotation", "0"),
            ("AudioBitrate", "190"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Mkv | OutputType::Mp4 => &[
            ("EnableAudio", "True"),
            ("VideoQuality", "28"),
            ("VideoEncodingSpeed", "Medium"),
            ("VideoScale", "1"),
            ("VideoRotation", "0"),
            ("AudioBitrate", "128"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Ogv => &[
            ("EnableAudio", "True"),
            ("VideoQuality", "7"),
            ("VideoScale", "1"),
            ("VideoRotation", "0"),
            ("AudioBitrate", "160"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Webm => &[
            ("EnableAudio", "True"),
            ("AudioBitrate", "160"),
            ("VideoQuality", "40"),
            ("VideoScale", "1"),
            ("VideoRotation", "0"),
            FFMPEG_CUSTOM[0],
            FFMPEG_CUSTOM[1],
        ],
        OutputType::Gif => &[
            ("VideoScale", "1"),
            ("VideoRotation", "0"),
            ("VideoFramesPerSecond", "15"),
        ],
        OutputType::Png => &[
            ("ImageScale", "1"),
            ("ImageRotation", "0"),
            ("ImageClampSizePowerOf2", "False"),
            ("ImageMaximumSize", "0"),
        ],
        OutputType::Avif => &[
            ("ImageQuality", "50"),
            ("ImageScale", "1"),
            ("ImageRotation", "0"),
            ("ImageClampSizePowerOf2", "False"),
            ("ImageMaximumSize", "0"),
        ],
        OutputType::Jpg => &[
            ("ImageQuality", "90"),
            ("ImageScale", "1"),
            ("ImageRotation", "0"),
            ("ImageClampSizePowerOf2", "False"),
            ("ImageMaximumSize", "0"),
        ],
        OutputType::Webp => &[
            ("ImageQuality", "40"),
            ("ImageScale", "1"),
            ("ImageRotation", "0"),
            ("ImageClampSizePowerOf2", "False"),
            ("ImageMaximumSize", "0"),
        ],
        OutputType::Ico | OutputType::Pdf => &[],
    }
}

fn invalid(setting: &'static str, value: &str) -> Error {
    Error::InvalidSetting {
        setting,
        value: value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset;

    #[test]
    fn csharp_default_settings_import_as_the_shipped_defaults() {
        // Morvio renames its defaults ("To Mp3" is "Convert to MP3"); the rest comes from the C# file as is.
        let unnamed = |presets: Vec<Preset>| -> Vec<Preset> {
            presets
                .into_iter()
                .map(|p| Preset {
                    name: String::new(),
                    ..p
                })
                .collect()
        };
        let xml = include_str!("../../../Application/MorvioConverter/Settings.default.xml");
        assert_eq!(
            unnamed(presets(xml, true).unwrap()),
            unnamed(preset::defaults().unwrap())
        );
    }

    #[test]
    fn each_output_type_starts_from_the_csharp_default_settings() {
        let expected = preset::parse(include_str!("../tests/golden/type_defaults.toml")).unwrap();
        let xml: String = expected
            .iter()
            .map(|p| {
                format!(
                    r#"<ConversionPreset Name="{0}" OutputType="{0}"><InputTypes>x</InputTypes><OutputFileNameTemplate>(p)(f)</OutputFileNameTemplate></ConversionPreset>"#,
                    p.name
                )
            })
            .collect();
        assert_eq!(
            presets(&format!("<Settings>{xml}</Settings>"), true).unwrap(),
            expected
        );
    }

    #[test]
    fn old_user_file_is_migrated_and_round_trips_through_toml() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<Settings SerializationVersion="2">
  <ConversionPreset Name="To Mp3" OutputType="Mp3" IsDefaultSettings="true"><InputTypes>wav</InputTypes></ConversionPreset>
  <ConversionPreset Name="Mine/Small Mp4" OutputType="Mp4" IsDefaultSettings="false">
    <InputTypes>MOV</InputTypes>
    <InputTypes>cda</InputTypes>
    <Settings Key="VideoEncodingSpeed" Value="Very Slow" />
    <Settings Key="VideoScale" Value="0,5" />
    <Settings Key="ImageQuality" Value="12" />
    <Settings Key="Bitrate" Value="96" />
  </ConversionPreset>
</Settings>"#;
        let imported = presets(xml, false).unwrap();
        let reparsed = preset::parse(&preset::to_toml(&imported).unwrap()).unwrap();
        let p = &imported[0];
        let expected = (1, vec!["mov".to_owned()], 0.5, 96, 28, "".to_owned());
        let actual = (
            imported.len(),
            p.inputs.clone(),
            p.settings.video_scale,
            p.settings.audio_bitrate,
            p.settings.video_quality,
            p.template.clone(),
        );
        assert_eq!((actual, &reparsed), (expected, &imported));
        assert_eq!(
            p.settings.video_encoding_speed,
            preset::VideoEncodingSpeed::VerySlow
        );
    }
}

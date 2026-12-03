use std::path::PathBuf;
use std::process::ExitStatus;

/// Everything that can go wrong while loading presets or converting a file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid preset file: {0}")]
    Presets(#[from] toml::de::Error),

    #[error("cannot write the presets: {0}")]
    SavePresets(#[from] toml::ser::Error),

    #[error("cannot read the settings file: {0}")]
    SettingsXml(String),

    #[error("preset `{preset}` does not accept .{extension} files")]
    InputNotAccepted { preset: String, extension: String },

    #[error("{0}")]
    NotSupportedYet(String),

    #[error("cannot read the image: {0}")]
    Decode(String),

    #[error("image: {0}")]
    Image(#[from] image::ImageError),

    #[error("PDF: {0}")]
    Pdf(String),

    #[error("invalid {setting} value: {value}")]
    InvalidSetting {
        setting: &'static str,
        value: String,
    },

    #[error("path is not valid UTF-8: {}", .0.display())]
    NonUtf8Path(PathBuf),

    #[error("this system has no {0} folder")]
    MissingFolder(&'static str),

    #[error("cannot start ffmpeg ({}): {source}", path.display())]
    Spawn {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("ffmpeg failed ({status}):\n{stderr}")]
    Ffmpeg { status: ExitStatus, stderr: String },

    #[error("the target size is too small for this length: it needs at least {needed_bytes} bytes")]
    FitImpossible { needed_bytes: u64 },
    #[error("the result is {actual} bytes, over the target of {target} bytes")]
    FitTooLarge { actual: u64, target: u64 },
    #[error("cannot read the file: {0}")]
    Probe(String),

    #[error("conversion cancelled")]
    Cancelled,

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

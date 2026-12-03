use std::path::PathBuf;
use std::process::ExitStatus;

/// Everything that can go wrong while loading presets or converting a file.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid preset file: {0}")]
    Presets(#[from] toml::de::Error),

    #[error("preset `{preset}` does not accept .{extension} files")]
    InputNotAccepted { preset: String, extension: String },

    #[error("{0}")]
    NotSupportedYet(String),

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

    #[error("conversion cancelled")]
    Cancelled,

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

//! Starting `morvio-app` for a recipe and the selected files.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Past this many characters the paths go in a file: Windows refuses command lines over 32,767.
pub const MAX_COMMAND_LINE: usize = 30_000;

/// `--preset RECIPE FILE...`, as the app reads it.
pub fn arguments(recipe: &str, files: &[PathBuf]) -> Vec<OsString> {
    let mut arguments = vec!["--preset".into(), recipe.into()];
    arguments.extend(files.iter().map(|file| file.clone().into_os_string()));
    arguments
}

/// Whether the command line fits under [`MAX_COMMAND_LINE`]: each part counts with two quotes and
/// a space, and a byte count never undercounts a character.
pub fn fits(app: &Path, arguments: &[OsString]) -> bool {
    let length: usize = std::iter::once(app.as_os_str())
        .chain(arguments.iter().map(OsString::as_os_str))
        .map(|part| part.len() + 3)
        .sum();
    length <= MAX_COMMAND_LINE
}

/// The text of a `--file-list` file: one path per line.
pub fn list_text(files: &[PathBuf]) -> String {
    files
        .iter()
        .map(|file| format!("{}\n", file.to_string_lossy()))
        .collect()
}

/// Starts `app` with the recipe and files, or with nothing when there is no recipe, and does not
/// wait for it. A selection too long for a command line goes through a new file in the temp
/// folder, which the app deletes once read.
pub fn start(app: &Path, recipe: Option<&str>, files: &[PathBuf]) -> std::io::Result<()> {
    let mut command = Command::new(app);
    if let Some(recipe) = recipe {
        let inline = arguments(recipe, files);
        if fits(app, &inline) {
            command.args(inline);
        } else {
            command.args(["--preset", recipe, "--file-list"]);
            command.arg(write_list(files)?);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: a debug build is a console program, and would open an empty console.
        command.creation_flags(0x0800_0000);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

fn write_list(files: &[PathBuf]) -> std::io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path =
        std::env::temp_dir().join(format!("morvio-files-{}-{nanos}.txt", std::process::id()));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?
        .write_all(list_text(files).as_bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "C:/Program Files/Morvio/morvio-app.exe";

    #[test]
    fn arguments_put_the_recipe_before_the_files() {
        assert_eq!(
            arguments("Audio/To Mp3", &["C:/a.wav".into()]),
            ["--preset", "Audio/To Mp3", "C:/a.wav"].map(OsString::from)
        );
    }

    #[test]
    fn paths_keep_spaces_and_turkish_letters() {
        let path = PathBuf::from("C:/Yaz tatili/çiçek ğüşı.mp4");
        assert_eq!(
            arguments("To Mp4", std::slice::from_ref(&path))[2],
            path.into_os_string()
        );
    }

    #[test]
    fn a_few_files_fit_on_the_command_line() {
        let files: Vec<PathBuf> = (0..10)
            .map(|i| format!("C:/videos/clip {i}.mp4").into())
            .collect();
        assert!(fits(Path::new(APP), &arguments("To Mp4", &files)));
    }

    #[test]
    fn a_large_selection_does_not_fit() {
        let files: Vec<PathBuf> = (0..1000)
            .map(|i| format!("C:/Users/someone/Pictures/2026/IMG_{i:05}.jpg").into())
            .collect();
        assert!(!fits(Path::new(APP), &arguments("To Png", &files)));
    }

    #[test]
    fn each_list_is_a_new_file() {
        let files = ["C:/a b.mp4".into()];
        let (first, second) = (write_list(&files).unwrap(), write_list(&files).unwrap());
        assert_ne!(first, second);
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "C:/a b.mp4\n");
        let _ = (std::fs::remove_file(first), std::fs::remove_file(second));
    }

    #[test]
    fn the_list_has_one_path_per_line() {
        assert_eq!(
            list_text(&["C:/a b.mp4".into(), "C:/ç.mov".into()]),
            "C:/a b.mp4\nC:/ç.mov\n"
        );
    }
}

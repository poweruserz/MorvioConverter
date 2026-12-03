//! Output file names from a preset template. Port of the C# app's `PathHelpers.GenerateFilePathFromTemplate`.
//!
//! Placeholders: `(p)`/`(path)` input folder, `(f)`/`(filename)` input name, `(F)` upper-case name,
//! `(o)`/`(outputext)`, `(O)`, `(i)`/`(inputext)`, `(I)`, `(d0)`.. `(D0)`.. parent folder names
//! (0 = closest), `(p:d)` documents, `(p:m)` music, `(p:v)` videos, `(p:p)` pictures,
//! `(n:i)`/`(n:c)` file number and count. The output extension is always appended.

use std::path::{MAIN_SEPARATOR, MAIN_SEPARATOR_STR, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::{Error, OutputType};

/// Builds the output path for `input` from `template` (an empty template keeps the input folder and name).
pub fn from_template(
    input: &Path,
    output: OutputType,
    template: &str,
    number_index: usize,
    number_count: usize,
) -> Result<PathBuf, Error> {
    let input_text = input
        .to_str()
        .ok_or_else(|| Error::NonUtf8Path(input.to_path_buf()))?;
    let input_ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let without_ext = input_text
        .strip_suffix(input_ext)
        .map_or(input_text, |s| s.trim_end_matches('.'));
    let output_ext = output.extension();

    if template.is_empty() {
        return Ok(PathBuf::from(format!("{without_ext}.{output_ext}")));
    }

    // C# templates use `\`; on other systems that would end up inside the file name.
    let mut path = if MAIN_SEPARATOR == '\\' {
        template.to_owned()
    } else {
        template.replace('\\', "/")
    };
    if path.contains("(d:") {
        // shortcut: the C# date placeholder `(d:<.NET format>)` is not ported; no default preset uses it.
        return Err(Error::NotSupportedYet(
            "the (d:...) date placeholder is not supported yet".into(),
        ));
    }

    let without_ext = Path::new(without_ext);
    let file_name = without_ext
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let parent = without_ext
        .parent()
        .and_then(Path::to_str)
        .unwrap_or_default();
    let parent_dir = with_separator(parent);

    path = path
        .replace("(path)", &parent_dir)
        .replace("(p)", &parent_dir);
    path = path
        .replace("(filename)", file_name)
        .replace("(f)", file_name);
    path = path.replace("(F)", &file_name.to_uppercase());
    path = path
        .replace("(outputext)", output_ext)
        .replace("(o)", output_ext);
    path = path.replace("(O)", &output_ext.to_uppercase());
    path = path
        .replace("(inputext)", input_ext)
        .replace("(i)", input_ext);
    path = path.replace("(I)", &input_ext.to_uppercase());

    for (long, short, folder, name) in [
        ("(p:documents)", "(p:d)", dirs::document_dir(), "documents"),
        ("(p:music)", "(p:m)", dirs::audio_dir(), "music"),
        ("(p:videos)", "(p:v)", dirs::video_dir(), "videos"),
        ("(p:pictures)", "(p:p)", dirs::picture_dir(), "pictures"),
    ] {
        if path.contains(long) || path.contains(short) {
            let folder = folder.ok_or(Error::MissingFolder(name))?;
            let folder = with_separator(
                folder
                    .to_str()
                    .ok_or_else(|| Error::NonUtf8Path(folder.clone()))?,
            );
            path = path.replace(long, &folder).replace(short, &folder);
        }
    }

    let folders: Vec<&str> = parent
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    for (depth, folder) in folders.iter().rev().enumerate() {
        path = path.replace(&format!("(d{depth})"), folder);
        path = path.replace(&format!("(D{depth})"), &folder.to_uppercase());
    }

    path = path
        .replace("(n:i)", &number_index.to_string())
        .replace("(n:c)", &number_count.to_string());
    Ok(PathBuf::from(format!("{path}.{output_ext}")))
}

/// Paths handed out by [`reserve_unique`] whose job has not finished yet.
static RESERVED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// `path`, or `name (2).ext`, `name (3).ext`... if it exists or another job in this process
/// holds it. The result stays reserved until [`release`], so parallel jobs never share a file.
pub fn reserve_unique(path: PathBuf) -> PathBuf {
    let mut reserved = RESERVED.lock().unwrap_or_else(PoisonError::into_inner);
    let taken = |candidate: &Path| candidate.exists() || reserved.iter().any(|r| r == candidate);
    let chosen = if taken(&path) {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        (2..)
            .map(|index| path.with_file_name(format!("{stem} ({index}){ext}")))
            .find(|candidate| !taken(candidate))
            .unwrap_or(path)
    } else {
        path
    };
    reserved.push(chosen.clone());
    chosen
}

/// Frees a path from [`reserve_unique`].
pub fn release(path: &Path) {
    let mut reserved = RESERVED.lock().unwrap_or_else(PoisonError::into_inner);
    reserved.retain(|r| r != path);
}

fn with_separator(folder: &str) -> String {
    if folder.is_empty() || folder.ends_with(['/', '\\']) {
        folder.to_owned()
    } else {
        format!("{folder}{MAIN_SEPARATOR_STR}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sep(text: &str) -> String {
        text.replace('/', MAIN_SEPARATOR_STR)
    }

    #[test]
    fn default_template_keeps_folder_and_name() {
        let out =
            from_template(Path::new("/clips/a.mov"), OutputType::Mp4, "(p)(f)", 1, 1).unwrap();
        assert_eq!(out, PathBuf::from(sep("/clips/a.mp4")));
    }

    #[test]
    fn empty_template_swaps_extension() {
        let out = from_template(Path::new("/clips/a.b.mov"), OutputType::Mp3, "", 1, 1).unwrap();
        assert_eq!(out, PathBuf::from("/clips/a.b.mp3"));
    }

    #[test]
    fn placeholders_expand_like_the_csharp_app() {
        let template = "(p)(D0)-(d1)-(F)-(i)-(O) (n:i) of (n:c)";
        let out = from_template(
            Path::new("/media/clips/a.mov"),
            OutputType::Mp4,
            template,
            2,
            3,
        )
        .unwrap();
        assert_eq!(
            out,
            PathBuf::from(sep("/media/clips/CLIPS-media-A-mov-MP4 2 of 3.mp4"))
        );
    }

    #[test]
    fn date_placeholder_is_rejected() {
        assert!(
            from_template(Path::new("/a.mov"), OutputType::Mp4, "(p)(f)(d:yyyy)", 1, 1).is_err()
        );
    }
}

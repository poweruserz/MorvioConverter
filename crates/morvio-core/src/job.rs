//! Running one conversion: output path, ffmpeg passes, progress, cancel and cleanup.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use image::DynamicImage;

use crate::ffmpeg::{self, Extra, HwAccel, Pass, Trim};
use crate::fit::{self, Fit};
use crate::media::Facts;
use crate::preset::{PostAction, Preset, Settings};
use crate::{Error, OutputType, images, media, output_path};

/// ffmpeg stderr lines kept for the error message.
const STDERR_TAIL: usize = 15;

/// Office documents; converting them comes with the LibreOffice back end.
const OFFICE_INPUTS: [&str; 9] = [
    "doc", "docx", "odp", "ods", "odt", "ppt", "pptx", "xls", "xlsx",
];

/// Checks that `preset` takes `input`, then picks free output paths and creates their folders:
/// one per page for a PDF, else one.
pub fn prepare(preset: &Preset, input: &Path) -> Result<Vec<PathBuf>, Error> {
    let extension = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if !preset.accepts(extension) {
        return Err(Error::InputNotAccepted {
            preset: preset.name.clone(),
            extension: extension.to_owned(),
        });
    }
    if preset.post_action != PostAction::None {
        // shortcut: moving or deleting the input after conversion is not ported yet; no default preset does it.
        return Err(Error::NotSupportedYet(format!(
            "post action {:?} is not supported yet",
            preset.post_action
        )));
    }

    // The C# app numbers the outputs of one job, (n:i) of (n:c).
    let count = if extension.eq_ignore_ascii_case("pdf") {
        images::pdf_page_count(input)?
    } else {
        1
    };
    if count == 0 {
        return Err(Error::Pdf("the PDF has no pages".to_owned()));
    }

    let mut outputs = Vec::with_capacity(count);
    for number in 1..=count {
        let output =
            output_path::from_template(input, preset.output, &preset.template, number, count)
                .and_then(|output| {
                    if let Some(folder) = output.parent().filter(|f| !f.as_os_str().is_empty()) {
                        fs::create_dir_all(folder)?;
                    }
                    Ok(output_path::reserve_unique(output))
                });
        match output {
            Ok(output) => outputs.push(output),
            Err(error) => {
                outputs.iter().for_each(|o| output_path::release(o));
                return Err(error);
            }
        }
    }
    Ok(outputs)
}

/// Converts `input` into `outputs` (from [`prepare`]) with the ffmpeg at `ffmpeg_exe`.
/// `trim` converts only part of a video or sound; images ignore it.
/// `on_progress` gets the step name and the overall fraction done, 0 to 1.
/// On failure or cancel the partial outputs are removed; intermediate files are always removed.
#[expect(clippy::too_many_arguments, reason = "one job's inputs, all used once")]
pub fn convert(
    ffmpeg_exe: &Path,
    preset: &Preset,
    input: &Path,
    outputs: &[PathBuf],
    hw: HwAccel,
    trim: Option<Trim>,
    cancel: &AtomicBool,
    on_progress: impl FnMut(&'static str, f32),
) -> Result<(), Error> {
    let result = run(
        ffmpeg_exe,
        preset,
        input,
        outputs,
        hw,
        trim,
        cancel,
        on_progress,
    );
    outputs.iter().for_each(|o| output_path::release(o));
    result
}

#[expect(clippy::too_many_arguments, reason = "the arguments of `convert`")]
fn run(
    ffmpeg_exe: &Path,
    preset: &Preset,
    input: &Path,
    outputs: &[PathBuf],
    hw: HwAccel,
    trim: Option<Trim>,
    cancel: &AtomicBool,
    on_progress: impl FnMut(&'static str, f32),
) -> Result<(), Error> {
    if let Some(output) = outputs.iter().find(|o| o.exists()) {
        // Never delete a file this job did not write.
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", output.display()),
        )));
    }

    // Intermediate files go in a folder of this job's own, never at a guessable name in a shared temp folder.
    let work_dir = private_temp_dir()?;
    let job = Job {
        ffmpeg: ffmpeg_exe,
        preset,
        input,
        work_dir: &work_dir,
        hw,
        trim,
        cancel,
    };
    let result = job.run(outputs, on_progress);
    let _ = fs::remove_dir_all(&work_dir);
    if result.is_err() {
        outputs.iter().for_each(|o| {
            let _ = fs::remove_file(o);
        });
    }
    result
}

/// One conversion: what to convert, how, and its private work folder.
struct Job<'a> {
    ffmpeg: &'a Path,
    preset: &'a Preset,
    input: &'a Path,
    work_dir: &'a Path,
    hw: HwAccel,
    trim: Option<Trim>,
    cancel: &'a AtomicBool,
}

impl Job<'_> {
    fn run(
        &self,
        outputs: &[PathBuf],
        mut on_progress: impl FnMut(&'static str, f32),
    ) -> Result<(), Error> {
        let ext = self
            .input
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if OFFICE_INPUTS.contains(&ext.as_str()) {
            return Err(Error::NotSupportedYet(
                "Office documents are not supported yet".to_owned(),
            ));
        }

        match self.preset.output {
            OutputType::Avif
            | OutputType::Ico
            | OutputType::Jpg
            | OutputType::Pdf
            | OutputType::Png
            | OutputType::Webp => self.convert_image(&ext, outputs, on_progress),
            // As the C# app, a still image goes through a png before the ffmpeg gif passes.
            OutputType::Gif if images::IMAGE_INPUTS.contains(&ext.as_str()) && ext != "png" => {
                on_progress("Reading image", 0.0);
                let png = self.work_dir.join("image.png");
                images::encode(&self.read_image(&ext)?, OutputType::Png, 100, &png)?;
                self.run_ffmpeg(&png, first(outputs)?, on_progress)
            }
            _ => self.run_ffmpeg(self.input, first(outputs)?, on_progress),
        }
    }

    /// Runs the ffmpeg passes; with a target size, checks the result and, when it is over, encodes
    /// once more at a bitrate lowered by the share it went over.
    fn run_ffmpeg(
        &self,
        input: &Path,
        output: &Path,
        mut on_progress: impl FnMut(&'static str, f32),
    ) -> Result<(), Error> {
        // The file's facts are read only when a trim or a target size needs its length.
        let wanted = fit::wanted(self.preset);
        let facts = if self.trim.is_some() || wanted {
            Some(media::facts(self.ffmpeg, input)?)
        } else {
            None
        };
        let duration = facts.as_ref().and_then(|facts| facts.duration);
        if let (Some(trim), Some(duration)) = (self.trim, duration)
            && trim.start >= duration
        {
            return Err(Error::InvalidSetting {
                setting: "trim start",
                value: trim.start.to_string(),
            });
        }
        let Some(fit) = facts
            .filter(|_| wanted)
            .map(|f| self.fit_for(&f))
            .transpose()?
        else {
            return self.encode(input, output, None, &mut on_progress);
        };
        let target = self.preset.settings.target_size;
        self.encode(input, output, Some(fit), &mut on_progress)?;
        let actual = fs::metadata(output)?.len();
        if actual <= target {
            return Ok(());
        }
        let lower =
            |kbps: u32| (f64::from(kbps) * target as f64 / actual as f64 * fit::SAFETY) as u32;
        let retry = if fit.video_kbps > 0 {
            Fit {
                video_kbps: lower(fit.video_kbps),
                ..fit
            }
        } else {
            Fit {
                audio_kbps: lower(fit.audio_kbps),
                ..fit
            }
        };
        fs::remove_file(output)?;
        self.encode(input, output, Some(retry), &mut on_progress)?;
        let actual = fs::metadata(output)?.len();
        if actual > target {
            return Err(Error::FitTooLarge { actual, target });
        }
        Ok(())
    }

    /// The bitrates that fit the recipe's target size, for a file with `facts`.
    fn fit_for(&self, facts: &Facts) -> Result<Fit, Error> {
        let duration = facts.duration.unwrap_or(0.0);
        let length = self
            .trim
            .map_or(duration, |t| t.length.min(duration - t.start));
        fit::for_file(self.preset, facts, length)
    }

    fn encode(
        &self,
        input: &Path,
        output: &Path,
        fit: Option<Fit>,
        on_progress: &mut impl FnMut(&'static str, f32),
    ) -> Result<(), Error> {
        let extra = Extra {
            trim: self.trim,
            fit,
        };
        let passes = ffmpeg::passes(self.preset, input, output, self.work_dir, self.hw, extra)?;
        // A trimmed run writes the trim's length, not the input's duration.
        let length_us = self.trim.map(|t| (t.length * 1e6) as u64);
        let count = passes.len() as f32;
        for (index, pass) in passes.iter().enumerate() {
            run_pass(self.ffmpeg, pass, length_us, self.cancel, |fraction| {
                on_progress(pass.name, (index as f32 + fraction) / count);
            })?;
        }
        Ok(())
    }

    fn convert_image(
        &self,
        ext: &str,
        outputs: &[PathBuf],
        mut on_progress: impl FnMut(&'static str, f32),
    ) -> Result<(), Error> {
        if ext == "pdf" {
            // Pages are scaled when rendered, by changing the resolution.
            let s = self.preset.settings.image_scale;
            let scale = if s > 0.0 && (s - 1.0).abs() >= 0.005 {
                s
            } else {
                1.0
            };
            let count = outputs.len() as f32;
            return images::pdf_pages(self.input, scale, |index, page| {
                self.check_cancel()?;
                let output = outputs.get(index).ok_or_else(|| {
                    Error::Pdf("the PDF gained pages during the conversion".to_owned())
                })?;
                self.write_image(page, ext, output)?;
                on_progress("Conversion", (index + 1) as f32 / count);
                Ok(())
            });
        }

        on_progress("Reading image", 0.0);
        let img = self.read_image(ext)?;
        self.check_cancel()?;
        on_progress("Conversion", 0.5);
        self.write_image(img, ext, first(outputs)?)?;
        on_progress("Conversion", 1.0);
        Ok(())
    }

    fn write_image(&self, img: DynamicImage, ext: &str, output: &Path) -> Result<(), Error> {
        let output_type = self.preset.output;
        // As the C# app: an icon is the image fitted in the largest power-of-2 square, 256 pixels at most.
        let icon = Settings {
            image_clamp_size_power_of2: true,
            image_maximum_size: 256,
            ..Settings::default()
        };
        let settings = if output_type == OutputType::Ico {
            &icon
        } else {
            &self.preset.settings
        };
        // PDF pages were scaled when rendered.
        let img = images::process(img, settings, ext != "pdf")?;
        if output_type == OutputType::Pdf {
            // As ImageMagick: a JPEG stays JPEG inside the PDF, anything else is stored losslessly.
            images::write_pdf(&img, output, matches!(ext, "jfif" | "jpeg" | "jpg"))
        } else {
            images::encode(
                &img,
                output_type,
                self.preset.settings.image_quality,
                output,
            )
        }
    }

    fn read_image(&self, ext: &str) -> Result<DynamicImage, Error> {
        if !images::FFMPEG_DECODED.contains(&ext) {
            return images::decode(self.input, ext);
        }
        // Phones store photos as tiles, which ffmpeg joins from 8.1 on; older versions return one tile.
        if matches!(ext, "heic" | "heif")
            && let Some((major, minor)) = ffmpeg_version(self.ffmpeg)?
            && (major, minor) < (8, 1)
        {
            return Err(Error::Decode(format!(
                ".{ext} files need ffmpeg 8.1 or newer, this one is {major}.{minor}"
            )));
        }

        let png = self.work_dir.join("decoded.png");
        let pass = Pass {
            name: "Reading image",
            args: vec![
                "-n".to_owned(),
                "-i".to_owned(),
                path_text(self.input)?,
                "-frames:v".to_owned(),
                "1".to_owned(),
                path_text(&png)?,
            ],
            file_to_delete: None,
        };
        run_pass(self.ffmpeg, &pass, None, self.cancel, |_| {})?;
        images::decode(&png, "png")
    }

    fn check_cancel(&self) -> Result<(), Error> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

fn first(outputs: &[PathBuf]) -> Result<&Path, Error> {
    outputs
        .first()
        .map(PathBuf::as_path)
        .ok_or_else(|| Error::Io(std::io::Error::other("no output path")))
}

fn path_text(path: &Path) -> Result<String, Error> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::NonUtf8Path(path.to_path_buf()))
}

/// ffmpeg's version as (major, minor); `None` for a development build, which counts as recent.
fn ffmpeg_version(ffmpeg: &Path) -> Result<Option<(u32, u32)>, Error> {
    let output = crate::ffmpeg::new_command(ffmpeg)
        .arg("-version")
        .stdin(Stdio::null())
        .output()
        .map_err(|source| Error::Spawn {
            path: ffmpeg.to_path_buf(),
            source,
        })?;
    Ok(parse_ffmpeg_version(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

/// `ffmpeg version 8.0.1-1ubuntu1 Copyright ...` -> (8, 0); `ffmpeg version n8.1 ...` -> (8, 1).
fn parse_ffmpeg_version(text: &str) -> Option<(u32, u32)> {
    let version = text.split_whitespace().nth(2)?;
    let version = version.strip_prefix('n').unwrap_or(version);
    let mut numbers = version.split(|c: char| !c.is_ascii_digit());
    let major = numbers.next()?.parse().ok()?;
    let minor = numbers.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    Some((major, minor))
}

/// Runs one pass; `length_us`, when known, is the output's length, else the input's duration is used.
pub(crate) fn run_pass(
    ffmpeg_exe: &Path,
    pass: &Pass,
    length_us: Option<u64>,
    cancel: &AtomicBool,
    mut on_fraction: impl FnMut(f32),
) -> Result<(), Error> {
    let mut child = crate::ffmpeg::new_command(ffmpeg_exe)
        .args(&pass.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| Error::Spawn {
            path: ffmpeg_exe.to_path_buf(),
            source,
        })?;

    // stderr carries the input duration and the error text; stdout the `-progress` key=value lines.
    let duration_us = Arc::new(AtomicU64::new(0));
    let stderr = child.stderr.take();
    let stderr_reader = {
        let duration_us = Arc::clone(&duration_us);
        std::thread::spawn(move || {
            stderr
                .map(|s| read_stderr(s, &duration_us))
                .unwrap_or_default()
        })
    };

    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            if let Some(done_us) = line
                .strip_prefix("out_time_us=")
                .and_then(|v| v.parse::<u64>().ok())
            {
                let total_us = length_us.unwrap_or_else(|| duration_us.load(Ordering::Relaxed));
                if total_us > 0 {
                    on_fraction((done_us as f64 / total_us as f64).min(1.0) as f32);
                }
            } else if line == "progress=end" {
                on_fraction(1.0);
            }
        }
    }

    let status = child.wait()?;
    let stderr_tail = stderr_reader.join().unwrap_or_default();
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    if !status.success() {
        return Err(Error::Ffmpeg {
            status,
            stderr: stderr_tail.join("\n"),
        });
    }
    Ok(())
}

/// Creates a new folder in the temp folder that only this user can open (0700 on Unix).
/// Creation fails on any existing name, so a planted folder or link is never used.
pub(crate) fn private_temp_dir() -> Result<PathBuf, Error> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    #[cfg_attr(not(unix), expect(unused_mut, reason = "only Unix sets a mode"))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    for _ in 0..100 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("morvio-{}-{n}", std::process::id()));
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(std::io::Error::other("no free temp folder name").into())
}

/// Reads ffmpeg's stderr to the end; stores the first input duration and returns the last lines.
fn read_stderr(stderr: impl Read, duration_us: &AtomicU64) -> Vec<String> {
    let mut tail = VecDeque::with_capacity(STDERR_TAIL);
    let mut handle = |raw: &[u8]| {
        let line = String::from_utf8_lossy(raw).trim().to_owned();
        if duration_us.load(Ordering::Relaxed) == 0
            && let Some(us) = parse_duration_us(&line)
        {
            duration_us.store(us, Ordering::Relaxed);
        }
        // Skip the repeating `frame=... size=...` status lines.
        if !line.is_empty() && !line.starts_with("frame=") && !line.starts_with("size=") {
            if tail.len() == STDERR_TAIL {
                tail.pop_front();
            }
            tail.push_back(line);
        }
    };

    // Status lines end in \r, the rest in \n.
    let mut reader = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        let chunk = match reader.fill_buf() {
            Ok([]) | Err(_) => break,
            Ok(chunk) => chunk,
        };
        for &byte in chunk {
            if byte == b'\n' || byte == b'\r' {
                handle(&line);
                line.clear();
            } else {
                line.push(byte);
            }
        }
        let used = chunk.len();
        reader.consume(used);
    }
    handle(&line);
    tail.into()
}

/// `Duration: 00:01:02.50, start: ...` -> 62_500_000.
fn parse_duration_us(line: &str) -> Option<u64> {
    let time = line.strip_prefix("Duration: ")?.split(',').next()?;
    let mut parts = time.split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    let seconds =
        h.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?;
    (seconds > 0.0).then(|| (seconds * 1_000_000.0).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_job_gets_a_new_private_temp_folder() {
        let (a, b) = (private_temp_dir().unwrap(), private_temp_dir().unwrap());
        let distinct = a != b && a.is_dir() && b.is_dir();
        #[cfg(unix)]
        let distinct = distinct && {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(&a).unwrap().permissions().mode() & 0o777 == 0o700
        };
        let _ = (fs::remove_dir(&a), fs::remove_dir(&b));
        assert!(distinct);
    }

    #[test]
    fn ffmpeg_version_is_read_from_release_distro_and_git_builds() {
        let versions = [
            "ffmpeg version 8.0.1-1ubuntu1 Copyright (c) 2000-2025",
            "ffmpeg version n8.1 Copyright",
            "ffmpeg version 9.1-full_build-www.gyan.dev Copyright",
            "ffmpeg version N-121000-g1234abcd Copyright",
        ]
        .map(parse_ffmpeg_version);
        assert_eq!(versions, [Some((8, 0)), Some((8, 1)), Some((9, 1)), None]);
    }

    #[test]
    fn duration_is_read_from_the_input_line() {
        assert_eq!(
            parse_duration_us("Duration: 00:01:02.50, start: 0.000000, bitrate: 1 kb/s"),
            Some(62_500_000)
        );
    }

    #[test]
    fn unknown_duration_is_ignored() {
        assert_eq!(parse_duration_us("Duration: N/A, bitrate: N/A"), None);
    }

    #[test]
    fn stderr_tail_skips_status_lines_and_keeps_the_end() {
        let duration = AtomicU64::new(0);
        let text =
            "  Duration: 00:00:02.00, start: 0\nframe=1 fps=0\rsize=1kB\rError opening output\n";
        let tail = read_stderr(text.as_bytes(), &duration);
        assert_eq!(
            (tail, duration.load(Ordering::Relaxed)),
            (
                vec![
                    "Duration: 00:00:02.00, start: 0".to_owned(),
                    "Error opening output".to_owned()
                ],
                2_000_000
            )
        );
    }
}

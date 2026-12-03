//! Running one conversion: output path, ffmpeg passes, progress, cancel and cleanup.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::ffmpeg::{self, HwAccel, Pass};
use crate::preset::{PostAction, Preset};
use crate::{Error, output_path};

/// ffmpeg stderr lines kept for the error message.
const STDERR_TAIL: usize = 15;

/// Checks that `preset` takes `input`, then picks a free output path and creates its folders.
pub fn prepare(preset: &Preset, input: &Path) -> Result<PathBuf, Error> {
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

    // The C# app numbers the outputs of one job, (n:i) of (n:c); a plain conversion has one.
    let output = output_path::from_template(input, preset.output, &preset.template, 1, 1)?;
    if let Some(folder) = output.parent().filter(|f| !f.as_os_str().is_empty()) {
        fs::create_dir_all(folder)?;
    }
    Ok(output_path::reserve_unique(output))
}

/// Converts `input` into `output` (from [`prepare`]) with the ffmpeg at `ffmpeg_exe`.
/// `on_progress` gets the pass name and the overall fraction done, 0 to 1.
/// On failure or cancel the partial output is removed; intermediate files are always removed.
pub fn convert(
    ffmpeg_exe: &Path,
    preset: &Preset,
    input: &Path,
    output: &Path,
    hw: HwAccel,
    cancel: &AtomicBool,
    on_progress: impl FnMut(&'static str, f32),
) -> Result<(), Error> {
    let result = run_passes(ffmpeg_exe, preset, input, output, hw, cancel, on_progress);
    output_path::release(output);
    result
}

fn run_passes(
    ffmpeg_exe: &Path,
    preset: &Preset,
    input: &Path,
    output: &Path,
    hw: HwAccel,
    cancel: &AtomicBool,
    on_progress: impl FnMut(&'static str, f32),
) -> Result<(), Error> {
    if output.exists() {
        // Never delete a file this job did not write.
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", output.display()),
        )));
    }

    // Intermediate files go in a folder of this job's own, never at a guessable name in a shared temp folder.
    let work_dir = private_temp_dir()?;
    let result = run_passes_in(
        ffmpeg_exe,
        preset,
        input,
        output,
        &work_dir,
        hw,
        cancel,
        on_progress,
    );
    let _ = fs::remove_dir_all(&work_dir);
    result
}

#[expect(clippy::too_many_arguments, reason = "private helper of run_passes")]
fn run_passes_in(
    ffmpeg_exe: &Path,
    preset: &Preset,
    input: &Path,
    output: &Path,
    work_dir: &Path,
    hw: HwAccel,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(&'static str, f32),
) -> Result<(), Error> {
    let passes = ffmpeg::passes(preset, input, output, work_dir, hw)?;
    let count = passes.len() as f32;
    let mut result = Ok(());
    for (index, pass) in passes.iter().enumerate() {
        result = run_pass(ffmpeg_exe, pass, cancel, |fraction| {
            on_progress(pass.name, (index as f32 + fraction) / count);
        });
        if result.is_err() {
            break;
        }
    }

    if result.is_err() {
        let _ = fs::remove_file(output);
    }
    result
}

fn run_pass(
    ffmpeg_exe: &Path,
    pass: &Pass,
    cancel: &AtomicBool,
    mut on_fraction: impl FnMut(f32),
) -> Result<(), Error> {
    let mut child = Command::new(ffmpeg_exe)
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
                let total_us = duration_us.load(Ordering::Relaxed);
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
fn private_temp_dir() -> Result<PathBuf, Error> {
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
        if duration_us.load(Ordering::Relaxed) == 0 {
            if let Some(us) = parse_duration_us(&line) {
                duration_us.store(us, Ordering::Relaxed);
            }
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

//! `morvio`: convert files with Morvio Converter presets from the command line.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Context, bail};
use clap::{Parser, Subcommand, ValueEnum};
use morvio_core::ffmpeg::HwAccel;
use morvio_core::{Preset, job, preset};

#[derive(Parser)]
#[command(
    name = "morvio",
    version,
    about = "Convert files with Morvio Converter presets"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Convert files with a preset
    Convert {
        /// Preset name, with or without its folder (see `morvio presets`)
        #[arg(short, long)]
        preset: String,
        /// Files to convert
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// ffmpeg executable [default: $MORVIO_FFMPEG, else next to morvio, else ffmpeg on PATH]
        #[arg(long)]
        ffmpeg: Option<PathBuf>,
        /// GPU encoder for H.264 (mp4, mkv)
        #[arg(long, value_enum, default_value_t = Gpu::Off)]
        hw_accel: Gpu,
        /// Files converted at the same time [default: half the CPU cores]
        #[arg(short, long)]
        jobs: Option<usize>,
    },
    /// List the presets
    Presets {
        /// Only presets that accept this file extension
        #[arg(long)]
        input: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Gpu {
    Off,
    Cuda,
    Amf,
}

fn main() -> anyhow::Result<()> {
    let presets = preset::defaults()?;
    match Cli::parse().command {
        Command::Presets { input } => {
            let input = input.map(|i| i.trim_start_matches('.').to_owned());
            for p in presets
                .iter()
                .filter(|p| input.as_deref().is_none_or(|ext| p.accepts(ext)))
            {
                println!("{}  -> .{}", p.name, p.output.extension());
            }
            Ok(())
        }
        Command::Convert {
            preset: name,
            files,
            ffmpeg,
            hw_accel,
            jobs,
        } => {
            let preset = preset::find(&presets, &name)
                .with_context(|| format!("no preset named `{name}` (see `morvio presets`)"))?;
            let hw = match hw_accel {
                Gpu::Off => HwAccel::Off,
                Gpu::Cuda => HwAccel::Cuda,
                Gpu::Amf => HwAccel::Amf,
            };
            convert_all(preset, &files, &ffmpeg_exe(ffmpeg), hw, jobs)
        }
    }
}

fn convert_all(
    preset: &Preset,
    files: &[PathBuf],
    ffmpeg: &Path,
    hw: HwAccel,
    jobs: Option<usize>,
) -> anyhow::Result<()> {
    let cancel = Arc::new(AtomicBool::new(false));
    let on_ctrl_c = Arc::clone(&cancel);
    ctrlc::set_handler(move || on_ctrl_c.store(true, Ordering::Relaxed))
        .context("cannot handle Ctrl+C")?;

    let half_cores = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    let workers = jobs.unwrap_or(half_cores).clamp(1, files.len());
    let show_progress = files.len() == 1;
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let result = job::prepare(preset, file).and_then(|output| {
                        job::convert(ffmpeg, preset, file, &output, hw, &cancel, |pass, done| {
                            if show_progress {
                                eprint!("\r{pass}: {:3.0}%", done * 100.0);
                            }
                        })
                        .map(|()| output)
                    });
                    if show_progress {
                        eprintln!();
                    }
                    match result {
                        Ok(output) => println!("{} -> {}", file.display(), output.display()),
                        Err(error) => {
                            eprintln!("{}: {error}", file.display());
                            failed.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
    });

    match failed.into_inner() {
        0 => Ok(()),
        n => bail!("{n} of {} files failed", files.len()),
    }
}

/// `--ffmpeg`, else `$MORVIO_FFMPEG`, else an ffmpeg next to this executable, else `ffmpeg` from PATH.
fn ffmpeg_exe(flag: Option<PathBuf>) -> PathBuf {
    let exe_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    flag.or_else(|| std::env::var_os("MORVIO_FFMPEG").map(PathBuf::from))
        .or_else(|| {
            let beside = std::env::current_exe().ok()?.with_file_name(exe_name);
            beside.is_file().then_some(beside)
        })
        .unwrap_or_else(|| PathBuf::from("ffmpeg"))
}

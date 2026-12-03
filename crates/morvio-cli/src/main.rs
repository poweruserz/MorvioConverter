//! `morvio`: convert files with Morvio Converter presets from the command line.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Context, bail};
use clap::{Parser, Subcommand, ValueEnum};
use morvio_core::ffmpeg::{self, HwAccel};
use morvio_core::queue::{self, Event, Queue, Task};
use morvio_core::{Preset, import, preset};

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
    /// Import your presets from Morvio Converter for Windows
    ImportSettings {
        /// Its settings file [default: %LocalAppData%\MorvioConverter\Settings.user.xml]
        file: Option<PathBuf>,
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
    match Cli::parse().command {
        Command::ImportSettings { file } => import_settings(file),
        Command::Presets { input } => {
            let presets = preset::load()?;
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
            let presets = preset::load()?;
            let preset = preset::find(&presets, &name)
                .with_context(|| format!("no preset named `{name}` (see `morvio presets`)"))?;
            let hw = match hw_accel {
                Gpu::Off => HwAccel::Off,
                Gpu::Cuda => HwAccel::Cuda,
                Gpu::Amf => HwAccel::Amf,
            };
            convert_all(preset, &files, ffmpeg::locate(ffmpeg), hw, jobs)
        }
    }
}

fn convert_all(
    preset: &Preset,
    files: &[PathBuf],
    ffmpeg: PathBuf,
    hw: HwAccel,
    jobs: Option<usize>,
) -> anyhow::Result<()> {
    let cancel = Arc::new(AtomicBool::new(false));
    let on_ctrl_c = Arc::clone(&cancel);
    ctrlc::set_handler(move || on_ctrl_c.store(true, Ordering::Relaxed))
        .context("cannot handle Ctrl+C")?;

    let workers = jobs
        .unwrap_or_else(queue::default_workers)
        .clamp(1, files.len());
    let show_progress = files.len() == 1;
    let failed = Arc::new(AtomicUsize::new(0));
    let names: Arc<[PathBuf]> = files.into();

    let on_failed = Arc::clone(&failed);
    let queue = Queue::new(workers, ffmpeg, hw, move |id, event| {
        let file = names[usize::try_from(id).unwrap_or_default()].display();
        match event {
            Event::Started { .. } => {}
            Event::Progress { step, fraction } => {
                if show_progress {
                    eprint!("\r{step}: {:3.0}%", fraction * 100.0);
                }
            }
            Event::Done { outputs } => {
                if show_progress {
                    eprintln!();
                }
                let outputs: Vec<String> =
                    outputs.iter().map(|o| o.display().to_string()).collect();
                println!("{file} -> {}", outputs.join(", "));
            }
            Event::Failed { error } => {
                if show_progress {
                    eprintln!();
                }
                eprintln!("{file}: {error}");
                on_failed.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    for (id, file) in (0..).zip(files) {
        queue.push(Task {
            id,
            preset: preset.clone(),
            input: file.clone(),
            trim: None,
            cancel: Arc::clone(&cancel),
        });
    }
    queue.finish();

    match failed.load(Ordering::Relaxed) {
        0 => Ok(()),
        n => bail!("{n} of {} files failed", files.len()),
    }
}

fn import_settings(file: Option<PathBuf>) -> anyhow::Result<()> {
    let file = file
        .or_else(import::csharp_settings_path)
        .context("give the settings file to import")?;
    let target = preset::user_presets_path().context("this system has no config folder")?;
    if target.exists() {
        // Never overwrite presets the user may have edited.
        bail!(
            "{} already exists; move it away to import again",
            target.display()
        );
    }

    let xml = std::fs::read_to_string(&file)
        .with_context(|| format!("cannot read {}", file.display()))?;
    // The C# app's own default presets are left out: Morvio ships its own.
    let imported = import::presets(&xml, false)?;
    let count = imported.len();
    let target = preset::save(&preset::with_defaults(imported)?)?;
    println!("{count} presets imported to {}", target.display());
    Ok(())
}

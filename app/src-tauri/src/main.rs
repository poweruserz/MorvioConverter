//! Morvio Converter's desktop app: the files being converted, and the settings.
//!
//! `morvio-app --preset NAME FILE...` converts the files; without them it opens the settings.
//! Only one instance runs: a second launch hands its files to the first.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use morvio_core::ffmpeg::{self, HwAccel};
use morvio_core::queue::{self, Event, Queue, Task};
use morvio_core::{Error, OutputType, Preset, import, output_path, preset};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder};

/// The app's own settings, kept next to the presets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AppSettings {
    /// A culture from `i18n/languages.json`; empty follows the system.
    language: String,
    /// Files converted at the same time; 0 is half the CPU cores. Read at startup.
    max_simultaneous: usize,
    /// Read at startup.
    hardware_acceleration: HwAccel,
    exit_when_done: bool,
    /// 0 to 10 seconds, as in the C# app.
    exit_delay_seconds: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: String::new(),
            max_simultaneous: 0,
            hardware_acceleration: HwAccel::Off,
            exit_when_done: false,
            exit_delay_seconds: 3,
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    preset::user_presets_path().map(|path| path.with_file_name("settings.toml"))
}

/// One file in the progress window. `revision` grows with each change, so the window can drop stale copies.
#[derive(Clone, Serialize)]
struct JobView {
    id: u64,
    revision: u64,
    input: PathBuf,
    preset: String,
    outputs: Vec<PathBuf>,
    /// queued, running, done, failed or cancelled
    state: &'static str,
    step: &'static str,
    progress: f32,
    error: String,
}

struct Job {
    view: JobView,
    cancel: Arc<AtomicBool>,
}

struct AppState {
    jobs: Arc<Mutex<Vec<Job>>>,
    queue: Queue,
    presets: Mutex<Vec<Preset>>,
    settings: Mutex<AppSettings>,
    /// Why the presets file could not be read, for the settings window.
    notice: Option<String>,
    next_id: AtomicU64,
    /// Grows when something should stop a pending automatic exit.
    exit_generation: Arc<AtomicU64>,
}

/// A worker that panicked while holding a lock leaves consistent data behind: the views are plain values.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[tauri::command]
fn jobs(state: State<'_, AppState>) -> Vec<JobView> {
    lock(&state.jobs)
        .iter()
        .map(|job| job.view.clone())
        .collect()
}

#[tauri::command]
fn cancel(state: State<'_, AppState>, id: u64) {
    if let Some(job) = lock(&state.jobs).iter().find(|job| job.view.id == id) {
        job.cancel.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
fn language(state: State<'_, AppState>) -> String {
    lock(&state.settings).language.clone()
}

// Async: on Windows, creating a window in a synchronous command deadlocks WebView2.
#[tauri::command]
async fn open_settings(app: AppHandle) -> Result<(), String> {
    show_settings(&app).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct SettingsData {
    settings: AppSettings,
    presets: Vec<Preset>,
    defaults: Vec<Preset>,
    /// For each output extension, the settings a new preset of that type starts with.
    type_settings: BTreeMap<&'static str, toml::Table>,
    cpu_count: usize,
    notice: Option<String>,
}

#[tauri::command]
fn load_settings(state: State<'_, AppState>) -> Result<SettingsData, String> {
    let type_settings = OutputType::ALL
        .iter()
        .map(|&output| Ok((output.extension(), import::type_settings(output)?)))
        .collect::<Result<_, Error>>()
        .map_err(|e| e.to_string())?;
    Ok(SettingsData {
        settings: lock(&state.settings).clone(),
        presets: lock(&state.presets).clone(),
        defaults: preset::defaults().map_err(|e| e.to_string())?,
        type_settings,
        cpu_count: std::thread::available_parallelism().map_or(1, |n| n.get()),
        notice: state.notice.clone(),
    })
}

#[tauri::command]
fn save_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
    presets: Vec<Preset>,
) -> Result<(), String> {
    check_names(&presets)?;
    preset::save(&presets).map_err(|e| e.to_string())?;
    let path = settings_path().ok_or("this system has no config folder")?;
    let text = toml::to_string(&settings).map_err(|e| e.to_string())?;
    // Replaced whole, so a crash cannot leave half a file.
    let partial = path.with_extension("toml.partial");
    std::fs::write(&partial, text)
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    *lock(&state.presets) = presets;
    *lock(&state.settings) = settings;
    Ok(())
}

/// Every preset needs a name, with no empty folder in it, and no two may share one.
fn check_names(presets: &[Preset]) -> Result<(), String> {
    for (index, preset) in presets.iter().enumerate() {
        if preset.name.split('/').any(|part| part.trim().is_empty()) {
            return Err(format!("preset {} has no name", index + 1));
        }
        if presets[..index].iter().any(|p| p.name == preset.name) {
            return Err(format!("two presets are named `{}`", preset.name));
        }
    }
    Ok(())
}

fn show_window(app: &AppHandle, label: &str, page: &str, size: (f64, f64)) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(label) {
        window.unminimize()?;
        window.show()?;
        return window.set_focus();
    }
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title("Morvio Converter")
        .inner_size(size.0, size.1)
        .min_inner_size(420.0, 240.0)
        .build()?;
    Ok(())
}

fn show_settings(app: &AppHandle) -> tauri::Result<()> {
    // As the C# app: opening the settings keeps the app open.
    stop_pending_exit(app);
    show_window(app, "settings", "settings.html", (960.0, 680.0))
}

fn stop_pending_exit(app: &AppHandle) {
    app.state::<AppState>()
        .exit_generation
        .fetch_add(1, Ordering::Relaxed);
    let _ = app.emit("exit-countdown", 0);
}

/// `--preset NAME FILE...` converts the files; anything else opens the settings.
fn handle_launch(app: &AppHandle, args: &[String], cwd: &Path) {
    let mut preset = None;
    let mut files = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--preset" {
            preset = args.next().cloned();
        } else {
            files.push(cwd.join(arg));
        }
    }
    let shown = match preset {
        Some(name) if !files.is_empty() => {
            let shown = show_window(app, "main", "index.html", (640.0, 420.0));
            add_jobs(app, &name, files);
            shown
        }
        _ => show_settings(app),
    };
    if let Err(error) = shown {
        eprintln!("cannot open the window: {error}");
    }
}

fn add_jobs(app: &AppHandle, preset_name: &str, files: Vec<PathBuf>) {
    stop_pending_exit(app);
    let state = app.state::<AppState>();
    let preset = preset::find(&lock(&state.presets), preset_name).cloned();
    for input in files {
        let id = state.next_id.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut view = JobView {
            id,
            revision: 0,
            input: input.clone(),
            preset: preset_name.to_owned(),
            outputs: Vec::new(),
            state: "queued",
            step: "",
            progress: 0.0,
            error: String::new(),
        };
        if preset.is_none() {
            view.state = "failed";
            view.error = format!("no preset named `{preset_name}`");
        }
        let _ = app.emit("job", &view);
        lock(&state.jobs).push(Job {
            view,
            cancel: Arc::clone(&cancel),
        });
        if let Some(preset) = &preset {
            state.queue.push(Task {
                id,
                preset: preset.clone(),
                input,
                cancel,
            });
        }
    }
}

/// Keeps each job's view up to date and tells the windows; runs on the queue's workers.
fn on_event(app: AppHandle, jobs: Arc<Mutex<Vec<Job>>>) -> impl Fn(u64, Event<'_>) + Send + Sync {
    move |id, event| {
        let view = {
            let mut jobs = lock(&jobs);
            let Some(job) = jobs.iter_mut().find(|job| job.view.id == id) else {
                return;
            };
            let view = &mut job.view;
            view.revision += 1;
            match event {
                Event::Started { outputs } => {
                    view.state = "running";
                    view.outputs = outputs.to_vec();
                }
                Event::Progress { step, fraction } => {
                    view.step = step;
                    view.progress = fraction;
                }
                Event::Done { outputs } => {
                    view.state = "done";
                    view.outputs = outputs.to_vec();
                    view.progress = 1.0;
                }
                Event::Failed { error } => {
                    view.state = if matches!(error, Error::Cancelled) {
                        "cancelled"
                    } else {
                        "failed"
                    };
                    view.error = error.to_string();
                }
            }
            view.clone()
        };
        let _ = app.emit("job", &view);
        if matches!(view.state, "done" | "failed" | "cancelled") {
            exit_if_all_done(&app);
        }
    }
}

/// As the C# app: when the setting is on and every conversion succeeded, exit after a countdown.
fn exit_if_all_done(app: &AppHandle) {
    let state = app.state::<AppState>();
    let settings = lock(&state.settings).clone();
    if !settings.exit_when_done || lock(&state.jobs).iter().any(|job| job.view.state != "done") {
        return;
    }
    let generation = Arc::clone(&state.exit_generation);
    let started = generation.load(Ordering::Relaxed);
    let app = app.clone();
    std::thread::spawn(move || {
        for left in (1..=settings.exit_delay_seconds.min(10)).rev() {
            if generation.load(Ordering::Relaxed) != started {
                return;
            }
            let _ = app.emit("exit-countdown", left);
            std::thread::sleep(Duration::from_secs(1));
        }
        if generation.load(Ordering::Relaxed) == started {
            app.exit(0);
        }
    });
}

/// Cancels what is left, so no ffmpeg outlives the app and no half-written file stays behind.
fn stop_jobs(app: &AppHandle) {
    let state = app.state::<AppState>();
    for job in lock(&state.jobs).iter() {
        job.cancel.store(true, Ordering::Relaxed);
    }
    // A running conversion notices within a progress line, about half a second.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline
        && lock(&state.jobs)
            .iter()
            .any(|job| job.view.state == "running")
    {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The presets, or the defaults if the file cannot be read; the broken file is kept aside, never overwritten.
fn load_presets() -> (Vec<Preset>, Option<String>) {
    match preset::load() {
        Ok(presets) => (presets, None),
        Err(error) => {
            let mut notice =
                format!("Your presets could not be read ({error}); the default presets are used.");
            if let Some(path) = preset::user_presets_path() {
                // A free name, so an earlier broken file is not replaced.
                let aside = output_path::reserve_unique(path.with_extension("toml.broken"));
                if std::fs::rename(&path, &aside).is_ok() {
                    notice.push_str(&format!(" Your file was moved to {}.", aside.display()));
                }
                output_path::release(&aside);
            }
            (preset::defaults().unwrap_or_default(), Some(notice))
        }
    }
}

fn main() -> tauri::Result<()> {
    let settings: AppSettings = settings_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default();

    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            // Off the event loop: creating a window from its handler deadlocks WebView2 on Windows.
            let app = app.clone();
            std::thread::spawn(move || {
                handle_launch(&app, argv.get(1..).unwrap_or_default(), Path::new(&cwd));
            });
        }));
    #[cfg(debug_assertions)]
    let builder = builder.plugin(
        // Local connections only: the bridge has no authentication.
        tauri_plugin_mcp_bridge::Builder::new()
            .bind_address("127.0.0.1")
            .build(),
    );

    let app = builder
        .invoke_handler(tauri::generate_handler![
            jobs,
            cancel,
            language,
            open_settings,
            load_settings,
            save_settings
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            let jobs = Arc::new(Mutex::new(Vec::new()));
            let workers = match settings.max_simultaneous {
                0 => queue::default_workers(),
                n => n,
            };
            let queue = Queue::new(
                workers,
                ffmpeg::locate(None),
                settings.hardware_acceleration,
                on_event(handle.clone(), Arc::clone(&jobs)),
            );
            let (presets, notice) = load_presets();
            app.manage(AppState {
                jobs,
                queue,
                presets: Mutex::new(presets),
                settings: Mutex::new(settings),
                notice,
                next_id: AtomicU64::new(0),
                exit_generation: Arc::new(AtomicU64::new(0)),
            });
            let args: Vec<String> = std::env::args().skip(1).collect();
            let cwd = std::env::current_dir().unwrap_or_default();
            handle_launch(&handle, &args, &cwd);
            Ok(())
        })
        .build(tauri::generate_context!())?;
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            stop_jobs(app);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_settings_take_their_defaults() {
        let settings: AppSettings = toml::from_str("exit_when_done = true").unwrap();
        let expected = AppSettings {
            exit_when_done: true,
            ..AppSettings::default()
        };
        assert_eq!(settings, expected);
    }

    #[test]
    fn presets_need_distinct_names_without_empty_folders() {
        let mut presets = preset::defaults().unwrap();
        assert_eq!(check_names(&presets), Ok(()));
        presets[1].name = presets[0].name.clone();
        assert!(check_names(&presets).is_err());
        presets[1].name = "Video/".to_owned();
        assert!(check_names(&presets).is_err());
    }
}

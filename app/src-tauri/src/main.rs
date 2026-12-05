//! Morvio Converter's desktop app: one window to add files, pick formats, follow the
//! conversions, and edit the presets and settings.
//!
//! `morvio-app --preset NAME FILE...` (the right-click menus) starts converting the files at once.
//! Only one instance runs: a second launch hands its files to the first.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod history;
mod playback;
mod previews;
mod shell_menu;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use morvio_core::ffmpeg::{self, HwAccel, Trim};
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

/// One file being converted. `revision` grows with each change, so the window can drop stale copies.
#[derive(Clone, Serialize)]
struct JobView {
    id: u64,
    revision: u64,
    input: PathBuf,
    input_size: u64,
    preset: String,
    outputs: Vec<PathBuf>,
    /// All outputs together, once done.
    output_size: u64,
    /// queued, running, done, failed or cancelled
    state: &'static str,
    step: &'static str,
    progress: f32,
    error: String,
    /// The error in the window's words, when it has them.
    reason: Option<Reason>,
}

/// A failure the window words in the user's language: a strings.json key and the sizes, in bytes,
/// that go in it.
#[derive(Clone, Serialize)]
struct Reason {
    key: &'static str,
    sizes: Vec<u64>,
}

fn reason(error: &Error) -> Option<Reason> {
    let (key, sizes) = match *error {
        Error::FitImpossible { needed_bytes } => ("FitImpossible", vec![needed_bytes]),
        Error::FitTooLarge { actual, target } => ("FitTooLarge", vec![actual, target]),
        _ => return None,
    };
    Some(Reason { key, sizes })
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

/// The user is doing something: a pending automatic exit stops.
#[tauri::command]
fn keep_open(app: AppHandle) {
    stop_pending_exit(&app);
}

/// A file the user added, with the presets that can convert it.
#[derive(Serialize)]
struct FileInfo {
    path: PathBuf,
    size: u64,
    presets: Vec<String>,
}

/// Most files one drop adds, so dropping a whole drive does not stall the window.
const MAX_FILES: usize = 2000;

/// The files among `paths`, in order, with folders opened recursively. Hidden entries and
/// links to folders inside them are skipped, so a link cannot loop.
fn expand(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending: Vec<PathBuf> = paths.into_iter().rev().collect();
    while let Some(path) = pending.pop() {
        if files.len() == MAX_FILES {
            break;
        }
        if path.is_file() {
            files.push(path);
        } else if let Ok(entries) = std::fs::read_dir(&path) {
            let mut children: Vec<PathBuf> = entries
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|child| {
                    let hidden = child
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with('.'));
                    !hidden && !(child.is_symlink() && child.is_dir())
                })
                .collect();
            children.sort();
            pending.extend(children.into_iter().rev());
        }
    }
    files
}

// Async, so a large folder is read off the window's thread.
#[tauri::command]
async fn inspect(state: State<'_, AppState>, paths: Vec<PathBuf>) -> Result<Vec<FileInfo>, String> {
    let presets = lock(&state.presets).clone();
    Ok(expand(paths)
        .into_iter()
        .map(|path| {
            let extension = path
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            FileInfo {
                size: std::fs::metadata(&path).map_or(0, |m| m.len()),
                presets: presets
                    .iter()
                    .filter(|p| p.accepts(&extension))
                    .map(|p| p.name.clone())
                    .collect(),
                path,
            }
        })
        .collect())
}

#[derive(Deserialize)]
struct ConvertRequest {
    path: PathBuf,
    /// The recipe as the window shows it, with this file's edits.
    preset: Preset,
    /// The part of the file to convert, when it is trimmed.
    #[serde(default)]
    trim: Option<Trim>,
}

/// Starts converting the files; returns their job ids, in order.
#[tauri::command]
fn convert(app: AppHandle, files: Vec<ConvertRequest>) -> Vec<u64> {
    files
        .into_iter()
        .map(|file| add_job(&app, Ok(file.preset), file.path, file.trim))
        .collect()
}

#[tauri::command]
fn clear_finished(state: State<'_, AppState>) {
    lock(&state.jobs).retain(|job| matches!(job.view.state, "queued" | "running"));
}

/// The first output of a finished job: the window can only open files the app wrote.
fn finished_output(state: &AppState, id: u64) -> Result<PathBuf, String> {
    lock(&state.jobs)
        .iter()
        .find(|job| job.view.id == id && job.view.state == "done")
        .and_then(|job| job.view.outputs.first().cloned())
        .ok_or_else(|| "this conversion has no finished file".to_owned())
}

#[tauri::command]
fn reveal(state: State<'_, AppState>, id: u64) -> Result<(), String> {
    tauri_plugin_opener::reveal_item_in_dir(finished_output(&state, id)?).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_output(state: State<'_, AppState>, id: u64) -> Result<(), String> {
    tauri_plugin_opener::open_path(finished_output(&state, id)?, None::<&str>)
        .map_err(|e| e.to_string())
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

fn show_window(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.unminimize()?;
        window.show()?;
        return window.set_focus();
    }
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Morvio Converter")
        .inner_size(1040.0, 700.0)
        .min_inner_size(720.0, 480.0)
        .build()?;
    Ok(())
}

fn stop_pending_exit(app: &AppHandle) {
    app.state::<AppState>()
        .exit_generation
        .fetch_add(1, Ordering::Relaxed);
    let _ = app.emit("exit-countdown", 0);
}

/// The preset and files a launch asks for. `--file-list PATH` names a file holding one path per
/// line, for selections too long for a command line; it is deleted once read.
fn launch_request(args: &[String], cwd: &Path) -> (Option<String>, Vec<PathBuf>) {
    let mut preset = None;
    let mut files = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--preset" {
            preset = args.next().cloned();
        } else if arg == "--file-list" {
            let Some(list) = args.next().map(|list| cwd.join(list)) else {
                continue;
            };
            match std::fs::read_to_string(&list) {
                Ok(text) => {
                    let lines = text.lines().filter(|line| !line.trim().is_empty());
                    files.extend(lines.map(|line| cwd.join(line)));
                    let _ = std::fs::remove_file(&list);
                }
                Err(error) => eprintln!("cannot read the file list {}: {error}", list.display()),
            }
        } else {
            files.push(cwd.join(arg));
        }
    }
    (preset, files)
}

/// `--preset NAME FILE...` starts converting the files; anything else just shows the window.
fn handle_launch(app: &AppHandle, args: &[String], cwd: &Path) {
    let (preset, files) = launch_request(args, cwd);
    // A new launch, with or without files, means the user wants the app open.
    stop_pending_exit(app);
    if let Err(error) = show_window(app) {
        eprintln!("cannot open the window: {error}");
    }
    if let Some(name) = preset {
        let state = app.state::<AppState>();
        // The right-click menu lists the presets file as it is now, and another program
        // (`morvio import-settings`, an editor) may have changed it since the app started.
        if let Ok(fresh) = preset::load() {
            *lock(&state.presets) = fresh;
        }
        let found = preset::find(&lock(&state.presets), &name).cloned();
        for file in files {
            add_job(app, found.clone().ok_or_else(|| name.clone()), file, None);
        }
    }
}

/// Queues `input`; `preset` is the recipe to use, or the name of one that does not exist.
fn add_job(
    app: &AppHandle,
    preset: Result<Preset, String>,
    input: PathBuf,
    trim: Option<Trim>,
) -> u64 {
    stop_pending_exit(app);
    let state = app.state::<AppState>();
    let id = state.next_id.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut view = JobView {
        id,
        revision: 0,
        input_size: std::fs::metadata(&input).map_or(0, |m| m.len()),
        input: input.clone(),
        preset: match &preset {
            Ok(preset) => preset.name.clone(),
            Err(name) => name.clone(),
        },
        outputs: Vec::new(),
        output_size: 0,
        state: "queued",
        step: "",
        progress: 0.0,
        error: String::new(),
        reason: None,
    };
    if let Err(name) = &preset {
        view.state = "failed";
        view.error = format!("no preset named `{name}`");
    }
    let _ = app.emit("job", &view);
    lock(&state.jobs).push(Job {
        view,
        cancel: Arc::clone(&cancel),
    });
    if let Ok(preset) = preset {
        state.queue.push(Task {
            id,
            preset,
            input,
            trim,
            cancel,
        });
    }
    id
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
                    view.output_size = outputs
                        .iter()
                        .map(|o| std::fs::metadata(o).map_or(0, |m| m.len()))
                        .sum();
                    view.progress = 1.0;
                }
                Event::Failed { error } => {
                    view.state = if matches!(error, Error::Cancelled) {
                        "cancelled"
                    } else {
                        "failed"
                    };
                    view.error = error.to_string();
                    view.reason = reason(error);
                }
            }
            view.clone()
        };
        // Recorded first, so a History open in the window finds it when the event comes.
        if view.state == "done" {
            app.state::<history::History>().add(history::Entry {
                id: 0,
                input: view.input.clone(),
                outputs: view.outputs.clone(),
                input_size: view.input_size,
                output_size: view.output_size,
                recipe: view.preset.clone(),
                finished: history::now(),
            });
        }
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

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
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
            clear_finished,
            convert,
            inspect,
            keep_open,
            language,
            load_settings,
            open_output,
            reveal,
            save_settings,
            shell_menu::shell_menu,
            shell_menu::set_shell_menu,
            previews::facts,
            previews::thumbnail,
            previews::preview,
            previews::filmstrip,
            previews::waveform,
            previews::estimate,
            playback::allow_playback,
            playback::playback_copy,
            playback::drop_playback_copy,
            history::history,
            history::forget,
            history::open_path,
            history::reveal_path
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            app.manage(history::History::load(
                settings_path().map(|path| path.with_file_name("history.jsonl")),
            ));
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
            app.manage(previews::Previews::default());
            if let Some(folder) = playback::folder(&handle) {
                playback::clear(&folder);
            }
            app.manage(playback::Copies::default());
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
            app.state::<playback::Copies>().stop_all();
            if let Some(folder) = playback::folder(app) {
                playback::clear(&folder);
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fit_failure_is_worded_by_the_window() {
        let refusal = reason(&Error::FitImpossible {
            needed_bytes: 7_000_000,
        })
        .unwrap();
        assert_eq!(
            (refusal.key, refusal.sizes),
            ("FitImpossible", vec![7_000_000])
        );
        let over = reason(&Error::FitTooLarge {
            actual: 26_000_000,
            target: 25_000_000,
        })
        .unwrap();
        assert_eq!(
            (over.key, over.sizes),
            ("FitTooLarge", vec![26_000_000, 25_000_000])
        );
        assert!(reason(&Error::Cancelled).is_none());
    }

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
    fn folders_open_into_their_files_in_order_without_hidden_ones() {
        let root = std::env::temp_dir().join(format!("morvio-expand-{}", std::process::id()));
        for dir in ["b", ".hidden"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in ["c.mp3", "a.mov", "b/d.png", ".hidden/e.png"] {
            std::fs::write(root.join(file), b"x").unwrap();
        }
        let files = expand(vec![root.join("c.mp3"), root.clone()]);
        std::fs::remove_dir_all(&root).unwrap();
        let expected: Vec<PathBuf> = ["c.mp3", "a.mov", "b/d.png", "c.mp3"]
            .iter()
            .map(|f| root.join(f))
            .collect();
        assert_eq!(files, expected);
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

    #[test]
    fn a_file_list_adds_its_paths_and_is_deleted() {
        let list = std::env::temp_dir().join(format!("morvio-list-{}.txt", std::process::id()));
        // Relative lines keep the test the same on every system; Explorer writes absolute ones.
        std::fs::write(&list, "a b/çiçek.mp4\n\nc.mov\n").unwrap();
        let args = ["--preset", "To Mp4", "--file-list", list.to_str().unwrap()].map(String::from);
        let (preset, files) = launch_request(&args, Path::new("C:/videos"));
        assert_eq!(preset.as_deref(), Some("To Mp4"));
        assert_eq!(
            files,
            [
                PathBuf::from("C:/videos/a b/çiçek.mp4"),
                PathBuf::from("C:/videos/c.mov")
            ]
        );
        assert!(!list.exists());
    }

    #[test]
    fn files_on_the_command_line_keep_their_order() {
        let args = ["--preset", "To Mp3", "b.wav", "a.wav"].map(String::from);
        let (_, files) = launch_request(&args, Path::new("C:/music"));
        assert_eq!(
            files,
            [
                PathBuf::from("C:/music/b.wav"),
                PathBuf::from("C:/music/a.wav")
            ]
        );
    }
}

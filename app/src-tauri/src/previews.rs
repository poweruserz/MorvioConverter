//! Facts and previews of the files in the window. Each is made once per version of a file
//! (its path and modified time) and kept in memory; ffmpeg work runs on a blocking thread.
//! shortcut: the caches are never emptied; bound them when memory use shows up.

use std::collections::HashMap;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use morvio_core::ffmpeg::Trim;
use morvio_core::media::{self, Facts};
use morvio_core::{Error, Preset, estimate as size, ffmpeg, images};
use serde::Serialize;
use tauri::{AppHandle, Manager};

/// Queue thumbnails and filmstrip frames are this wide; the stage's large picture is wider.
const SMALL: u32 = 160;
const LARGE: u32 = 960;
const FILMSTRIP_FRAMES: usize = 40;
const WAVEFORM_PEAKS: usize = 1000;

type Key = (PathBuf, Option<SystemTime>);

#[derive(Default)]
pub struct Previews {
    facts: Mutex<HashMap<Key, Facts>>,
    thumbnails: Mutex<HashMap<Key, String>>,
    stills: Mutex<HashMap<Key, String>>,
    filmstrips: Mutex<HashMap<Key, Vec<String>>>,
    waveforms: Mutex<HashMap<Key, Vec<f32>>>,
    /// The newest estimate's number and the flag that stops it when a newer one comes.
    estimating: Mutex<(u64, Arc<AtomicBool>)>,
}

fn key(path: &Path) -> Key {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    (path.to_path_buf(), modified)
}

/// The cached value, or a new one from `make`; failures are not kept, so a retry runs again.
fn cached<K: Eq + Hash, T: Clone>(
    map: &Mutex<HashMap<K, T>>,
    key: K,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if let Some(value) = crate::lock(map).get(&key) {
        return Ok(value.clone());
    }
    let value = make()?;
    crate::lock(map).insert(key, value.clone());
    Ok(value)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

fn data_url(jpeg: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg))
}

fn ffmpeg_exe() -> PathBuf {
    ffmpeg::locate(None)
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

/// Images the core decodes itself, and PDFs: shown from a still, not an ffmpeg frame.
fn is_still(path: &Path) -> bool {
    let ext = extension(path);
    ext == "pdf"
        || (images::IMAGE_INPUTS.contains(&ext.as_str())
            && !images::FFMPEG_DECODED.contains(&ext.as_str()))
}

fn facts_of(app: &AppHandle, path: &Path) -> Result<Facts, String> {
    let previews = app.state::<Previews>();
    cached(&previews.facts, key(path), || {
        media::facts(&ffmpeg_exe(), path).map_err(|e| e.to_string())
    })
}

/// A picture of `path` `width` pixels wide: the still of an image or PDF, else the frame at `at`
/// seconds (the middle when none is given). Empty for a file with no picture, such as a song.
fn picture(app: &AppHandle, path: &Path, at: Option<f64>, width: u32) -> Result<String, String> {
    if is_still(path) {
        return media::still(path, width)
            .map(|jpeg| data_url(&jpeg))
            .map_err(|e| e.to_string());
    }
    let facts = facts_of(app, path)?;
    if facts.width.is_none() {
        return Ok(String::new());
    }
    // A time asked for is the playhead, where a trim would cut: that very frame. Otherwise the
    // keyframe nearest the middle stands for the whole file.
    let jpeg = match at {
        Some(at) => media::exact_frame(&ffmpeg_exe(), path, at, width),
        None => media::frame(
            &ffmpeg_exe(),
            path,
            facts.duration.unwrap_or(0.0) / 2.0,
            width,
        ),
    };
    jpeg.map(|jpeg| data_url(&jpeg)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn facts(app: AppHandle, path: PathBuf) -> Result<Facts, String> {
    blocking(move || facts_of(&app, &path)).await
}

/// The queue's thumbnail: a data URL, or empty when the file has no picture.
#[tauri::command]
pub async fn thumbnail(app: AppHandle, path: PathBuf) -> Result<String, String> {
    blocking(move || {
        let previews = app.state::<Previews>();
        cached(&previews.thumbnails, key(&path), || {
            picture(&app, &path, None, SMALL)
        })
    })
    .await
}

/// The stage's large picture: of the frame at `at` seconds for a video, kept only for stills.
#[tauri::command]
pub async fn preview(app: AppHandle, path: PathBuf, at: Option<f64>) -> Result<String, String> {
    blocking(move || {
        if !is_still(&path) {
            return picture(&app, &path, at, LARGE);
        }
        let previews = app.state::<Previews>();
        cached(&previews.stills, key(&path), || {
            picture(&app, &path, None, LARGE)
        })
    })
    .await
}

/// Frames spread over a video, as data URLs; none for a file without video.
#[tauri::command]
pub async fn filmstrip(app: AppHandle, path: PathBuf) -> Result<Vec<String>, String> {
    blocking(move || {
        let previews = app.state::<Previews>();
        cached(&previews.filmstrips, key(&path), || {
            let facts = facts_of(&app, &path)?;
            let (Some(_), Some(duration)) = (facts.video_codec, facts.duration) else {
                return Ok(Vec::new());
            };
            let frames = media::filmstrip(&ffmpeg_exe(), &path, duration, FILMSTRIP_FRAMES, SMALL)
                .map_err(|e| e.to_string())?;
            Ok(frames.iter().map(|jpeg| data_url(jpeg)).collect())
        })
    })
    .await
}

/// Peaks of the sound from 0 to 1; none for a file without sound.
#[tauri::command]
pub async fn waveform(app: AppHandle, path: PathBuf) -> Result<Vec<f32>, String> {
    blocking(move || {
        let previews = app.state::<Previews>();
        cached(&previews.waveforms, key(&path), || {
            if facts_of(&app, &path)?.audio_codec.is_none() {
                return Ok(Vec::new());
            }
            media::waveform(&ffmpeg_exe(), &path, WAVEFORM_PEAKS).map_err(|e| e.to_string())
        })
    })
    .await
}

/// Why there is no estimate: `needed_bytes` is the smallest target that works when the target
/// size is too small.
#[derive(Debug, Serialize)]
pub struct Refusal {
    needed_bytes: Option<u64>,
    message: String,
}

impl From<String> for Refusal {
    fn from(message: String) -> Self {
        Self {
            needed_bytes: None,
            message,
        }
    }
}

/// The likely size of converting `path` with `preset` and `trim`, or none when there is no good
/// guess. Each call stops the estimate of any call with a lower `generation`, which then gives none.
#[tauri::command]
pub async fn estimate(
    app: AppHandle,
    path: PathBuf,
    preset: Preset,
    trim: Option<Trim>,
    generation: u64,
) -> Result<Option<u64>, Refusal> {
    let cancel = {
        let previews = app.state::<Previews>();
        let mut newest = crate::lock(&previews.estimating);
        if generation < newest.0 {
            return Ok(None);
        }
        newest.1.store(true, Ordering::Relaxed);
        *newest = (generation, Arc::new(AtomicBool::new(false)));
        Arc::clone(&newest.1)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let facts = facts_of(&app, &path)?;
        match size::estimate(&ffmpeg_exe(), &preset, &path, &facts, trim, &cancel) {
            Ok(bytes) => Ok(bytes),
            Err(Error::Cancelled) => Ok(None),
            Err(error @ Error::FitImpossible { needed_bytes }) => Err(Refusal {
                needed_bytes: Some(needed_bytes),
                message: error.to_string(),
            }),
            Err(error) => Err(error.to_string().into()),
        }
    })
    .await
    .map_err(|e| Refusal::from(e.to_string()))?
}

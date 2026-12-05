//! Facts and previews of the files in the window. Each is made once per version of a file
//! (its path and modified time) and kept in memory, the most recently used few of each kind;
//! ffmpeg work runs on a blocking thread.

use std::collections::VecDeque;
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

pub(crate) type Key = (PathBuf, Option<SystemTime>);

/// The newest `limit` values used, newest last.
struct Cache<K, T> {
    limit: usize,
    entries: Mutex<VecDeque<(K, T)>>,
}

impl<K: PartialEq, T: Clone> Cache<K, T> {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            entries: Mutex::default(),
        }
    }

    /// The cached value, or a new one from `make`; failures are not kept, so a retry runs again.
    fn get_or_make(&self, key: K, make: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        {
            let mut entries = crate::lock(&self.entries);
            if let Some(index) = entries.iter().position(|(k, _)| *k == key)
                && let Some(entry) = entries.remove(index)
            {
                let value = entry.1.clone();
                entries.push_back(entry);
                return Ok(value);
            }
        }
        let value = make()?;
        let mut entries = crate::lock(&self.entries);
        entries.push_back((key, value.clone()));
        if entries.len() > self.limit {
            entries.pop_front();
        }
        Ok(value)
    }
}

pub struct Previews {
    facts: Cache<Key, Facts>,
    /// About 10 KB each.
    thumbnails: Cache<Key, String>,
    /// About 150 KB each.
    stills: Cache<Key, String>,
    /// Video frames on the stage, by time; about 150 KB each. Going back to a file shows its frame at once.
    frames: Cache<(Key, Option<u64>), String>,
    /// About 200 KB each.
    filmstrips: Cache<Key, Vec<String>>,
    waveforms: Cache<Key, Vec<f32>>,
    /// The flag that stops the running estimate when a newer one comes.
    estimating: Mutex<Arc<AtomicBool>>,
}

impl Default for Previews {
    fn default() -> Self {
        Self {
            facts: Cache::new(1000),
            thumbnails: Cache::new(1000),
            stills: Cache::new(20),
            frames: Cache::new(20),
            filmstrips: Cache::new(20),
            waveforms: Cache::new(100),
            estimating: Mutex::default(),
        }
    }
}

impl Previews {
    /// Stops the estimate that is running, if any, and gives the flag that stops the new one.
    /// The order is kept here: the window numbers its requests from 1 again when it reloads.
    fn next_estimate(&self) -> Arc<AtomicBool> {
        let mut running = crate::lock(&self.estimating);
        running.store(true, Ordering::Relaxed);
        *running = Arc::new(AtomicBool::new(false));
        Arc::clone(&running)
    }
}

pub(crate) fn key(path: &Path) -> Key {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    (path.to_path_buf(), modified)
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

/// Images and PDFs: shown from a still, not a video frame.
fn is_still(path: &Path) -> bool {
    let ext = extension(path);
    ext == "pdf" || images::IMAGE_INPUTS.contains(&ext.as_str())
}

pub(crate) fn facts_of(app: &AppHandle, path: &Path) -> Result<Facts, String> {
    let previews = app.state::<Previews>();
    previews.facts.get_or_make(key(path), || {
        media::facts(&ffmpeg_exe(), path).map_err(|e| e.to_string())
    })
}

/// A picture of `path` `width` pixels wide: the still of an image or PDF, else the frame at `at`
/// seconds (the middle when none is given). Empty for a file with no picture, such as a song.
fn picture(app: &AppHandle, path: &Path, at: Option<f64>, width: u32) -> Result<String, String> {
    if is_still(path) {
        return media::still(&ffmpeg_exe(), path, width)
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
        previews
            .thumbnails
            .get_or_make(key(&path), || picture(&app, &path, None, SMALL))
    })
    .await
}

/// The stage's large picture: of the frame at `at` seconds for a video.
#[tauri::command]
pub async fn preview(app: AppHandle, path: PathBuf, at: Option<f64>) -> Result<String, String> {
    blocking(move || {
        let previews = app.state::<Previews>();
        if !is_still(&path) {
            return previews
                .frames
                .get_or_make((key(&path), at.map(f64::to_bits)), || {
                    picture(&app, &path, at, LARGE)
                });
        }
        previews
            .stills
            .get_or_make(key(&path), || picture(&app, &path, None, LARGE))
    })
    .await
}

/// Frames spread over a video, as data URLs; none for a file without video.
#[tauri::command]
pub async fn filmstrip(app: AppHandle, path: PathBuf) -> Result<Vec<String>, String> {
    blocking(move || {
        let previews = app.state::<Previews>();
        previews.filmstrips.get_or_make(key(&path), || {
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
        previews.waveforms.get_or_make(key(&path), || {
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
/// guess. Each call stops the estimate of the call before, which then gives none.
#[tauri::command]
pub async fn estimate(
    app: AppHandle,
    path: PathBuf,
    preset: Preset,
    trim: Option<Trim>,
) -> Result<Option<u64>, Refusal> {
    let cancel = app.state::<Previews>().next_estimate();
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn key_of(name: &str) -> Key {
        (PathBuf::from(name), None)
    }

    #[test]
    fn the_least_recently_used_goes_past_the_limit() {
        let cache = Cache::new(2);
        let made = Cell::new(0);
        let get = |name: &str| {
            cache
                .get_or_make(key_of(name), || {
                    made.set(made.get() + 1);
                    Ok(name.to_owned())
                })
                .unwrap()
        };
        get("a.mp4");
        get("b.mp4");
        get("a.mp4");
        get("c.mp4");
        assert_eq!(made.get(), 3);
        get("a.mp4");
        assert_eq!(made.get(), 3, "a was used last, so b went");
        get("b.mp4");
        assert_eq!(made.get(), 4);
    }

    /// The window numbers its requests from 1 again when it reloads; the order is kept here.
    #[test]
    fn each_estimate_stops_the_one_before() {
        let previews = Previews::default();
        let first = previews.next_estimate();
        let second = previews.next_estimate();
        assert!(first.load(Ordering::Relaxed));
        assert!(!second.load(Ordering::Relaxed));
    }
}

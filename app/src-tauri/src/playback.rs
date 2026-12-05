//! Playing queue files in the window. The window's own player reads a file only once it is
//! allowed here, one at a time. A file it cannot play gets a copy made with ffmpeg in
//! `<app cache>/previews`, which is emptied at start and at exit.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use morvio_core::{Error, ffmpeg, media};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};

use crate::previews::{Key, facts_of, key};

/// A copy being made (with the flag that stops it) or made, one per version of a file.
struct Entry {
    key: Key,
    output: PathBuf,
    cancel: Arc<AtomicBool>,
    made: bool,
}

#[derive(Default)]
pub struct Copies {
    /// Names the copies, so no file is named after a queue file's path.
    next: AtomicU64,
    entries: Mutex<Vec<Entry>>,
}

impl Copies {
    fn made(&self, key: &Key) -> Option<PathBuf> {
        crate::lock(&self.entries)
            .iter()
            .find(|e| e.made && e.key == *key)
            .map(|e| e.output.clone())
    }

    /// Notes a copy of `key` being made at `output`; the flag stops it.
    fn start(&self, key: Key, output: PathBuf) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        crate::lock(&self.entries).push(Entry {
            key,
            output,
            cancel: Arc::clone(&cancel),
            made: false,
        });
        cancel
    }

    /// Keeps the copy at `output` when it worked and was not forgotten meanwhile.
    fn finish(&self, output: &Path, worked: bool) -> bool {
        let mut entries = crate::lock(&self.entries);
        let Some(index) = entries.iter().position(|e| e.output == output) else {
            return false;
        };
        if worked && !entries[index].cancel.load(Ordering::Relaxed) {
            entries[index].made = true;
            return true;
        }
        entries.remove(index);
        false
    }

    /// Stops a copy of `path` being made, and gives back its made copies to delete.
    fn forget(&self, path: &Path) -> Vec<PathBuf> {
        let mut entries = crate::lock(&self.entries);
        for entry in entries.iter().filter(|e| e.key.0 == path) {
            entry.cancel.store(true, Ordering::Relaxed);
        }
        let (gone, kept) = std::mem::take(&mut *entries)
            .into_iter()
            .partition(|e| e.made && e.key.0 == path);
        *entries = kept;
        gone.into_iter().map(|e: Entry| e.output).collect()
    }

    /// Stops every copy being made and waits for them, so no ffmpeg outlives the app.
    pub fn stop_all(&self) {
        for entry in crate::lock(&self.entries).iter() {
            entry.cancel.store(true, Ordering::Relaxed);
        }
        // A running copy notices within a progress line, about half a second.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && crate::lock(&self.entries).iter().any(|e| !e.made) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub fn folder(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_cache_dir().ok()?.join("previews"))
}

/// Removes the copies' folder; there is nothing to do when it is missing or locked.
pub fn clear(folder: &Path) {
    let _ = std::fs::remove_dir_all(folder);
}

fn playable_file(path: &Path) -> Result<(), String> {
    if std::fs::metadata(path)
        .map_err(|e| e.to_string())?
        .is_file()
    {
        Ok(())
    } else {
        Err(format!("{} is not a file", path.display()))
    }
}

/// Lets the window's player read `path`, and nothing else.
///
/// Safe only while the CSP keeps `asset:` to `media-src`: in `connect-src` or `img-src` it would be a raw file read.
#[tauri::command]
pub fn allow_playback(app: AppHandle, path: PathBuf) -> Result<(), String> {
    playable_file(&path)?;
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| e.to_string())
}

/// A copy of `path` the window can play, already allowed; `progress` gets the fraction done.
#[tauri::command]
pub async fn playback_copy(
    app: AppHandle,
    path: PathBuf,
    progress: Channel<f32>,
) -> Result<PathBuf, String> {
    playable_file(&path)?;
    tauri::async_runtime::spawn_blocking(move || {
        let copies = app.state::<Copies>();
        let key = key(&path);
        if let Some(made) = copies.made(&key) {
            return Ok(made);
        }
        let folder = folder(&app).ok_or("The app has no cache folder.")?;
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let sound_only = facts_of(&app, &path)?.video_codec.is_none();
        let number = copies.next.fetch_add(1, Ordering::Relaxed);
        let output = folder.join(format!(
            "{number}.{}",
            if sound_only { "m4a" } else { "mp4" }
        ));
        let cancel = copies.start(key, output.clone());
        let made = media::playback_copy(
            &ffmpeg::locate(None),
            &path,
            &output,
            sound_only,
            &cancel,
            |fraction| {
                let _ = progress.send(fraction);
            },
        );
        if !copies.finish(&output, made.is_ok()) {
            let _ = std::fs::remove_file(&output);
            return Err(made.err().unwrap_or(Error::Cancelled).to_string());
        }
        allow_playback(app.clone(), output.clone())?;
        Ok(output)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Stops the copy of a file leaving the queue, and deletes it.
#[tauri::command]
pub fn drop_playback_copy(app: AppHandle, path: PathBuf) {
    for copy in app.state::<Copies>().forget(&path) {
        let _ = std::fs::remove_file(copy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("morvio-playback-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn only_a_regular_file_is_playable() {
        let folder = temp("playable");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.mp4");
        assert!(playable_file(&file).is_err(), "missing");
        std::fs::write(&file, b"x").unwrap();
        assert!(playable_file(&folder).is_err(), "a folder");
        assert_eq!(playable_file(&file), Ok(()));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn forgetting_a_running_copy_cancels_it() {
        let copies = Copies::default();
        let running = copies.start((PathBuf::from("a.avi"), None), PathBuf::from("1.mp4"));
        copies.forget(Path::new("b.avi"));
        assert!(
            !running.load(Ordering::Relaxed),
            "another file's copy goes on"
        );
        copies.forget(Path::new("a.avi"));
        assert!(running.load(Ordering::Relaxed));
        assert!(
            !copies.finish(Path::new("1.mp4"), true),
            "a forgotten copy is not kept"
        );
    }

    #[test]
    fn clearing_the_previews_folder_removes_it_and_tolerates_none() {
        let folder = temp("previews");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("1.mp4"), b"x").unwrap();
        clear(&folder);
        assert!(!folder.exists());
        clear(&folder);
    }
}

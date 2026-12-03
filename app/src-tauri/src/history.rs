//! Finished conversions, kept in `history.json` next to the settings so they outlive the app.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

/// The newest conversions kept; older ones are dropped as new ones come.
const KEPT: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub input: PathBuf,
    pub outputs: Vec<PathBuf>,
    pub input_size: u64,
    pub output_size: u64,
    /// The recipe's name.
    pub recipe: String,
    /// Unix seconds.
    pub finished: u64,
}

/// The history file and its entries, oldest first.
pub struct History {
    path: Option<PathBuf>,
    entries: Mutex<Vec<Entry>>,
}

impl History {
    /// Reads `path`; nothing is written until the next entry, so a file that cannot be read is
    /// left as it is until then.
    pub fn load(path: Option<PathBuf>) -> Self {
        let entries = path.as_deref().map(read).unwrap_or_default();
        Self {
            path,
            entries: Mutex::new(entries),
        }
    }

    /// Adds `entry` with the next number and saves the file.
    pub fn add(&self, mut entry: Entry) {
        let mut entries = crate::lock(&self.entries);
        entry.id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        record(&mut entries, entry);
        self.save(&entries);
    }

    pub fn newest_first(&self) -> Vec<Entry> {
        crate::lock(&self.entries).iter().rev().cloned().collect()
    }

    fn forget(&self, id: u64) {
        let mut entries = crate::lock(&self.entries);
        entries.retain(|e| e.id != id);
        self.save(&entries);
    }

    /// `path` when it is an output in the history: the window can open only files the app wrote.
    fn recorded(&self, path: &Path) -> Result<PathBuf, String> {
        crate::lock(&self.entries)
            .iter()
            .flat_map(|e| &e.outputs)
            .find(|output| *output == path)
            .cloned()
            .ok_or_else(|| "this file is not in the history".to_owned())
    }

    /// A history that cannot be saved is not worth stopping a conversion for: the error is only logged.
    fn save(&self, entries: &[Entry]) {
        if let Some(path) = &self.path
            && let Err(error) = write(path, entries)
        {
            eprintln!("could not save the history to {}: {error}", path.display());
        }
    }
}

/// Seconds since 1970, for `Entry::finished`.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Appends `entry`, dropping the oldest past the newest 500.
pub fn record(entries: &mut Vec<Entry>, entry: Entry) {
    entries.push(entry);
    let extra = entries.len().saturating_sub(KEPT);
    entries.drain(..extra);
}

/// The entries in `path`; a missing or unreadable file reads as none.
pub fn read(path: &Path) -> Vec<Entry> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Writes a new file and then replaces the old one, so a crash never leaves half a file.
fn write(path: &Path, entries: &[Entry]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_vec_pretty(entries)?)?;
    fs::rename(&temp, path)
}

/// An entry as the window shows it: `missing` when its first output is no longer there.
#[derive(Serialize)]
pub struct Listed {
    #[serde(flatten)]
    entry: Entry,
    missing: bool,
}

#[tauri::command]
pub async fn history(app: AppHandle) -> Vec<Listed> {
    let entries = app.state::<History>().newest_first();
    tauri::async_runtime::spawn_blocking(move || {
        entries
            .into_iter()
            .map(|entry| Listed {
                missing: entry.outputs.first().is_none_or(|output| !output.exists()),
                entry,
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Removes the entry only; its files stay.
#[tauri::command]
pub fn forget(history: State<'_, History>, id: u64) {
    history.forget(id);
}

#[tauri::command]
pub fn open_path(history: State<'_, History>, path: PathBuf) -> Result<(), String> {
    tauri_plugin_opener::open_path(history.recorded(&path)?, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reveal_path(history: State<'_, History>, path: PathBuf) -> Result<(), String> {
    tauri_plugin_opener::reveal_item_in_dir(history.recorded(&path)?).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64) -> Entry {
        Entry {
            id,
            input: PathBuf::from(format!("Tatil {id}.mov")),
            outputs: vec![PathBuf::from(format!("Tatil {id}.mp4"))],
            input_size: 2_000,
            output_size: 1_000,
            recipe: "To Mp4".to_owned(),
            finished: 1_796_300_000 + id,
        }
    }

    /// A file path of its own in the system's temp folder.
    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("morvio-history-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder.join("history.json")
    }

    #[test]
    fn the_newest_500_are_kept() {
        let mut entries = Vec::new();
        for id in 1..=501 {
            record(&mut entries, entry(id));
        }
        assert_eq!(entries.len(), 500);
        assert_eq!(entries[0].id, 2);
        assert_eq!(entries[499].id, 501);
    }

    #[test]
    fn a_missing_file_reads_as_empty() {
        assert!(read(&scratch("missing")).is_empty());
    }

    #[test]
    fn a_corrupt_file_reads_as_empty_and_is_not_overwritten_until_the_next_record() {
        let path = scratch("corrupt");
        fs::write(&path, "{ not json").unwrap();
        let history = History::load(Some(path.clone()));
        assert!(history.newest_first().is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json");
        history.add(entry(0));
        assert_eq!(read(&path).len(), 1);
    }

    #[test]
    fn each_entry_gets_the_next_number() {
        let history = History::load(Some(scratch("numbers")));
        history.add(entry(0));
        history.add(entry(0));
        let ids: Vec<u64> = history.newest_first().iter().map(|e| e.id).collect();
        assert_eq!(ids, [2, 1]);
    }
}

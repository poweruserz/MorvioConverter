//! Finished conversions, kept in `history.jsonl` next to the settings so they outlive the app. Each
//! entry is a line: a conversion adds one instead of writing the whole file again.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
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

/// The kept entries, oldest first, and the lines in the file: dropped entries stay in it until it
/// is written whole again, at twice the kept number.
struct Lines {
    entries: Vec<Entry>,
    in_file: usize,
}

pub struct History {
    /// None when the history is not saved.
    path: Option<PathBuf>,
    lines: Mutex<Lines>,
}

impl History {
    /// Reads `path`. A file that cannot be read whole is first renamed aside, so that no write
    /// loses what is in it; when it cannot be moved, this session does not save the history.
    pub fn load(path: Option<PathBuf>) -> Self {
        let (mut entries, whole) = path.as_deref().map_or((Vec::new(), true), read);
        let extra = entries.len().saturating_sub(KEPT);
        entries.drain(..extra);
        let mut in_file = entries.len() + extra;
        let path = path.filter(|path| {
            if whole {
                return true;
            }
            let aside = path.with_file_name(format!("history-unreadable-{}.jsonl", now()));
            match fs::rename(path, &aside) {
                Ok(()) => {
                    eprintln!(
                        "the history could not be read whole: it is now {}",
                        aside.display()
                    );
                    in_file = entries.len();
                    log(path, write(path, &entries));
                    true
                }
                Err(error) => {
                    eprintln!(
                        "the history could not be read nor moved aside, so it is not saved: {error}"
                    );
                    false
                }
            }
        });
        Self {
            path,
            lines: Mutex::new(Lines { entries, in_file }),
        }
    }

    /// Adds `entry` with the next number and saves it.
    pub fn add(&self, mut entry: Entry) {
        let mut lines = crate::lock(&self.lines);
        entry.id = lines.entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        let line = serde_json::to_string(&entry);
        record(&mut lines.entries, entry);
        let Some(path) = &self.path else { return };
        if lines.in_file < 2 * KEPT {
            lines.in_file += 1;
            log(
                path,
                line.map_err(Into::into)
                    .and_then(|line| append(path, &line)),
            );
        } else {
            lines.in_file = lines.entries.len();
            log(path, write(path, &lines.entries));
        }
    }

    pub fn newest_first(&self) -> Vec<Entry> {
        crate::lock(&self.lines)
            .entries
            .iter()
            .rev()
            .cloned()
            .collect()
    }

    fn forget(&self, id: u64) {
        let mut lines = crate::lock(&self.lines);
        lines.entries.retain(|e| e.id != id);
        lines.in_file = lines.entries.len();
        if let Some(path) = &self.path {
            log(path, write(path, &lines.entries));
        }
    }

    /// `path` when it is an output in the history: the window can open only files the app wrote.
    fn recorded(&self, path: &Path) -> Result<PathBuf, String> {
        crate::lock(&self.lines)
            .entries
            .iter()
            .flat_map(|e| &e.outputs)
            .find(|output| *output == path)
            .cloned()
            .ok_or_else(|| "this file is not in the history".to_owned())
    }
}

/// A history that cannot be saved is not worth stopping a conversion for: the error is only logged.
fn log(path: &Path, result: std::io::Result<()>) {
    if let Err(error) = result {
        eprintln!("could not save the history to {}: {error}", path.display());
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

/// The entries in `path`, oldest first, and whether every line could be read; a missing file
/// reads as whole and empty.
pub fn read(path: &Path) -> (Vec<Entry>, bool) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => return (Vec::new(), error.kind() == ErrorKind::NotFound),
    };
    let mut whole = true;
    let entries = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let entry = serde_json::from_str(line).ok();
            whole &= entry.is_some();
            entry
        })
        .collect();
    (entries, whole)
}

fn append(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(format!("{line}\n").as_bytes())
}

/// Writes a new file and then replaces the old one, so a crash never leaves half a file.
fn write(path: &Path, entries: &[Entry]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut text = String::new();
    for entry in entries {
        text.push_str(&serde_json::to_string(entry)?);
        text.push('\n');
    }
    let temp = path.with_extension("jsonl.tmp");
    fs::write(&temp, text)?;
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
        assert_eq!(read(&scratch("missing")), (Vec::new(), true));
    }

    #[test]
    fn an_unreadable_file_is_set_aside_not_overwritten() {
        let path = scratch("corrupt");
        fs::write(&path, "{ not json").unwrap();
        let history = History::load(Some(path.clone()));
        assert!(history.newest_first().is_empty());
        history.add(entry(0));
        assert_eq!(read(&path).0.len(), 1);
        let aside: Vec<String> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| fs::read_to_string(e.unwrap().path()).ok())
            .filter(|text| text == "{ not json")
            .collect();
        assert_eq!(aside.len(), 1, "the unreadable file is kept beside");
    }

    #[test]
    fn each_entry_adds_one_line() {
        let path = scratch("lines");
        let history = History::load(Some(path.clone()));
        history.add(entry(0));
        let first = fs::read_to_string(&path).unwrap();
        history.add(entry(0));
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.starts_with(&first),
            "the file is added to, not written again"
        );
        assert_eq!(text.lines().count(), 2);
    }

    #[test]
    fn the_file_keeps_at_most_twice_the_kept_entries() {
        let path = scratch("compact");
        let history = History::load(Some(path.clone()));
        for _ in 0..=2 * KEPT {
            history.add(entry(0));
        }
        assert!(fs::read_to_string(&path).unwrap().lines().count() <= 2 * KEPT);
        assert_eq!(read(&path).0.len().min(KEPT), KEPT);
        assert_eq!(History::load(Some(path)).newest_first().len(), KEPT);
    }

    #[test]
    fn each_entry_gets_the_next_number() {
        let history = History::load(Some(scratch("numbers")));
        history.add(entry(0));
        history.add(entry(0));
        let ids: Vec<u64> = history.newest_first().iter().map(|e| e.id).collect();
        assert_eq!(ids, [2, 1]);
    }

    #[test]
    fn a_forgotten_entry_is_gone_from_the_file() {
        let path = scratch("forget");
        let history = History::load(Some(path.clone()));
        history.add(entry(0));
        history.add(entry(0));
        history.forget(1);
        let ids: Vec<u64> = read(&path).0.iter().map(|e| e.id).collect();
        assert_eq!(ids, [2]);
    }

    #[test]
    fn only_outputs_in_the_history_can_be_opened() {
        let history = History::load(None);
        history.add(entry(0));
        let output = history.newest_first()[0].outputs[0].clone();
        assert_eq!(history.recorded(&output), Ok(output.clone()));
        assert!(
            history
                .recorded(Path::new("C:/Windows/system.ini"))
                .is_err()
        );
        let input = history.newest_first()[0].input.clone();
        assert!(history.recorded(&input).is_err(), "not the input either");
    }
}

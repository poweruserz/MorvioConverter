//! Converts files a few at a time; new files can join while others convert.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::ffmpeg::HwAccel;
use crate::ffmpeg::Trim;
use crate::preset::Preset;
use crate::{Error, job};

/// One file to convert. Setting `cancel` stops it, waiting or running.
pub struct Task {
    pub id: u64,
    pub preset: Preset,
    pub input: PathBuf,
    /// Converts only this part of a video or sound.
    pub trim: Option<Trim>,
    pub cancel: Arc<AtomicBool>,
}

/// What happens to a task: `Started` and any number of `Progress`, then `Done` or `Failed`.
pub enum Event<'a> {
    Started {
        outputs: &'a [PathBuf],
    },
    /// The step's name and the overall fraction done, 0 to 1.
    Progress {
        step: &'static str,
        fraction: f32,
    },
    Done {
        outputs: &'a [PathBuf],
    },
    Failed {
        error: &'a Error,
    },
}

type OnEvent = dyn Fn(u64, Event<'_>) + Send + Sync;

pub struct Queue {
    tasks: Option<Sender<Task>>,
    workers: Vec<JoinHandle<()>>,
}

/// As the C# app: half the CPU cores, at least one.
pub fn default_workers() -> usize {
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1))
}

impl Queue {
    /// Starts `workers` threads that convert with the ffmpeg at `ffmpeg`; `on_event` runs on them.
    pub fn new(
        workers: usize,
        ffmpeg: PathBuf,
        hw: HwAccel,
        on_event: impl Fn(u64, Event<'_>) + Send + Sync + 'static,
    ) -> Self {
        let (sender, receiver) = mpsc::channel();
        let receiver = Arc::new(Mutex::new(receiver));
        let ffmpeg: Arc<Path> = ffmpeg.into();
        let on_event: Arc<OnEvent> = Arc::new(on_event);
        let workers = (0..workers.max(1))
            .map(|_| {
                let (receiver, ffmpeg, on_event) = (
                    Arc::clone(&receiver),
                    Arc::clone(&ffmpeg),
                    Arc::clone(&on_event),
                );
                std::thread::spawn(move || {
                    while let Some(task) = next_task(&receiver) {
                        run(&ffmpeg, hw, &task, &*on_event);
                    }
                })
            })
            .collect();
        Self {
            tasks: Some(sender),
            workers,
        }
    }

    pub fn push(&self, task: Task) {
        if let Some(tasks) = &self.tasks {
            // Fails only once every worker is gone, which `finish` alone causes.
            let _ = tasks.send(task);
        }
    }

    /// Waits until every task pushed so far is done.
    pub fn finish(mut self) {
        self.tasks = None;
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// The lock is held only while waiting, so the other workers keep converting.
fn next_task(receiver: &Mutex<Receiver<Task>>) -> Option<Task> {
    receiver.lock().ok()?.recv().ok()
}

fn run(ffmpeg: &Path, hw: HwAccel, task: &Task, on_event: &OnEvent) {
    let result = if task.cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        job::prepare(&task.preset, &task.input).and_then(|outputs| {
            on_event(task.id, Event::Started { outputs: &outputs });
            job::convert(
                ffmpeg,
                &task.preset,
                &task.input,
                &outputs,
                hw,
                task.trim,
                &task.cancel,
                |step, fraction| on_event(task.id, Event::Progress { step, fraction }),
            )?;
            Ok(outputs)
        })
    };
    match result {
        Ok(outputs) => on_event(task.id, Event::Done { outputs: &outputs }),
        Err(error) => on_event(task.id, Event::Failed { error: &error }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_task_ends_once_even_when_cancelled_before_it_starts() {
        let preset = crate::preset::parse(
            "[[preset]]\nname = \"x\"\noutput = \"mp3\"\ninputs = [\"wav\"]\n",
        )
        .unwrap()
        .remove(0);
        let ended = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&ended);
        let queue = Queue::new(
            2,
            PathBuf::from("ffmpeg"),
            HwAccel::Off,
            move |id, event| {
                if let Event::Failed { error } = event {
                    log.lock()
                        .unwrap()
                        .push((id, matches!(error, Error::Cancelled)));
                }
            },
        );
        for id in 0..3 {
            queue.push(Task {
                id,
                preset: preset.clone(),
                // Not a .wav: the preset refuses it before anything runs.
                input: PathBuf::from("clip.mov"),
                trim: None,
                cancel: Arc::new(AtomicBool::new(id == 2)),
            });
        }
        queue.finish();
        let mut ended = ended.lock().unwrap().clone();
        ended.sort();
        assert_eq!(ended, [(0, false), (1, false), (2, true)]);
    }
}

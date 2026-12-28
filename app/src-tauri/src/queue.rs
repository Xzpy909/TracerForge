//! Runs jobs one after the other.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use serde::Serialize;
use tracerforge_shared::job::{Control, Job, Phase, Status};
use tracerforge_shared::program;
use tracerforge_shared::tools::Tools;

/// All jobs, in their order.
#[derive(Default)]
pub struct Queue {
    list: Mutex<List>,
    changed: Condvar,
}

#[derive(Default)]
struct List {
    entries: Vec<Entry>,
    last_id: u64,
    is_running: bool,
}

struct Entry {
    id: u64,
    job: Job,
    tools: Tools,
    control: Arc<Control>,
}

/// What the window shows of a job.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobState {
    id: u64,
    name: String,
    target: String,
    #[serde(flatten)]
    status: Status,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueState {
    is_running: bool,
    jobs: Vec<JobState>,
}

fn is_over(phase: Phase) -> bool {
    matches!(phase, Phase::Done | Phase::Failed | Phase::Cancelled)
}

impl Queue {
    /// Starts the thread that does the jobs.
    pub fn start() -> Arc<Queue> {
        let queue = Arc::new(Queue::default());
        let worker = queue.clone();
        thread::spawn(move || {
            loop {
                let (job, tools, control) = worker.next();
                program::run(&job, &tools, &control);
            }
        });
        queue
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> (Job, Tools, Arc<Control>) {
        let mut list = self.list();
        loop {
            if list.is_running {
                let is_new = |entry: &&Entry| entry.control.status().phase == Phase::Waiting;
                if let Some(entry) = list.entries.iter().find(is_new) {
                    // From now on it is not one that waits.
                    entry.control.update(|status| status.phase = Phase::Reading);
                    return (
                        entry.job.clone(),
                        entry.tools.clone(),
                        entry.control.clone(),
                    );
                }
            }
            list = self
                .changed
                .wait(list)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn add(&self, job: Job, tools: Tools) -> u64 {
        let mut list = self.list();
        list.last_id += 1;
        let id = list.last_id;
        list.entries.push(Entry {
            id,
            job,
            tools,
            control: Arc::default(),
        });
        self.changed.notify_all();
        id
    }

    /// The jobs that have not started, with their numbers.
    pub fn waiting(&self) -> Vec<(u64, Job)> {
        let list = self.list();
        let is_new = |entry: &&Entry| entry.control.status().phase == Phase::Waiting;
        let waiting = list.entries.iter().filter(is_new);
        waiting.map(|entry| (entry.id, entry.job.clone())).collect()
    }

    /// Gives the jobs that have not started the new tracers. A program that the
    /// user chose stays.
    pub fn replace(&self, old: &Tools, new: &Tools) {
        let mut list = self.list();
        let is_new = |entry: &&mut Entry| entry.control.status().phase == Phase::Waiting;
        for Entry { tools, .. } in list.entries.iter_mut().filter(is_new) {
            for (used, old, new) in [
                (&mut tools.source, &old.source, &new.source),
                (&mut tools.tracers, &old.tracers, &new.tracers),
                (&mut tools.av1enc, &old.av1enc, &new.av1enc),
            ] {
                if used == old {
                    used.clone_from(new);
                }
            }
        }
    }

    /// Goes on with the jobs, or pauses.
    pub fn run(&self, is_running: bool) {
        let mut list = self.list();
        list.is_running = is_running;
        for entry in &list.entries {
            entry.control.pause(!is_running);
        }
        self.changed.notify_all();
    }

    /// Cancels a job that runs. Takes others off the list.
    pub fn remove(&self, id: u64) {
        let mut list = self.list();
        list.entries.retain(|entry| {
            let phase = entry.control.status().phase;
            let is_active = phase != Phase::Waiting && !is_over(phase);
            if entry.id == id && is_active {
                entry.control.cancel();
            }
            entry.id != id || is_active
        });
    }

    /// Ends everything, because the program ends.
    pub fn stop(&self) {
        let mut list = self.list();
        list.is_running = false;
        list.entries.iter().for_each(|entry| entry.control.cancel());
    }

    pub fn is_busy(&self) -> bool {
        let list = self.list();
        list.entries.iter().any(|entry| {
            let phase = entry.control.status().phase;
            phase != Phase::Waiting && !is_over(phase)
        })
    }

    /// Starts no more jobs, unless one runs already. Then nothing changes.
    pub fn rest(&self) -> bool {
        let mut list = self.list();
        let is_idle = |entry: &Entry| {
            let phase = entry.control.status().phase;
            phase == Phase::Waiting || is_over(phase)
        };
        let is_idle = list.entries.iter().all(is_idle);
        list.is_running &= !is_idle;
        is_idle
    }

    pub fn control(&self, id: u64) -> Option<Arc<Control>> {
        let list = self.list();
        let entry = list.entries.iter().find(|entry| entry.id == id)?;
        Some(entry.control.clone())
    }

    pub fn state(&self) -> QueueState {
        let list = self.list();
        let jobs = list.entries.iter().map(|entry| JobState {
            id: entry.id,
            name: entry
                .job
                .target
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            target: entry.job.target.to_string_lossy().into(),
            status: entry.control.status(),
        });
        QueueState {
            is_running: list.is_running,
            jobs: jobs.collect(),
        }
    }
}

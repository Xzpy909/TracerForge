//! Runs jobs one after the other.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracerforge_shared::job::{Control, Job, Phase, Status};
use tracerforge_shared::tools::Tools;

use crate::write_json;

/// All jobs, in their order. Finished ones are in the order in which they ended.
pub struct Queue {
    list: Mutex<List>,
    changed: Condvar,
    /// Where the jobs are kept that have not ended.
    file: PathBuf,
}

#[derive(Default)]
struct List {
    entries: Vec<Entry>,
    last_id: u64,
    is_running: bool,
    /// Whether the window still reads files that become jobs. Until then, a list
    /// without jobs is not at its end.
    expects_more: bool,
    plan: Plan,
    /// What has to happen now, because all jobs are done.
    due: Option<WhenDone>,
    /// What was removed last, with its places.
    removed: Vec<(usize, Entry)>,
    /// Before the jobs of the last time are here, and while the program ends,
    /// the file has to stay as it is.
    is_kept: bool,
}

impl List {
    fn has_next(&self) -> bool {
        let mut entries = self.entries.iter();
        entries.any(|entry| entry.is_on && entry.is_waiting())
    }

    /// Stops, and does what was planned for the end.
    fn end(&mut self, is_cancelled: bool) {
        let Plan { when_done, .. } = std::mem::take(&mut self.plan);
        // Someone who stops the last job is there and wants something else.
        if self.is_running && !is_cancelled && when_done != WhenDone::Nothing {
            self.due = Some(when_done);
        }
        self.is_running = false;
    }
}

struct Entry {
    id: u64,
    job: Job,
    /// What only the window understands.
    about: Value,
    is_on: bool,
    /// Whether it goes back to those that wait when it has stopped.
    waits_again: bool,
    tools: Tools,
    control: Arc<Control>,
}

impl Entry {
    fn phase(&self) -> Phase {
        self.control.status().phase
    }

    fn is_waiting(&self) -> bool {
        self.phase() == Phase::Waiting
    }

    fn is_active(&self) -> bool {
        let phase = self.phase();
        phase != Phase::Waiting && !is_over(phase)
    }

    /// Forgets how it went.
    fn reset(&mut self) {
        self.control = Arc::default();
        self.waits_again = false;
    }
}

/// A job in the file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kept {
    id: u64,
    job: Job,
    about: Value,
    is_on: bool,
}

/// What happens after jobs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Whether to pause when the job that runs is finished.
    stops_after_job: bool,
    when_done: WhenDone,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhenDone {
    #[default]
    Nothing,
    Close,
    Sleep,
    Hibernate,
    Shutdown,
}

/// What the window shows of a job.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobState {
    id: u64,
    name: String,
    target: String,
    is_on: bool,
    #[serde(flatten)]
    status: Status,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueState {
    is_running: bool,
    plan: Plan,
    due: Option<WhenDone>,
    jobs: Vec<JobState>,
}

fn is_over(phase: Phase) -> bool {
    matches!(phase, Phase::Done | Phase::Failed | Phase::Cancelled)
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

impl Queue {
    /// Starts the thread that does the jobs, each with `work`.
    pub fn start(
        file: PathBuf,
        work: impl Fn(&Job, &Tools, &Control) + Send + 'static,
    ) -> Arc<Queue> {
        let queue = Arc::new(Queue {
            list: Mutex::default(),
            changed: Condvar::new(),
            file,
        });
        let worker = queue.clone();
        thread::spawn(move || {
            loop {
                let (id, job, tools, control) = worker.next();
                work(&job, &tools, &control);
                worker.finish(id);
            }
        });
        queue
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes down the jobs that have not ended, so that they are there at the next start.
    fn keep(&self, list: &List) {
        if !list.is_kept {
            return;
        }
        let open = list.entries.iter().filter(|entry| !is_over(entry.phase()));
        let kept: Vec<Kept> = open
            .map(|entry| Kept {
                id: entry.id,
                job: entry.job.clone(),
                about: entry.about.clone(),
                is_on: entry.is_on,
            })
            .collect();
        if let Err(error) = write_json(&self.file, &kept) {
            eprintln!("TracerForge: {error}");
        }
    }

    /// Brings back the jobs of the last time. They wait.
    pub fn load(&self, tools: &Tools) {
        let mut list = self.list();
        if list.is_kept {
            return;
        }
        // One that another version wrote does not take the others with it.
        let values: Vec<Value> = read(&self.file).unwrap_or_default();
        let kept = values.into_iter().flat_map(serde_json::from_value::<Kept>);
        for Kept {
            id,
            job,
            about,
            is_on,
        } in kept
        {
            list.last_id = list.last_id.max(id);
            list.entries.push(Entry {
                id,
                job,
                about,
                is_on,
                waits_again: false,
                tools: tools.clone(),
                control: Arc::default(),
            });
        }
        list.is_kept = true;
    }

    /// What the window wanted to remember of each job.
    pub fn abouts(&self) -> Vec<(u64, Value)> {
        let list = self.list();
        let entries = list.entries.iter();
        entries
            .map(|entry| (entry.id, entry.about.clone()))
            .collect()
    }

    fn next(&self) -> (u64, Job, Tools, Arc<Control>) {
        let mut list = self.list();
        loop {
            if list.is_running {
                let is_next = |entry: &&Entry| entry.is_on && entry.is_waiting();
                if let Some(entry) = list.entries.iter().find(is_next) {
                    // From now on it is not one that waits.
                    entry.control.update(|status| status.phase = Phase::Reading);
                    return (
                        entry.id,
                        entry.job.clone(),
                        entry.tools.clone(),
                        entry.control.clone(),
                    );
                }
                // Jobs that come later wait until someone starts them.
                list.is_running = list.expects_more;
            }
            list = self
                .changed
                .wait(list)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Puts a job that has ended to its place, and does what was planned.
    fn finish(&self, id: u64) {
        let mut list = self.list();
        let Some(place) = list.entries.iter().position(|entry| entry.id == id) else {
            return;
        };
        let mut entry = list.entries.remove(place);
        let is_cancelled = entry.phase() == Phase::Cancelled;
        if is_cancelled && entry.waits_again {
            entry.reset();
            entry.is_on = false;
            list.entries.insert(0, entry);
        } else {
            list.entries.push(entry);
        }
        if !list.has_next() && !list.expects_more {
            list.end(is_cancelled);
        } else if list.plan.stops_after_job {
            list.plan.stops_after_job = false;
            list.is_running = false;
        }
        self.keep(&list);
    }

    /// Adds a job, or puts it in the place of one that waits.
    pub fn add(
        &self,
        job: Job,
        about: Value,
        tools: Tools,
        replaces: Option<u64>,
    ) -> Result<u64, String> {
        let mut list = self.list();
        list.last_id += 1;
        let id = list.last_id;
        let mut entry = Entry {
            id,
            job,
            about,
            is_on: true,
            waits_again: false,
            tools,
            control: Arc::default(),
        };
        if let Some(old) = replaces {
            let is_old = |other: &&mut Entry| other.id == old && other.is_waiting();
            let old = list.entries.iter_mut().find(is_old);
            let old = old.ok_or("The job has started already, or is gone.")?;
            entry.is_on = old.is_on;
            *old = entry;
        } else {
            list.entries.push(entry);
        }
        self.keep(&list);
        self.changed.notify_all();
        Ok(id)
    }

    /// Gives the jobs that have not started the new tracers. A program that the
    /// user chose stays.
    pub fn replace(&self, old: &Tools, new: &Tools) {
        let mut list = self.list();
        let List {
            entries, removed, ..
        } = &mut *list;
        let all = entries
            .iter_mut()
            .chain(removed.iter_mut().map(|(_, entry)| entry));
        // Those that are over can run again.
        for Entry { tools, .. } in all.filter(|entry| !entry.is_active()) {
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
        list.due = None;
        for entry in &list.entries {
            entry.control.pause(!is_running);
        }
        self.changed.notify_all();
    }

    /// Tells whether more jobs are going to be added without anyone starting them.
    pub fn expect(&self, expects_more: bool) {
        let mut list = self.list();
        let had_more = std::mem::replace(&mut list.expects_more, expects_more);
        let is_idle = !list.entries.iter().any(Entry::is_active) && !list.has_next();
        if had_more && !expects_more && list.is_running && is_idle {
            list.end(false);
        }
    }

    /// Takes jobs off the list, but not one that runs.
    pub fn remove(&self, ids: &[u64]) {
        let mut list = self.list();
        let (gone, left): (Vec<_>, Vec<_>) = std::mem::take(&mut list.entries)
            .into_iter()
            .enumerate()
            .partition(|(_, entry)| ids.contains(&entry.id) && !entry.is_active());
        list.entries = left.into_iter().map(|(_, entry)| entry).collect();
        list.removed = gone;
        self.keep(&list);
    }

    /// Brings back what was removed last.
    pub fn restore(&self) {
        let mut list = self.list();
        for (place, entry) in std::mem::take(&mut list.removed) {
            let place = place.min(list.entries.len());
            list.entries.insert(place, entry);
        }
        self.keep(&list);
        self.changed.notify_all();
    }

    /// Puts the jobs that wait in this order. Others stay behind them.
    pub fn order(&self, ids: &[u64]) {
        let mut list = self.list();
        let place = |entry: &Entry| match entry.is_waiting() {
            true => ids
                .iter()
                .position(|id| *id == entry.id)
                .unwrap_or(ids.len()),
            false => usize::MAX,
        };
        list.entries.sort_by_cached_key(place);
        self.keep(&list);
    }

    pub fn switch(&self, ids: &[u64], is_on: bool) {
        let mut list = self.list();
        for entry in &mut list.entries {
            if ids.contains(&entry.id) && entry.is_waiting() {
                entry.is_on = is_on;
            }
        }
        self.keep(&list);
        self.changed.notify_all();
    }

    /// Lets jobs that are over wait again, behind the others.
    pub fn again(&self, ids: &[u64]) {
        let mut list = self.list();
        for entry in &mut list.entries {
            if ids.contains(&entry.id) && is_over(entry.phase()) {
                // The file that it made is there already.
                entry.job.overwrite |= entry.phase() == Phase::Done;
                entry.reset();
                entry.is_on = true;
            }
        }
        let List { entries, .. } = &mut *list;
        // Stable, so the ones that waited before keep their places.
        entries.sort_by_key(|entry| (entry.is_waiting() && ids.contains(&entry.id)) as u8);
        self.keep(&list);
        self.changed.notify_all();
    }

    /// Ends a job that runs. It can wait again, switched off.
    pub fn cancel(&self, id: u64, waits_again: bool) {
        let mut list = self.list();
        let is_meant = |entry: &&mut Entry| entry.id == id && entry.is_active();
        if let Some(entry) = list.entries.iter_mut().find(is_meant) {
            entry.waits_again = waits_again;
            entry.control.cancel();
        }
    }

    pub fn plan(&self, plan: Plan) {
        self.list().plan = plan;
    }

    /// Does not do what is due.
    pub fn stay(&self) {
        self.list().due = None;
    }

    /// Ends everything, because the program ends.
    pub fn stop(&self) {
        let mut list = self.list();
        list.is_running = false;
        list.is_kept = false;
        list.entries.iter().for_each(|entry| entry.control.cancel());
    }

    pub fn is_busy(&self) -> bool {
        let list = self.list();
        list.entries.iter().any(Entry::is_active)
    }

    /// Starts no more jobs, unless one runs already. Then nothing changes.
    pub fn rest(&self) -> bool {
        let mut list = self.list();
        let is_idle = !list.entries.iter().any(Entry::is_active);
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
            is_on: entry.is_on,
            status: entry.control.status(),
        });
        QueueState {
            is_running: list.is_running,
            plan: list.plan,
            due: list.due,
            jobs: jobs.collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use serde_json::json;

    use super::*;

    /// A queue whose jobs end as soon as `done` is above 1, or when they are cancelled.
    fn queue(folder: &Path) -> Arc<Queue> {
        let queue = Queue::start(folder.join("jobs.json"), |_, _, control| {
            control.update(|status| status.phase = Phase::Encoding);
            while control.status().done < 1.0 && !control.is_cancelled() {
                thread::sleep(Duration::from_millis(1));
            }
            control.update(|status| {
                status.phase = match control.is_cancelled() {
                    true => Phase::Cancelled,
                    false => Phase::Done,
                }
            });
        });
        queue.load(&Tools::default());
        queue
    }

    fn add(queue: &Queue, name: &str) -> u64 {
        let job = json!({
            "source": "Moonforge.mkv", "target": name, "script": "", "encoder": "av1",
            "passes": [], "tracks": [], "container": {},
        });
        let job = serde_json::from_value(job).unwrap();
        queue.add(job, json!(name), Tools::default(), None).unwrap()
    }

    /// The jobs as "name phase", with a minus for those that are switched off.
    fn names(queue: &Queue) -> Vec<String> {
        let jobs = queue.state().jobs.into_iter();
        jobs.map(|job| {
            let off = if job.is_on { "" } else { "-" };
            format!("{off}{} {:?}", job.name, job.status.phase)
        })
        .collect()
    }

    fn until(queue: &Queue, test: impl Fn(&QueueState) -> bool) {
        let start = Instant::now();
        while !test(&queue.state()) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "{:?}",
                names(queue)
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn is_encoding(id: u64) -> impl Fn(&QueueState) -> bool {
        move |state| {
            let mut jobs = state.jobs.iter();
            jobs.any(|job| job.id == id && job.status.phase == Phase::Encoding)
        }
    }

    fn end(queue: &Queue, id: u64) {
        until(queue, is_encoding(id));
        queue
            .control(id)
            .unwrap()
            .update(|status| status.done = 1.0);
    }

    #[test]
    fn orders_switches_and_removes() {
        let folder = tempfile::tempdir().unwrap();
        let queue = queue(folder.path());
        let [a, b, c] = ["a", "b", "c"].map(|name| add(&queue, name));
        queue.order(&[c, a, b]);
        queue.switch(&[a], false);
        assert_eq!(names(&queue), ["c Waiting", "-a Waiting", "b Waiting"]);
        queue.remove(&[c, a]);
        assert_eq!(names(&queue), ["b Waiting"]);
        queue.restore();
        assert_eq!(names(&queue), ["c Waiting", "-a Waiting", "b Waiting"]);

        queue.run(true);
        end(&queue, c);
        // The one that is switched off is skipped.
        until(&queue, is_encoding(b));
        queue.remove(&[b]);
        queue.order(&[a]);
        assert_eq!(names(&queue), ["-a Waiting", "b Encoding", "c Done"]);
        end(&queue, b);
        until(&queue, |state| !state.is_running);
        assert_eq!(names(&queue), ["-a Waiting", "c Done", "b Done"]);

        // Nothing starts by itself any more.
        queue.switch(&[a], true);
        queue.again(&[c]);
        thread::sleep(Duration::from_millis(20));
        assert_eq!(names(&queue), ["a Waiting", "b Done", "c Waiting"]);
    }

    #[test]
    fn stops_jobs() {
        let folder = tempfile::tempdir().unwrap();
        let queue = queue(folder.path());
        let [a, b, c] = ["a", "b", "c"].map(|name| add(&queue, name));
        queue.run(true);
        until(&queue, is_encoding(a));
        queue.cancel(a, true);
        until(&queue, is_encoding(b));
        assert_eq!(names(&queue), ["-a Waiting", "b Encoding", "c Waiting"]);
        queue.cancel(b, false);
        until(&queue, is_encoding(c));
        assert_eq!(names(&queue), ["-a Waiting", "c Encoding", "b Cancelled"]);
    }

    #[test]
    fn waits_for_more_jobs() {
        let folder = tempfile::tempdir().unwrap();
        let queue = queue(folder.path());
        queue.plan(Plan {
            stops_after_job: false,
            when_done: WhenDone::Sleep,
        });
        queue.expect(true);
        queue.run(true);
        let a = add(&queue, "a");
        end(&queue, a);
        until(&queue, |state| state.jobs[0].status.phase == Phase::Done);
        // The next one starts by itself.
        let b = add(&queue, "b");
        end(&queue, b);
        until(&queue, |state| {
            state.jobs.iter().all(|job| job.status.phase == Phase::Done)
        });
        assert!(queue.state().is_running);
        assert_eq!(queue.state().due, None);
        queue.expect(false);
        assert!(!queue.state().is_running);
        assert_eq!(queue.state().due, Some(WhenDone::Sleep));

        // A pause is a pause.
        queue.stay();
        queue.expect(true);
        queue.run(true);
        queue.run(false);
        add(&queue, "c");
        queue.expect(false);
        thread::sleep(Duration::from_millis(20));
        assert_eq!(names(&queue), ["a Done", "b Done", "c Waiting"]);
        assert_eq!(queue.state().due, None);
    }

    #[test]
    fn follows_the_plan() {
        let folder = tempfile::tempdir().unwrap();
        let queue = queue(folder.path());
        let [a, b] = ["a", "b"].map(|name| add(&queue, name));
        let when_done = WhenDone::Sleep;
        queue.plan(Plan {
            stops_after_job: true,
            when_done,
        });
        queue.run(true);
        end(&queue, a);
        until(&queue, |state| !state.is_running);
        assert_eq!(names(&queue), ["b Waiting", "a Done"]);
        assert_eq!(queue.state().due, None);
        queue.run(true);
        end(&queue, b);
        until(&queue, |state| state.due == Some(WhenDone::Sleep));
        assert_eq!(queue.state().plan, Plan::default());
        queue.stay();
        assert_eq!(queue.state().due, None);

        // Not after the user stops the last one.
        queue.plan(Plan {
            stops_after_job: false,
            when_done,
        });
        let c = add(&queue, "c");
        queue.run(true);
        until(&queue, is_encoding(c));
        queue.cancel(c, false);
        until(&queue, |state| !state.is_running);
        assert_eq!(queue.state().due, None);
    }

    #[test]
    fn keeps_jobs_for_the_next_start() {
        let folder = tempfile::tempdir().unwrap();
        let first = queue(folder.path());
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| add(&first, name));
        first.switch(&[c], false);
        first.remove(&[d]);
        first.run(true);
        end(&first, a);
        until(&first, is_encoding(b));
        // The program ends in the middle of a job.
        first.stop();
        until(&first, |state| {
            state.jobs.iter().all(|job| !is_encoding(job.id)(state))
        });

        let second = queue(folder.path());
        assert_eq!(names(&second), ["b Waiting", "-c Waiting"]);
        assert_eq!(second.abouts(), [(b, json!("b")), (c, json!("c"))]);
        assert!(!second.state().is_running);
        assert!(add(&second, "e") > c);
        let job = second.list().entries[0].job.clone();
        let changed = second.add(job.clone(), json!("new"), Tools::default(), Some(c));
        assert_eq!(names(&second)[1], "-b Waiting");
        assert_eq!(second.abouts()[1], (changed.unwrap(), json!("new")));
        assert!(
            second
                .add(job, json!(""), Tools::default(), Some(a))
                .is_err()
        );
    }
}

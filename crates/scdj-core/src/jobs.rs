//! Background jobs (PLAN.md Phase 1): long tasks like imports, syncs, and downloads
//! (later acquisition, analysis, and exports), with the progress the jobs drawer shows.
//!
//! [`Jobs::run`] runs a job's work in the caller's task and records how it goes; every
//! change goes to the listener (the desktop app sends it to the UI as an event).
//! Imports and syncs share the library lane: they run one at a time, in the order they
//! were started. A job can be cancelled while it waits or runs; its work is then dropped
//! at its next `.await`. Jobs live in memory only (Phase 6's download queue saves its own).

use std::fmt::Display;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde::Serialize;
use tokio::sync::watch;

/// Finished jobs kept for the drawer; older ones are dropped.
const KEEP_FINISHED: usize = 50;

pub type JobId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    /// Importing a SoundCloud account (started by the user).
    Import,
    /// The automatic quick sync of the linked account.
    Sync,
    /// Saving a track's original file.
    Download,
    /// Downloading the library's artwork for offline use.
    Artwork,
}

impl JobKind {
    /// Jobs that write the library from SoundCloud run one at a time.
    fn uses_library_lane(self) -> bool {
        matches!(self, Self::Import | Self::Sync)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobStatus {
    /// Waiting for another job in its lane.
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobInfo {
    pub id: JobId,
    pub kind: JobKind,
    pub title: String,
    pub status: JobStatus,
    /// What it's doing now, e.g. "Fetching likes…".
    pub step: Option<String>,
    /// How far the current step got (bytes, playlists, …), out of `total` if known.
    pub done: Option<u64>,
    pub total: Option<u64>,
    /// What it did, once done, e.g. "2 new likes".
    pub outcome: Option<String>,
    pub error: Option<String>,
    /// The track it's about, if any.
    pub track_id: Option<u64>,
}

/// A change to the job list, for the listener.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum JobEvent {
    /// A job was added or changed.
    Updated {
        job: JobInfo,
    },
    Removed {
        id: JobId,
    },
}

/// A job to run.
#[derive(Debug, Clone)]
pub struct JobSpec {
    kind: JobKind,
    title: String,
    track_id: Option<u64>,
    quiet: bool,
}

impl JobSpec {
    pub fn new(kind: JobKind, title: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            track_id: None,
            quiet: false,
        }
    }

    pub fn track(mut self, track_id: u64) -> Self {
        self.track_id = Some(track_id);
        self
    }

    /// Listed while it waits or runs, afterwards only if it's done and reported an
    /// outcome: for automatic jobs that usually find nothing to do (or fail offline).
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }
}

type Listener = Box<dyn Fn(JobEvent) + Send + Sync>;

/// The job list. Cheap to clone (shared).
#[derive(Clone, Default)]
pub struct Jobs {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    listener: OnceLock<Listener>,
    library_lane: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct State {
    next_id: JobId,
    /// Oldest first.
    jobs: Vec<Entry>,
}

struct Entry {
    info: JobInfo,
    quiet: bool,
    cancel: watch::Sender<bool>,
}

impl Jobs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets where changes go (once; later calls are ignored).
    pub fn set_listener(&self, listener: impl Fn(JobEvent) + Send + Sync + 'static) {
        let _ = self.inner.listener.set(Box::new(listener));
    }

    /// All listed jobs, oldest first.
    pub fn list(&self) -> Vec<JobInfo> {
        self.state().jobs.iter().map(|e| e.info.clone()).collect()
    }

    /// An import or sync is waiting or running.
    pub fn library_busy(&self) -> bool {
        self.state()
            .jobs
            .iter()
            .any(|e| e.info.kind.uses_library_lane() && !e.info.status.is_finished())
    }

    /// Cancels a waiting or running job; `false` if there's no such job (any more).
    pub fn cancel(&self, id: JobId) -> bool {
        let state = self.state();
        match state.jobs.iter().find(|e| e.info.id == id) {
            Some(entry) if !entry.info.status.is_finished() => {
                entry.cancel.send_replace(true);
                true
            }
            _ => false,
        }
    }

    /// Removes the finished jobs from the list.
    pub fn clear_finished(&self) {
        let removed: Vec<JobId> = {
            let mut state = self.state();
            let (finished, active) = std::mem::take(&mut state.jobs)
                .into_iter()
                .partition(|e| e.info.status.is_finished());
            state.jobs = active;
            finished.into_iter().map(|e: Entry| e.info.id).collect()
        };
        for id in removed {
            self.emit(JobEvent::Removed { id });
        }
    }

    /// Runs `work` as a job: waits for its lane, then runs it until it ends or is
    /// cancelled. `Ok(None)` if cancelled; errors are recorded and returned.
    pub async fn run<T, E, F, Fut>(&self, spec: JobSpec, work: F) -> Result<Option<T>, E>
    where
        E: Display,
        F: FnOnce(JobHandle) -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let kind = spec.kind;
        let (handle, mut cancelled) = self.add(spec);
        let lane = &self.inner.library_lane;
        let job = handle.clone();
        let flag = cancelled.clone();
        let wait_and_work = async move {
            let _turn = if kind.uses_library_lane() {
                Some(lane.lock().await)
            } else {
                None
            };
            // Cancelled while waiting for the turn.
            if *flag.borrow() {
                return None;
            }
            job.update(|info| info.status = JobStatus::Running);
            Some(work(job).await)
        };
        let cancel_requested = async {
            // The sender lives as long as the job is listed, so this only ends on a cancel.
            if cancelled.wait_for(|c| *c).await.is_err() {
                std::future::pending::<()>().await;
            }
        };
        // Work that ended wins over a cancel arriving at the same time.
        let result = tokio::select! {
            biased;
            result = wait_and_work => result,
            () = cancel_requested => None,
        };
        match result {
            Some(Ok(value)) => {
                handle.finish(JobStatus::Done, None);
                Ok(Some(value))
            }
            Some(Err(e)) => {
                handle.finish(JobStatus::Failed, Some(e.to_string()));
                Err(e)
            }
            None => {
                handle.finish(JobStatus::Cancelled, None);
                Ok(None)
            }
        }
    }

    fn add(&self, spec: JobSpec) -> (JobHandle, watch::Receiver<bool>) {
        let (cancel, cancelled) = watch::channel(false);
        let info = {
            let mut state = self.state();
            state.next_id += 1;
            let info = JobInfo {
                id: state.next_id,
                kind: spec.kind,
                title: spec.title,
                status: JobStatus::Queued,
                step: None,
                done: None,
                total: None,
                outcome: None,
                error: None,
                track_id: spec.track_id,
            };
            state.jobs.push(Entry {
                info: info.clone(),
                quiet: spec.quiet,
                cancel,
            });
            info
        };
        let handle = JobHandle {
            jobs: self.clone(),
            id: info.id,
        };
        self.emit(JobEvent::Updated { job: info });
        (handle, cancelled)
    }

    /// Changes a listed job and reports it.
    fn update(&self, id: JobId, change: impl FnOnce(&mut JobInfo)) {
        let info = {
            let mut state = self.state();
            let Some(entry) = state.jobs.iter_mut().find(|e| e.info.id == id) else {
                return;
            };
            change(&mut entry.info);
            entry.info.clone()
        };
        self.emit(JobEvent::Updated { job: info });
    }

    /// Ends a job: records how, and drops what shouldn't stay listed.
    fn finish(&self, id: JobId, status: JobStatus, error: Option<String>) {
        let (finished, removed) = {
            let mut state = self.state();
            let Some(index) = state.jobs.iter().position(|e| e.info.id == id) else {
                return;
            };
            let entry = &mut state.jobs[index];
            let info = &mut entry.info;
            info.status = status;
            info.error = error;
            info.step = None;
            info.done = None;
            info.total = None;
            let hide = entry.quiet && (status != JobStatus::Done || info.outcome.is_none());
            let mut removed = Vec::new();
            let finished = if hide {
                removed.push(state.jobs.remove(index).info.id);
                None
            } else {
                Some(state.jobs[index].info.clone())
            };
            // Keep only the newest finished jobs.
            let finished_count = state
                .jobs
                .iter()
                .filter(|e| e.info.status.is_finished())
                .count();
            let mut excess = finished_count.saturating_sub(KEEP_FINISHED);
            state.jobs.retain(|e| {
                if excess > 0 && e.info.status.is_finished() {
                    excess -= 1;
                    removed.push(e.info.id);
                    false
                } else {
                    true
                }
            });
            (finished, removed)
        };
        if let Some(job) = finished {
            self.emit(JobEvent::Updated { job });
        }
        for id in removed {
            self.emit(JobEvent::Removed { id });
        }
    }

    fn emit(&self, event: JobEvent) {
        if let Some(listener) = self.inner.listener.get() {
            listener(event);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// What a job's work uses to report progress.
#[derive(Clone)]
pub struct JobHandle {
    jobs: Jobs,
    id: JobId,
}

impl JobHandle {
    pub fn id(&self) -> JobId {
        self.id
    }

    /// Renames the job, e.g. once it's known whose account an import is for.
    pub fn title(&self, title: impl Into<String>) {
        let title = title.into();
        self.jobs.update(self.id, |info| info.title = title);
    }

    /// Shows what the job is doing now (and forgets the last step's progress).
    pub fn step(&self, step: impl Into<String>) {
        let step = step.into();
        self.jobs.update(self.id, |info| {
            info.step = Some(step);
            info.done = None;
            info.total = None;
        });
    }

    pub fn progress(&self, done: u64, total: Option<u64>) {
        self.jobs.update(self.id, |info| {
            info.done = Some(done);
            info.total = total;
        });
    }

    /// What the job did, shown once it's done.
    pub fn outcome(&self, outcome: impl Into<String>) {
        let outcome = outcome.into();
        self.jobs
            .update(self.id, |info| info.outcome = Some(outcome));
    }

    fn update(&self, change: impl FnOnce(&mut JobInfo)) {
        self.jobs.update(self.id, change);
    }

    fn finish(&self, status: JobStatus, error: Option<String>) {
        self.jobs.finish(self.id, status, error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;

    /// A job list that records its events.
    fn recorded() -> (Jobs, Arc<Mutex<Vec<JobEvent>>>) {
        let jobs = Jobs::new();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        jobs.set_listener(move |e| sink.lock().unwrap().push(e));
        (jobs, events)
    }

    fn status(jobs: &Jobs, id: JobId) -> Option<JobStatus> {
        jobs.list().iter().find(|j| j.id == id).map(|j| j.status)
    }

    #[tokio::test]
    async fn records_progress_and_outcome() {
        let (jobs, events) = recorded();
        let spec = JobSpec::new(JobKind::Download, "Tune").track(7);
        let result = jobs
            .run(spec, |job| async move {
                job.step("Downloading");
                job.progress(5, Some(10));
                job.outcome("WAV, 1.0 MB");
                Ok::<_, String>(42)
            })
            .await;
        assert_eq!(result, Ok(Some(42)));

        let list = jobs.list();
        assert_eq!(list.len(), 1);
        let job = &list[0];
        assert_eq!(job.status, JobStatus::Done);
        assert_eq!(job.outcome.as_deref(), Some("WAV, 1.0 MB"));
        assert_eq!(job.track_id, Some(7));
        assert_eq!((job.step.as_deref(), job.done), (None, None));

        let events = events.lock().unwrap();
        let progress = events.iter().any(|e| {
            matches!(e, JobEvent::Updated { job } if job.done == Some(5) && job.total == Some(10))
        });
        assert!(progress, "progress was reported: {events:?}");
        assert_eq!(events.last(), Some(&JobEvent::Updated { job: job.clone() }));
    }

    #[tokio::test]
    async fn records_and_returns_errors() {
        let (jobs, _) = recorded();
        let result = jobs
            .run(JobSpec::new(JobKind::Import, "Import"), |_| async {
                Err::<(), _>("offline".to_string())
            })
            .await;
        assert_eq!(result, Err("offline".to_string()));
        let job = &jobs.list()[0];
        assert_eq!(job.status, JobStatus::Failed);
        assert_eq!(job.error.as_deref(), Some("offline"));
    }

    #[tokio::test]
    async fn cancelling_drops_the_work() {
        let (jobs, _) = recorded();
        let run = jobs.run(JobSpec::new(JobKind::Download, "Tune"), |_| async {
            std::future::pending::<()>().await;
            Ok::<_, String>(())
        });
        let cancel = async {
            tokio::task::yield_now().await;
            assert!(jobs.cancel(1));
        };
        let (result, ()) = tokio::join!(run, cancel);
        assert_eq!(result, Ok(None));
        assert_eq!(status(&jobs, 1), Some(JobStatus::Cancelled));
        assert!(!jobs.cancel(1), "a finished job can't be cancelled");
    }

    #[tokio::test]
    async fn imports_and_syncs_take_turns() {
        let (jobs, _) = recorded();
        let (release, released) = oneshot::channel::<()>();
        let order = Mutex::new(Vec::new());

        let first = jobs.run(JobSpec::new(JobKind::Sync, "Sync"), |_| async {
            released.await.unwrap();
            order.lock().unwrap().push(1);
            Ok::<_, String>(())
        });
        let second = jobs.run(JobSpec::new(JobKind::Import, "Import"), |_| async {
            order.lock().unwrap().push(2);
            Ok::<_, String>(())
        });
        // A download doesn't wait for the lane.
        let other = jobs.run(JobSpec::new(JobKind::Download, "Tune"), |_| async {
            order.lock().unwrap().push(3);
            Ok::<_, String>(())
        });
        let check = async {
            tokio::task::yield_now().await;
            assert!(jobs.library_busy());
            assert_eq!(status(&jobs, 1), Some(JobStatus::Running));
            assert_eq!(status(&jobs, 2), Some(JobStatus::Queued));
            release.send(()).unwrap();
        };
        let (a, b, c, ()) = tokio::join!(first, second, other, check);
        assert!(a.is_ok() && b.is_ok() && c.is_ok());
        assert_eq!(*order.lock().unwrap(), [3, 1, 2]);
        assert!(!jobs.library_busy());
    }

    #[tokio::test]
    async fn cancelling_a_queued_job_frees_its_turn() {
        let (jobs, _) = recorded();
        let (release, released) = oneshot::channel::<()>();
        let ran = Mutex::new(false);
        let first = jobs.run(JobSpec::new(JobKind::Import, "Import"), |_| async {
            released.await.unwrap();
            Ok::<_, String>(())
        });
        let second = jobs.run(JobSpec::new(JobKind::Sync, "Sync"), |_| async {
            *ran.lock().unwrap() = true;
            Ok::<_, String>(())
        });
        let cancel = async {
            tokio::task::yield_now().await;
            assert!(jobs.cancel(2));
            release.send(()).unwrap();
        };
        let (a, b, ()) = tokio::join!(first, second, cancel);
        assert_eq!((a, b), (Ok(Some(())), Ok(None)));
        assert!(!*ran.lock().unwrap(), "a cancelled job never runs");
    }

    #[tokio::test]
    async fn quiet_jobs_stay_listed_only_with_an_outcome() {
        let (jobs, events) = recorded();
        let quiet = || JobSpec::new(JobKind::Sync, "Sync").quiet();
        jobs.run(quiet(), |_| async { Ok::<_, String>(()) })
            .await
            .unwrap();
        let _ = jobs
            .run(quiet(), |_| async { Err::<(), _>("offline".to_string()) })
            .await;
        jobs.run(quiet(), |job| async move {
            job.outcome("1 new like");
            Ok::<_, String>(())
        })
        .await
        .unwrap();

        let list = jobs.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, 3);
        let removed: Vec<_> = events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                JobEvent::Removed { id } => Some(*id),
                JobEvent::Updated { .. } => None,
            })
            .collect();
        assert_eq!(removed, [1, 2]);
    }

    #[tokio::test]
    async fn clearing_keeps_unfinished_jobs() {
        let (jobs, _) = recorded();
        jobs.run(JobSpec::new(JobKind::Download, "Done"), |_| async {
            Ok::<_, String>(())
        })
        .await
        .unwrap();
        let running = jobs.run(JobSpec::new(JobKind::Download, "Running"), |_| async {
            std::future::pending::<()>().await;
            Ok::<_, String>(())
        });
        let clear = async {
            tokio::task::yield_now().await;
            jobs.clear_finished();
            let titles: Vec<_> = jobs.list().into_iter().map(|j| j.title).collect();
            assert_eq!(titles, ["Running"]);
            jobs.cancel(2);
        };
        let (result, ()) = tokio::join!(running, clear);
        assert_eq!(result, Ok(None));
    }

    #[tokio::test]
    async fn keeps_only_the_newest_finished_jobs() {
        let (jobs, _) = recorded();
        for _ in 0..KEEP_FINISHED + 5 {
            jobs.run(JobSpec::new(JobKind::Download, "Tune"), |_| async {
                Ok::<_, String>(())
            })
            .await
            .unwrap();
        }
        let list = jobs.list();
        assert_eq!(list.len(), KEEP_FINISHED);
        assert_eq!(list[0].id, 6);
    }
}

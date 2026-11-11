//! Background jobs (PLAN.md Phase 1): long tasks like imports, syncs, and downloads
//! (later acquisition, analysis, and exports), with the progress the jobs drawer shows.
//!
//! [`Jobs::run`] runs a job's work in the caller's task and records how it goes; every
//! change goes to the listener (the desktop app sends it to the UI as an event).
//! Imports and syncs share the library lane: they run one at a time, in the order they
//! were started. Downloads share the download lane: one at a time, at least a second
//! apart, manual ones before bulk ones (first come first served within each), and all
//! of them wait while SoundCloud's rate limit pauses the lane; a download job asks for
//! its turn itself ([`JobHandle::download_turn`]), once per track. A job can be
//! cancelled while it waits or runs; its work is then dropped at its next `.await`. Jobs live in memory only (Phase 6's download queue saves its own).

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fmt::Display;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

/// Finished jobs kept for the drawer; older ones are dropped.
const KEEP_FINISHED: usize = 50;

/// The least time between the starts of two downloads.
const DOWNLOAD_GAP: Duration = Duration::from_secs(1);
/// How long the download lane pauses after the first rate limit (without a `Retry-After`).
const RATE_LIMIT_PAUSE: Duration = Duration::from_secs(60);
/// The longest pause after repeated rate limits.
const RATE_LIMIT_PAUSE_MAX: Duration = Duration::from_secs(600);
/// A rate limit this long after the last pause ended starts the backoff over.
const RATE_LIMIT_FORGET: Duration = Duration::from_secs(300);

pub type JobId = u64;

/// Who gets the next turn in a lane: lower goes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Priority {
    /// Started by a click on one track.
    #[default]
    Manual,
    /// Part of a big batch ("Download all").
    Bulk,
}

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
    /// Copying a list's files into a folder (downloading the missing ones first).
    Export,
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
    download_lane: DownloadLane,
}

/// The queue of downloads waiting for their turn.
#[derive(Default)]
struct DownloadLane {
    state: Mutex<LaneState>,
    /// Woken when the turn is free or the queue changed.
    changed: Notify,
}

#[derive(Default)]
struct LaneState {
    /// Waiting jobs by (priority, arrival): the first one is next.
    waiting: BTreeSet<(Priority, u64)>,
    arrivals: u64,
    busy: bool,
    /// Nothing starts before this.
    next_start: Option<Instant>,
    /// Rate limits hit in a row.
    rate_limit_hits: u32,
    /// When the last rate-limit pause ends.
    last_pause_end: Option<Instant>,
    /// Batches ([`run_download_batch`]) running now.
    running_batches: u32,
}

/// Counts a running batch in the lane; dropping it (however the batch ends) uncounts it.
struct BatchRunning<'a>(&'a DownloadLane);

impl<'a> BatchRunning<'a> {
    /// A batch starts: with no other batch running it starts with the shortest backoff
    /// (a running batch keeps its backoff).
    fn start(lane: &'a DownloadLane) -> Self {
        let mut state = lane.state();
        if state.running_batches == 0 {
            state.rate_limit_hits = 0;
        }
        state.running_batches += 1;
        drop(state);
        Self(lane)
    }
}

impl Drop for BatchRunning<'_> {
    fn drop(&mut self) {
        self.0.state().running_batches -= 1;
    }
}

/// A place in the download queue; leaving it (also by being dropped) frees it.
struct LaneTicket<'a> {
    lane: &'a DownloadLane,
    key: (Priority, u64),
}

impl Drop for LaneTicket<'_> {
    fn drop(&mut self) {
        if self.lane.state().waiting.remove(&self.key) {
            self.lane.changed.notify_waiters();
        }
    }
}

/// The running download's turn; the next one starts when it's dropped.
pub struct DownloadTurn<'a> {
    lane: &'a DownloadLane,
    /// The pause this turn recorded (one rate-limit episode counts once).
    paused: Cell<Option<RateLimitPause>>,
}

impl Drop for DownloadTurn<'_> {
    fn drop(&mut self) {
        self.lane.state().busy = false;
        self.lane.changed.notify_waiters();
    }
}

impl DownloadTurn<'_> {
    /// Reports a rate limit (or bot protection) from SoundCloud while this turn is still
    /// held: nothing starts for the returned pause (the backoff grows with each limit in
    /// a row; `retry_after` is the server's wish and a lower bound). The caller drops the
    /// turn and only waits it out ([`JobHandle::wait_out`]). Reporting again within the
    /// same turn is the same episode: it counts once.
    pub fn rate_limited(&self, retry_after: Option<Duration>) -> RateLimitPause {
        if let Some(pause) = self.paused.get() {
            return pause;
        }
        let pause = self.lane.pause(retry_after);
        self.paused.set(Some(pause));
        pause
    }
}

impl DownloadLane {
    fn state(&self) -> MutexGuard<'_, LaneState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Waits until it's this job's turn and the gap since the last start has passed.
    async fn turn(&self, priority: Priority) -> DownloadTurn<'_> {
        let ticket = {
            let mut state = self.state();
            state.arrivals += 1;
            let key = (priority, state.arrivals);
            state.waiting.insert(key);
            LaneTicket { lane: self, key }
        };
        let turn = loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut state = self.state();
                if !state.busy && state.waiting.first() == Some(&ticket.key) {
                    state.busy = true;
                    state.waiting.remove(&ticket.key);
                    break DownloadTurn {
                        lane: self,
                        paused: Cell::new(None),
                    };
                }
            }
            notified.await;
        };
        drop(ticket);
        // A pause can be set (or extended) while this waits: look again until it holds still.
        loop {
            let wait_until = {
                let mut state = self.state();
                let now = Instant::now();
                match state.next_start {
                    Some(at) if at > now => Some(at),
                    existing => {
                        // A pause longer than the gap stays.
                        let start = now + DOWNLOAD_GAP;
                        state.next_start = Some(existing.map_or(start, |at| at.max(start)));
                        None
                    }
                }
            };
            match wait_until {
                Some(at) => tokio::time::sleep_until(at).await,
                None => break,
            }
        }
        turn
    }

    /// Notes a rate limit: nothing starts for the returned time.
    fn pause(&self, retry_after: Option<Duration>) -> RateLimitPause {
        let mut state = self.state();
        let now = Instant::now();
        // Long after the last pause, this is a new episode.
        if state
            .last_pause_end
            .is_some_and(|end| now > end + RATE_LIMIT_FORGET)
        {
            state.rate_limit_hits = 0;
        }
        state.rate_limit_hits += 1;
        let doublings = (state.rate_limit_hits - 1).min(10);
        let backoff = (RATE_LIMIT_PAUSE * 2u32.pow(doublings)).min(RATE_LIMIT_PAUSE_MAX);
        // The server's wish is a lower bound, not something to double.
        let wait = backoff.max(retry_after.unwrap_or_default());
        let until = now + wait;
        state.next_start = Some(state.next_start.map_or(until, |at| at.max(until)));
        state.last_pause_end = Some(state.last_pause_end.map_or(until, |at| at.max(until)));
        RateLimitPause {
            wait,
            until,
            at_max: backoff >= RATE_LIMIT_PAUSE_MAX,
        }
    }
}

/// A pause of the download lane after a rate limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitPause {
    pub wait: Duration,
    /// When it ends.
    pub until: Instant,
    /// The backoff has reached its longest.
    pub at_max: bool,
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

    /// Cancels every waiting or running job of a kind; how many there were.
    pub fn cancel_kind(&self, kind: JobKind) -> usize {
        let state = self.state();
        let mut cancelled = 0;
        for entry in &state.jobs {
            if entry.info.kind == kind && !entry.info.status.is_finished() {
                entry.cancel.send_replace(true);
                cancelled += 1;
            }
        }
        cancelled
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
        let mut guard = FinishOnDrop(Some(handle.clone()));
        let lane = &self.inner.library_lane;
        let job = handle.clone();
        let flag = cancelled.clone();
        let wait_and_work = async move {
            let _library_turn = if kind.uses_library_lane() {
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
        guard.0 = None;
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

/// Ends a job as failed if its `run` is dropped or panics before the job finished, so a
/// job never stays running forever.
struct FinishOnDrop(Option<JobHandle>);

impl Drop for FinishOnDrop {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.finish(JobStatus::Failed, Some("Stopped unexpectedly".to_string()));
        }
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

    /// Shows what the job is doing now and how far it is in one update (no flicker in
    /// between).
    pub fn step_progress(&self, step: impl Into<String>, done: u64, total: Option<u64>) {
        let step = step.into();
        self.jobs.update(self.id, |info| {
            info.step = Some(step);
            info.done = Some(done);
            info.total = total;
        });
    }

    pub fn progress(&self, done: u64, total: Option<u64>) {
        self.jobs.update(self.id, |info| {
            info.done = Some(done);
            info.total = total;
        });
    }

    /// Waits for this download's turn in the download lane (one at a time, at least a
    /// second apart, manual before bulk, first come first served). Dropping the turn
    /// frees the lane; dropping the wait leaves the queue.
    pub async fn download_turn(&self, priority: Priority) -> DownloadTurn<'_> {
        self.jobs.inner.download_lane.turn(priority).await
    }

    /// Shows the job as waiting for a turn (`Queued`) or working (`Running`).
    pub fn waiting(&self, waiting: bool) {
        self.update(|info| {
            info.status = if waiting {
                JobStatus::Queued
            } else {
                JobStatus::Running
            }
        });
    }

    /// A download really fetched a file: the rate-limit backoff starts over.
    pub fn fetched(&self) {
        self.jobs.inner.download_lane.state().rate_limit_hits = 0;
    }

    /// Waits out a pause that [`DownloadTurn::rate_limited`] recorded (the lane waits for
    /// it by itself; this keeps the job's text honest). Don't hold a turn meanwhile.
    /// Progress stays as it is; the step text comes back afterwards.
    pub async fn wait_out(&self, pause: RateLimitPause) {
        let text = format!("SoundCloud rate limit, waiting {} s", pause.wait.as_secs());
        let mut before = None;
        self.update(|info| before = info.step.replace(text));
        tokio::time::sleep_until(pause.until).await;
        self.update(|info| info.step = before);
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

/// How many longest pauses in a row make a batch give up.
const BATCH_MAX_PAUSES: u32 = 3;
/// How many failures in a row (not rate limits, skips or saved tracks) make a batch give up.
const BATCH_MAX_FAILURES: u32 = 20;

/// A number with thousands separators, e.g. "1,240".
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// How one try at a batch item ended well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemOk {
    /// A file was fetched.
    Saved,
    /// It had a file already; nothing was fetched.
    AlreadySaved,
}

/// How one try at a batch item ended badly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemError {
    /// SoundCloud refused for now: the pause was recorded in the lane while the item still
    /// held its turn ([`DownloadTurn::rate_limited`]); the batch waits it out and the same
    /// item is tried again.
    RateLimited(RateLimitPause),
    /// Nothing to download for this track (no audio offered); not an error.
    Skipped(String),
    Failed(String),
}

/// What a batch did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchSummary {
    pub saved: u64,
    pub already_saved: u64,
    pub failed: u64,
    pub skipped: u64,
}

impl BatchSummary {
    /// "Downloaded 12 · 3 already saved · 1 failed · 2 skipped" (zero parts left out).
    pub fn text(&self) -> String {
        let mut parts = vec![format!("Downloaded {}", count(self.saved))];
        for (n, what) in [
            (self.already_saved, "already saved"),
            (self.failed, "failed"),
            (self.skipped, "skipped"),
        ] {
            if n > 0 {
                parts.push(format!("{} {what}", count(n)));
            }
        }
        parts.join(" · ")
    }
}

/// Where a batch item is, for its step text.
#[derive(Clone)]
pub struct BatchItem {
    job: JobHandle,
    done: u64,
    total: u64,
}

impl BatchItem {
    /// Shows what the item is, e.g. "37 / 1,240 · Artist – Title".
    pub fn label(&self, what: &str) {
        self.job.step_progress(
            format!("{} / {} · {what}", count(self.done + 1), count(self.total)),
            self.done,
            Some(self.total),
        );
    }
}

/// Runs a "download all" batch inside its job: one item after the other, each through
/// `attempt` (which takes its own turn in the download lane, see
/// [`JobHandle::download_turn`], and reports how it went). A rate-limited item is tried
/// again after the lane's pause; once the pause has been the longest three times in a
/// row the batch stops with an error. Progress is (items done, total).
pub async fn run_download_batch<F, Fut>(
    job: &JobHandle,
    ids: &[u64],
    mut attempt: F,
) -> Result<BatchSummary, String>
where
    F: FnMut(u64, BatchItem) -> Fut,
    Fut: Future<Output = Result<ItemOk, ItemError>>,
{
    let total = ids.len() as u64;
    let mut summary = BatchSummary::default();
    let mut longest_pauses = 0;
    let mut failures_in_row = 0;
    let _running = BatchRunning::start(&job.jobs.inner.download_lane);
    for (done, &id) in (0u64..).zip(ids) {
        let item = || BatchItem {
            job: job.clone(),
            done,
            total,
        };
        job.step_progress(
            format!("{} / {}", count(done + 1), count(total)),
            done,
            Some(total),
        );
        loop {
            match attempt(id, item()).await {
                Ok(ItemOk::Saved) => {
                    summary.saved += 1;
                    longest_pauses = 0;
                    failures_in_row = 0;
                }
                Ok(ItemOk::AlreadySaved) => {
                    summary.already_saved += 1;
                    failures_in_row = 0;
                }
                Err(ItemError::Skipped(_)) => {
                    summary.skipped += 1;
                    failures_in_row = 0;
                }
                Err(ItemError::Failed(reason)) => {
                    summary.failed += 1;
                    failures_in_row += 1;
                    if failures_in_row >= BATCH_MAX_FAILURES {
                        return Err(format!(
                            "Stopped after {BATCH_MAX_FAILURES} failures in a row: {reason}. {} / {} done.",
                            count(done + 1),
                            count(total)
                        ));
                    }
                }
                Err(ItemError::RateLimited(pause)) => {
                    job.wait_out(pause).await;
                    longest_pauses = if pause.at_max { longest_pauses + 1 } else { 0 };
                    if longest_pauses >= BATCH_MAX_PAUSES {
                        return Err(format!(
                            "Stopped: SoundCloud keeps refusing requests (rate limit). {} / {} done.",
                            count(done),
                            count(total)
                        ));
                    }
                    continue;
                }
            }
            break;
        }
    }
    job.progress(total, Some(total));
    Ok(summary)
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

    /// A download that holds its turn while it works (what the desktop's downloads do).
    async fn download_job<T>(
        jobs: &Jobs,
        title: &str,
        priority: Priority,
        work: impl AsyncFnOnce(&JobHandle) -> T,
    ) -> Result<Option<T>, String> {
        jobs.run(JobSpec::new(JobKind::Download, title), |job| async move {
            let _turn = job.download_turn(priority).await;
            Ok::<_, String>(work(&job).await)
        })
        .await
    }

    #[tokio::test(start_paused = true)]
    async fn downloads_go_one_at_a_time_manual_first_then_in_order() {
        let (jobs, _) = recorded();
        let (release, released) = oneshot::channel::<()>();
        let order = Mutex::new(Vec::new());
        let job = |n: u32, priority| {
            let (jobs, order) = (&jobs, &order);
            async move {
                download_job(jobs, "Tune", priority, async |_| {
                    order.lock().unwrap().push(n);
                })
                .await
            }
        };
        let first = download_job(&jobs, "First", Priority::Bulk, async |_| {
            released.await.unwrap();
        });
        let (b1, b2, m1, m2) = (
            job(1, Priority::Bulk),
            job(2, Priority::Bulk),
            job(3, Priority::Manual),
            job(4, Priority::Manual),
        );
        let check = async {
            tokio::task::yield_now().await;
            release.send(()).unwrap();
        };
        let (a, b, c, d, e, ()) = tokio::join!(first, b1, b2, m1, m2, check);
        assert!([a, b, c, d, e].iter().all(Result::is_ok));
        assert_eq!(*order.lock().unwrap(), [3, 4, 1, 2]);
    }

    #[tokio::test(start_paused = true)]
    async fn downloads_start_at_least_a_second_apart() {
        let (jobs, _) = recorded();
        let begin = Instant::now();
        let starts = Mutex::new(Vec::new());
        let job = || {
            download_job(&jobs, "Tune", Priority::Manual, async |_| {
                starts.lock().unwrap().push(begin.elapsed());
            })
        };
        let (a, b, c) = tokio::join!(job(), job(), job());
        assert!(a.is_ok() && b.is_ok() && c.is_ok());
        let starts = starts.lock().unwrap();
        assert_eq!(starts[0], Duration::ZERO);
        assert!(starts[1] - starts[0] >= DOWNLOAD_GAP);
        assert!(starts[2] - starts[1] >= DOWNLOAD_GAP);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_a_queued_download_leaves_the_queue() {
        let (jobs, _) = recorded();
        let (release, released) = oneshot::channel::<()>();
        let ran = Mutex::new(Vec::new());
        let first = download_job(&jobs, "First", Priority::Manual, async |_| {
            released.await.unwrap();
        });
        let second = download_job(&jobs, "Second", Priority::Manual, async |_| {
            ran.lock().unwrap().push(2);
        });
        let third = download_job(&jobs, "Third", Priority::Manual, async |_| {
            ran.lock().unwrap().push(3);
        });
        let cancel = async {
            tokio::task::yield_now().await;
            assert!(jobs.cancel(2));
            for _ in 0..3 {
                tokio::task::yield_now().await;
            }
            assert_eq!(status(&jobs, 2), Some(JobStatus::Cancelled));
            release.send(()).unwrap();
        };
        let (a, b, c, ()) = tokio::join!(first, second, third, cancel);
        assert_eq!((a, b, c), (Ok(Some(())), Ok(None), Ok(Some(()))));
        assert_eq!(*ran.lock().unwrap(), [3]);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_a_kind_cancels_queued_and_running_jobs() {
        let (jobs, _) = recorded();
        let pending = |title: &str, kind| {
            jobs.run(JobSpec::new(kind, title.to_string()), |_| async {
                std::future::pending::<()>().await;
                Ok::<_, String>(())
            })
        };
        let cancel = async {
            tokio::task::yield_now().await;
            assert_eq!(jobs.cancel_kind(JobKind::Download), 2);
        };
        let (a, b, c, ()) = tokio::join!(
            pending("a", JobKind::Download),
            pending("b", JobKind::Download),
            async {
                // Not a download: unaffected until the test ends it.
                let run = pending("c", JobKind::Artwork);
                tokio::select! { r = run => r, () = tokio::time::sleep(Duration::from_secs(5)) => Ok(Some(())) }
            },
            cancel
        );
        assert_eq!((a, b, c), (Ok(None), Ok(None), Ok(Some(()))));
    }

    /// What a rate-limited download does: records the pause while holding its turn, drops
    /// the turn, then waits the pause out.
    async fn limited(job: &JobHandle, retry_after: Option<Duration>) -> RateLimitPause {
        let turn = job.download_turn(Priority::Manual).await;
        let pause = turn.rate_limited(retry_after);
        drop(turn);
        job.wait_out(pause).await;
        pause
    }

    #[tokio::test(start_paused = true)]
    async fn a_rate_limit_pauses_all_downloads_and_backs_off() {
        let (jobs, _) = recorded();
        let begin = Instant::now();
        let starts = Mutex::new(Vec::new());
        let first = jobs.run(JobSpec::new(JobKind::Download, "First"), |job| async move {
            limited(&job, None).await;
            assert_eq!(begin.elapsed(), Duration::from_secs(60));
            limited(&job, None).await;
            // The pause starts when the turn is taken, a gap after the first pause.
            assert!(begin.elapsed() >= Duration::from_secs(180));
            Ok::<_, String>(())
        });
        let second = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            download_job(&jobs, "Second", Priority::Manual, async |_| {
                starts.lock().unwrap().push(begin.elapsed());
            })
            .await
        };
        let check = async {
            tokio::task::yield_now().await;
            let step = jobs.list()[0].step.clone().unwrap();
            assert_eq!(step, "SoundCloud rate limit, waiting 60 s");
        };
        let (a, b, ()) = tokio::join!(first, second, check);
        assert!(a.is_ok() && b.is_ok());
        // Nothing starts during the first pause.
        assert!(starts.lock().unwrap()[0] >= Duration::from_secs(60));
    }

    #[test]
    fn the_server_s_retry_after_is_a_lower_bound_not_doubled() {
        let lane = DownloadLane::default();
        let secs = Duration::from_secs;
        // Below the backoff: the backoff wins.
        assert_eq!(lane.pause(Some(secs(10))).wait, secs(60));
        // Above it: used as is (the second hit would back off to 120 s).
        assert_eq!(lane.pause(Some(secs(400))).wait, secs(400));
        // The third hit: 240 s of backoff, the server said 5 s.
        let third = lane.pause(Some(secs(5)));
        assert_eq!((third.wait, third.at_max), (secs(240), false));
        assert_eq!(lane.pause(None).wait, secs(480));
        let fifth = lane.pause(None);
        assert_eq!((fifth.wait, fifth.at_max), (secs(600), true));
    }

    #[tokio::test(start_paused = true)]
    async fn the_backoff_starts_over_only_after_a_real_fetch() {
        let (jobs, _) = recorded();
        let result = jobs
            .run(JobSpec::new(JobKind::Download, "Tune"), |job| async move {
                limited(&job, None).await; // 60 s
                limited(&job, None).await; // 120 s
                // A track that was already saved changes nothing.
                assert_eq!(jobs_pause(&job), Duration::from_secs(240));
                job.fetched();
                assert_eq!(jobs_pause(&job), Duration::from_secs(60));
                Ok::<_, String>(())
            })
            .await;
        assert!(result.is_ok());

        fn jobs_pause(job: &JobHandle) -> Duration {
            job.jobs.inner.download_lane.pause(None).wait
        }
    }

    /// A batch of `n` items; `attempt` decides what each try does.
    async fn run_batch(
        jobs: &Jobs,
        n: u64,
        attempt: impl AsyncFn(&JobHandle, u64) -> Result<ItemOk, ItemError>,
    ) -> Result<Option<BatchSummary>, String> {
        let ids: Vec<u64> = (1..=n).collect();
        jobs.run(JobSpec::new(JobKind::Download, "All"), |job| async move {
            run_download_batch(&job, &ids, |id, _| attempt(&job, id)).await
        })
        .await
    }

    #[tokio::test(start_paused = true)]
    async fn a_batch_counts_what_happened_to_each_item() {
        let (jobs, _) = recorded();
        let summary = run_batch(&jobs, 5, async |job, id| {
            let _turn = job.download_turn(Priority::Bulk).await;
            match id {
                1 | 2 => Ok(ItemOk::Saved),
                3 => Ok(ItemOk::AlreadySaved),
                4 => Err(ItemError::Failed("broken".into())),
                _ => Err(ItemError::Skipped("no audio".into())),
            }
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            summary.text(),
            "Downloaded 2 · 1 already saved · 1 failed · 1 skipped"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_rate_limited_item_is_retried_after_the_pause_and_isnt_a_failure() {
        let (jobs, _) = recorded();
        let begin = Instant::now();
        let tries = Mutex::new(Vec::new());
        let summary = run_batch(&jobs, 1, async |job, _| {
            let turn = job.download_turn(Priority::Bulk).await;
            let mut tries = tries.lock().unwrap();
            tries.push(begin.elapsed());
            if tries.len() < 3 {
                let retry_after = Some(Duration::from_secs(100));
                Err(ItemError::RateLimited(turn.rate_limited(retry_after)))
            } else {
                Ok(ItemOk::Saved)
            }
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(summary.text(), "Downloaded 1");
        let tries = tries.lock().unwrap();
        // 100 s (server) then 120 s (backoff): the pause happens without the turn held.
        assert!(tries[1] >= Duration::from_secs(100));
        assert!(tries[2] - tries[1] >= Duration::from_secs(120));
    }

    #[tokio::test(start_paused = true)]
    async fn a_batch_stops_after_three_longest_pauses_in_a_row() {
        let (jobs, _) = recorded();
        let tries = Mutex::new(0u32);
        let result = run_batch(&jobs, 10, async |job, _| {
            let turn = job.download_turn(Priority::Bulk).await;
            *tries.lock().unwrap() += 1;
            Err(ItemError::RateLimited(turn.rate_limited(None)))
        })
        .await;
        // Pauses of 60, 120, 240, 480 s, then 600 s three times.
        assert_eq!(*tries.lock().unwrap(), 7);
        assert_eq!(
            result,
            Err("Stopped: SoundCloud keeps refusing requests (rate limit). 0 / 10 done.".into())
        );
        assert_eq!(jobs.list()[0].status, JobStatus::Failed);
    }

    #[tokio::test(start_paused = true)]
    async fn a_success_resets_the_longest_pause_streak() {
        let (jobs, _) = recorded();
        let tries = Mutex::new(0u32);
        let summary = run_batch(&jobs, 1, async |job, _| {
            let turn = job.download_turn(Priority::Bulk).await;
            let mut n = tries.lock().unwrap();
            *n += 1;
            // Rate limited six times (two of them at the longest), then it works.
            if *n <= 6 {
                Err(ItemError::RateLimited(turn.rate_limited(None)))
            } else {
                job.fetched();
                Ok(ItemOk::Saved)
            }
        })
        .await;
        assert_eq!(summary.unwrap().unwrap().text(), "Downloaded 1");
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_a_batch_skips_the_rest() {
        let (jobs, _) = recorded();
        let done = Mutex::new(Vec::new());
        let batch = run_batch(&jobs, 5, async |job, id| {
            let _turn = job.download_turn(Priority::Bulk).await;
            if id == 2 {
                std::future::pending::<()>().await;
            }
            done.lock().unwrap().push(id);
            Ok(ItemOk::Saved)
        });
        let cancel = async {
            tokio::time::sleep(Duration::from_secs(10)).await;
            assert!(jobs.cancel(1));
        };
        let (result, ()) = tokio::join!(batch, cancel);
        assert_eq!(result, Ok(None));
        assert_eq!(*done.lock().unwrap(), [1]);
        assert_eq!(status(&jobs, 1), Some(JobStatus::Cancelled));
        // The cancelled item's turn is free again.
        let next = download_job(&jobs, "Next", Priority::Manual, async |_| ());
        assert!(next.await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_manual_download_goes_before_the_next_batch_item() {
        let (jobs, _) = recorded();
        let order = Mutex::new(Vec::new());
        let batch = run_batch(&jobs, 3, async |job, id| {
            let _turn = job.download_turn(Priority::Bulk).await;
            order.lock().unwrap().push(format!("batch {id}"));
            tokio::time::sleep(Duration::from_millis(100)).await;
            Ok(ItemOk::Saved)
        });
        let manual = async {
            // Arrives while the first item holds the turn.
            tokio::time::sleep(Duration::from_millis(50)).await;
            download_job(&jobs, "Manual", Priority::Manual, async |_| {
                order.lock().unwrap().push("manual".to_string());
            })
            .await
        };
        let (b, m) = tokio::join!(batch, manual);
        assert!(b.is_ok() && m.is_ok());
        assert_eq!(
            *order.lock().unwrap(),
            ["batch 1", "manual", "batch 2", "batch 3"]
        );
    }

    #[test]
    fn counts_get_thousands_separators() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1240), "1,240");
        assert_eq!(count(1_234_567), "1,234,567");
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
            jobs.run(JobSpec::new(JobKind::Artwork, "Tune"), |_| async {
                Ok::<_, String>(())
            })
            .await
            .unwrap();
        }
        let list = jobs.list();
        assert_eq!(list.len(), KEEP_FINISHED);
        assert_eq!(list[0].id, 6);
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_recorded_in_a_turn_isnt_cut_short_by_the_gap_and_counts_once() {
        let (jobs, _) = recorded();
        let begin = Instant::now();
        let starts = Mutex::new(Vec::new());
        let first = jobs.run(JobSpec::new(JobKind::Download, "First"), |job| async move {
            let turn = job.download_turn(Priority::Manual).await;
            let a = turn.rate_limited(None);
            // The same episode: the same pause, counted once.
            let b = turn.rate_limited(Some(Duration::from_secs(5)));
            assert_eq!(a, b);
            drop(turn);
            job.wait_out(a).await;
            Ok::<_, String>(())
        });
        let second = download_job(&jobs, "Second", Priority::Manual, async |_| {
            starts.lock().unwrap().push(begin.elapsed());
        });
        let (a, b) = tokio::join!(first, second);
        assert!(a.is_ok() && b.is_ok());
        // The second download waits for the whole pause, not just the one-second gap.
        assert!(starts.lock().unwrap()[0] >= RATE_LIMIT_PAUSE);
        assert_eq!(jobs.inner.download_lane.state().rate_limit_hits, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn the_backoff_starts_over_after_a_quiet_spell_and_with_a_new_batch() {
        let lane = DownloadLane::default();
        assert_eq!(lane.pause(None).wait, Duration::from_secs(60));
        assert_eq!(lane.pause(None).wait, Duration::from_secs(120));
        // More than five minutes after that pause ended.
        tokio::time::advance(Duration::from_secs(120 + 301)).await;
        assert_eq!(lane.pause(None).wait, Duration::from_secs(60));

        let (jobs, _) = recorded();
        jobs.inner.download_lane.pause(None);
        jobs.inner.download_lane.pause(None);
        let summary = run_batch(&jobs, 1, async |_, _| Ok(ItemOk::Saved)).await;
        assert!(summary.is_ok());
        assert_eq!(jobs.inner.download_lane.state().rate_limit_hits, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_batch_starting_beside_a_running_one_keeps_the_backoff() {
        let (jobs, _) = recorded();
        let (started, running) = oneshot::channel::<()>();
        let (release, released) = oneshot::channel::<()>();
        let gate = Mutex::new(Some((started, released)));
        let gate = &gate;
        let first = jobs.run(JobSpec::new(JobKind::Download, "First"), |job| async move {
            run_download_batch(&job, &[1], |_, _| async move {
                let (started, released) = gate.lock().unwrap().take().unwrap();
                let _ = started.send(());
                let _ = released.await;
                Ok(ItemOk::Saved)
            })
            .await
        });
        let second = async {
            running.await.unwrap();
            jobs.inner.download_lane.pause(None);
            jobs.inner.download_lane.pause(None);
            let summary = run_batch(&jobs, 1, async |_, _| Ok(ItemOk::Saved)).await;
            assert!(summary.is_ok());
            // The first batch still runs: its backoff stays.
            assert_eq!(jobs.inner.download_lane.state().rate_limit_hits, 2);
            let _ = release.send(());
        };
        let (a, ()) = tokio::join!(first, second);
        assert!(a.is_ok());
        assert_eq!(jobs.inner.download_lane.state().running_batches, 0);
        // With none running, the next batch starts over.
        let summary = run_batch(&jobs, 1, async |_, _| Ok(ItemOk::Saved)).await;
        assert!(summary.is_ok());
        assert_eq!(jobs.inner.download_lane.state().rate_limit_hits, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_batch_stops_after_twenty_failures_in_a_row() {
        let (jobs, _) = recorded();
        let tries = Mutex::new(0u32);
        let result = run_batch(&jobs, 30, async |_, _| {
            *tries.lock().unwrap() += 1;
            Err(ItemError::Failed("broken".into()))
        })
        .await;
        assert_eq!(*tries.lock().unwrap(), 20);
        assert_eq!(
            result,
            Err("Stopped after 20 failures in a row: broken. 20 / 30 done.".into())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_saved_or_skipped_item_resets_the_failure_streak() {
        let (jobs, _) = recorded();
        let summary = run_batch(&jobs, 40, async |_, id| match id % 20 {
            0 => Ok(ItemOk::Saved),
            10 => Err(ItemError::Skipped("no audio".into())),
            _ => Err(ItemError::Failed("broken".into())),
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(summary.failed, 36);
    }

    #[tokio::test(start_paused = true)]
    async fn a_batch_step_keeps_the_progress_in_one_update() {
        let (jobs, events) = recorded();
        run_batch(&jobs, 2, async |_, _| Ok(ItemOk::Saved))
            .await
            .unwrap();
        let events = events.lock().unwrap();
        // Once running, no update of the batch shows its progress as unknown.
        let mut running = false;
        for event in events.iter() {
            let JobEvent::Updated { job } = event else {
                continue;
            };
            if job.status == JobStatus::Running && job.step.is_some() {
                running = true;
            }
            if running && job.status == JobStatus::Running {
                assert!(job.done.is_some() && job.total.is_some(), "{job:?}");
            }
        }
        assert!(running);
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_run_fails_its_job() {
        let (jobs, _) = recorded();
        let run = jobs.run(JobSpec::new(JobKind::Download, "Tune"), |_| async {
            std::future::pending::<()>().await;
            Ok::<_, String>(())
        });
        let result = tokio::time::timeout(Duration::from_secs(1), run).await;
        assert!(result.is_err(), "timed out and dropped the run");
        let job = &jobs.list()[0];
        assert_eq!(job.status, JobStatus::Failed);
        assert_eq!(job.error.as_deref(), Some("Stopped unexpectedly"));
    }
}

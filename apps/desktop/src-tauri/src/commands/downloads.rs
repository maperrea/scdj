//! Downloading original files, and the background jobs commands.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use scdj_acquire::{
    AudioProvider, Availability, FetchedAudio, ProviderChain, SoundCloudDownloadProvider,
};
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::settings::default_download_dir;
use scdj_core::{
    BatchItem, Command, DownloadTurn, ItemError, ItemOk, JobHandle, JobKind, JobSpec, Priority,
    RateLimitPause, TrackFile, TrackFileInfo, run_download_batch, setting_keys,
};
use scdj_soundcloud::{ScTrack, SoundCloudSource};
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::{debug, warn};

use super::CmdResult;
use crate::dto::{DownloadItem, DownloadResult, JobInfo};
use crate::state::{AppState, lock};

/// The id of the provider that saves SoundCloud's own streams.
const STREAM_PROVIDER: &str = "soundcloud-stream";

/// How often a track is tried again after SoundCloud's rate limit before it fails.
const MAX_RATE_LIMIT_RETRIES: u32 = 3;

/// The chosen download folder, or the default.
pub(crate) fn download_dir(state: &AppState) -> PathBuf {
    state
        .library()
        .ok()
        .and_then(|library| library.setting(&setting_keys::DOWNLOAD_DIR).ok().flatten())
        .unwrap_or_else(default_download_dir)
}

/// A file saved for the track earlier that is still on disk.
pub(crate) fn saved_file(state: &AppState, track_id: u64) -> Option<TrackFile> {
    let file = state.library().ok()?.track_file(track_id).ok()??;
    Path::new(&file.path).is_file().then_some(file)
}

/// "Artist – Title" of a track stored in the library, if it is.
pub(crate) fn library_label(state: &AppState, track_id: u64) -> Option<String> {
    let internal = track_id_for_soundcloud(track_id);
    let tracks = state
        .library()
        .ok()?
        .tracks_by_ids(std::slice::from_ref(&internal))
        .ok()?;
    let track = tracks.get(&internal)?;
    let title = track.sc_title.as_deref().filter(|t| !t.is_empty())?;
    Some(match track.sc_artist.as_deref().filter(|a| !a.is_empty()) {
        Some(artist) => format!("{artist} – {title}"),
        None => title.to_string(),
    })
}

/// "original" or "stream", from the id of the provider that made a file.
fn source_name(provider: &str) -> &'static str {
    if provider == "soundcloud-download" {
        "original"
    } else {
        "stream"
    }
}

/// "Saved original as FLAC, lossless, 41.2 MB" / "Saved stream as M4A (AAC 160 kbps), 7.3 MB".
fn outcome_text(
    source: &str,
    format: &str,
    lossless: Option<bool>,
    codec: Option<&str>,
    bitrate_kbps: Option<u32>,
    size: u64,
) -> String {
    let detail = match (source, codec, bitrate_kbps) {
        ("stream", Some(codec), Some(kbps)) => format!(" ({codec} {kbps} kbps)"),
        ("stream", Some(codec), None) => format!(" ({codec})"),
        _ => String::new(),
    };
    let quality = match (source, lossless) {
        ("original", Some(true)) => ", lossless",
        ("original", Some(false)) => ", lossy",
        _ => "",
    };
    format!(
        "Saved {source} as {}{detail}{quality}, {:.1} MB",
        format.to_uppercase(),
        size as f64 / 1_000_000.0
    )
}

/// Whether a saved file is a stream copy that the original could replace.
fn is_stream_upgrade(saved: &TrackFile, original_available: bool) -> bool {
    saved.source == STREAM_PROVIDER && original_available
}

/// Why one try at a track's download didn't produce a file.
pub(crate) enum TrackError {
    /// SoundCloud refused for now; the lane's pause was recorded while the turn was held.
    RateLimited(RateLimitPause),
    /// Nothing to download: no source offers audio for the track.
    Unavailable(String),
    Failed(String),
}

impl TrackError {
    /// An error from the work done inside `turn`: a rate limit pauses the lane right away,
    /// before the turn is released.
    fn in_turn(turn: &DownloadTurn<'_>, e: impl Into<scdj_acquire::Error>) -> Self {
        let e = e.into();
        if e.is_rate_limited() {
            Self::RateLimited(turn.rate_limited(e.retry_after()))
        } else {
            Self::Failed(e.to_string())
        }
    }
}

/// A track's file, and what the job says about it.
pub(crate) struct Saved {
    pub(crate) result: DownloadResult,
    outcome: String,
}

/// Where a track's download is asked for.
pub(crate) enum Context {
    /// A click on one track: the job is the track's, with its progress and queue state.
    Single,
    /// One track of "Download all": the job is the batch's.
    Batch(BatchItem),
}

/// A spawned task that is cancelled when its owner is dropped (a job cancelled).
struct AbortOnDrop<T>(tauri::async_runtime::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// "Artist – Title".
fn track_label(track: &ScTrack) -> String {
    if track.artist.is_empty() {
        track.title.clone()
    } else {
        format!("{} – {}", track.artist, track.title)
    }
}

/// One try at saving a track, in its own task so that a panic fails just this track.
pub(crate) async fn attempt(
    app: &AppHandle,
    job: &JobHandle,
    track_id: u64,
    dir: &Path,
    priority: Priority,
    context: Context,
) -> Result<Saved, TrackError> {
    let mut task = AbortOnDrop(tauri::async_runtime::spawn(download_once(
        app.clone(),
        job.clone(),
        track_id,
        dir.to_path_buf(),
        priority,
        context,
    )));
    match (&mut task.0).await {
        Ok(result) => result,
        Err(e) => {
            warn!(track_id, error = %e, "download task failed");
            Err(TrackError::Failed(format!("the download crashed ({e})")))
        }
    }
}

/// The work for one track, shared by single downloads and batches: a track with a file
/// already is done without a request or a turn; otherwise it waits for its turn in the
/// download lane, looks the track up again inside the turn (the download link in it
/// expires), then saves the original when the uploader allows downloads, otherwise
/// SoundCloud's own (non-DRM) stream. The file is linked to the track in the library
/// (which adds the track to it). A saved stream copy is replaced by the original once
/// the uploader allows downloads (the old file stays on disk).
async fn download_once(
    app: AppHandle,
    job: JobHandle,
    track_id: u64,
    dir: PathBuf,
    priority: Priority,
    context: Context,
) -> Result<Saved, TrackError> {
    let state = app.state::<AppState>();
    let state: &AppState = &state;
    // A stream copy needs a look at what the uploader offers now, so it takes a turn.
    if let Some(file) = saved_file(state, track_id).filter(|file| file.source != STREAM_PROVIDER) {
        return Ok(already_saved(track_id, file));
    }
    let single = matches!(context, Context::Single);
    if single {
        job.waiting(true);
    }
    let turn = job.download_turn(priority).await;
    if single {
        job.waiting(false);
    }
    // Another download may have saved it while this waited.
    let mut saved = saved_file(state, track_id);
    if let Some(file) = saved.as_ref().filter(|file| file.source != STREAM_PROVIDER) {
        return Ok(already_saved(track_id, file.clone()));
    }
    let track = state
        .client()
        .track(track_id)
        .await
        .map_err(|e| TrackError::in_turn(&turn, scdj_acquire::Error::from(e)))?;
    state.remember_tracks([&track]);
    let label = track_label(&track);
    match &context {
        Context::Single => job.title(&label),
        Context::Batch(item) => item.label(&label),
    }

    let mut provider: Box<dyn AudioProvider> = Box::new(ProviderChain::soundcloud(
        state.client(),
        state.http.clone(),
    ));
    // Getting the original in place of a saved stream: only the original counts then, so a
    // failure never produces a second stream copy.
    let mut replaced = None;
    if let Some(file) = &saved {
        let original = SoundCloudDownloadProvider::new(state.client(), state.http.clone());
        let available = original.availability(&track) == Availability::Available;
        if is_stream_upgrade(file, available) {
            provider = Box::new(original);
            replaced = saved.take();
        }
    }
    if let Some(file) = saved {
        return Ok(already_saved(track_id, file));
    }
    if let Availability::Unavailable(reason) = provider.availability(&track) {
        return Err(TrackError::Unavailable(reason));
    }

    let last_sent = Mutex::new(0u64);
    let progress = |done: u64, total: Option<u64>| {
        // A batch's job shows its items, not the bytes of the current one.
        if !single {
            return;
        }
        let mut last = lock(&last_sent);
        // At most every 256 kB, plus the final update (and a restart from 0 when
        // the next source takes over).
        if done < *last || done - *last >= 256 * 1024 || Some(done) == total {
            *last = done;
            job.progress(done, total);
        }
    };
    let fetched = provider
        .fetch(&track, &dir, &progress)
        .await
        .map_err(|e| TrackError::in_turn(&turn, e))?;
    job.fetched();
    debug!(path = %fetched.path.display(), source = fetched.provider, "downloaded");
    let source = source_name(fetched.provider);
    let format = fetched
        .format
        .extension()
        .map_or_else(|| "audio".to_string(), str::to_string);
    let linked = link_file(state, &track, &fetched, &format);
    let mut outcome = outcome_text(
        source,
        &format,
        fetched.lossless,
        fetched.codec,
        fetched.bitrate_kbps,
        fetched.size,
    );
    match (&linked, &replaced) {
        (Err(reason), _) => {
            outcome.push_str(&format!(
                "; not added to the library ({reason}), the file is at {}",
                fetched.path.display()
            ));
        }
        (Ok(()), Some(old)) => {
            outcome.push_str(&format!(
                "; replaced the stream copy, the old file is kept at {}",
                old.path
            ));
        }
        (Ok(()), None) => {}
    }
    Ok(Saved {
        result: DownloadResult {
            track_id,
            path: fetched.path.display().to_string(),
            format,
            lossless: fetched.lossless,
            size: fetched.size,
            source: source.to_string(),
            bitrate_kbps: fetched.bitrate_kbps,
            linked: linked.is_ok(),
            already_saved: false,
        },
        outcome,
    })
}

fn already_saved(track_id: u64, file: TrackFile) -> Saved {
    Saved {
        result: DownloadResult {
            track_id,
            path: file.path,
            format: file.format,
            lossless: file.lossless,
            size: file.size,
            source: source_name(&file.source).to_string(),
            bitrate_kbps: file.bitrate_kbps,
            linked: true,
            already_saved: true,
        },
        outcome: "Already saved".to_string(),
    }
}

/// Saves a track's audio as a file, as a job (see [`download_once`]). Downloads run one
/// at a time; after a SoundCloud rate limit the queue pauses and the track is tried again
/// (up to 3 times). `None` if the job was cancelled (nothing is left behind).
#[tauri::command]
pub async fn download(
    app: AppHandle,
    state: State<'_, AppState>,
    track_id: u64,
    dir: Option<String>,
) -> CmdResult<Option<DownloadResult>> {
    let dir = dir
        .map(PathBuf::from)
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| download_dir(&state));
    // The real title comes with the lookup, inside the job.
    let cached = lock(&state.tracks).get(&track_id).map(track_label);
    let title = cached
        .or_else(|| library_label(&state, track_id))
        .unwrap_or_else(|| format!("Track {track_id}"));
    let spec = JobSpec::new(JobKind::Download, title).track(track_id);
    state
        .jobs
        .run(spec, |job| async move {
            let mut paused = 0;
            loop {
                match attempt(
                    &app,
                    &job,
                    track_id,
                    &dir,
                    Priority::Manual,
                    Context::Single,
                )
                .await
                {
                    Ok(saved) => {
                        job.outcome(saved.outcome);
                        return Ok(saved.result);
                    }
                    Err(TrackError::RateLimited(pause)) => {
                        if paused >= MAX_RATE_LIMIT_RETRIES {
                            return Err(
                                "SoundCloud keeps refusing requests (rate limit); try again later"
                                    .to_string(),
                            );
                        }
                        paused += 1;
                        warn!(
                            track_id,
                            attempt = paused,
                            "rate limited, pausing downloads"
                        );
                        job.wait_out(pause).await;
                    }
                    Err(TrackError::Unavailable(reason)) => {
                        return Err(format!("Can't download this track: {reason}."));
                    }
                    Err(TrackError::Failed(reason)) => return Err(reason),
                }
            }
        })
        .await
}

/// Clears the "batch running" flag when the batch ends, however it ends.
struct BatchRunning<'a>(&'a AtomicBool);

impl Drop for BatchRunning<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// "Download all": saves the tracks, in order, as one job (`title` names it, e.g.
/// "Download all · Likes") that runs in the background; returns its id once it started.
/// Every track takes a bulk turn in the download lane, so single downloads go first.
/// Each finished track is sent as a `download-item` event. Only one batch runs at a time.
#[tauri::command]
pub async fn download_batch(
    app: AppHandle,
    state: State<'_, AppState>,
    track_ids: Vec<u64>,
    title: String,
) -> CmdResult<u64> {
    if track_ids.is_empty() {
        return Err("No tracks to download".into());
    }
    if state.batch_running.swap(true, Ordering::SeqCst) {
        return Err("A download batch is already running".into());
    }
    let dir = download_dir(&state);
    let (started, job_id) = tokio::sync::oneshot::channel();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let _running = BatchRunning(&state.batch_running);
        let spec = JobSpec::new(JobKind::Download, title);
        let app = &app;
        let _ = state
            .jobs
            .run(spec, |job| async move {
                let _ = started.send(job.id());
                let summary = run_download_batch(&job, &track_ids, |track_id, item| {
                    batch_item(app, &job, track_id, &dir, item)
                })
                .await?;
                job.outcome(summary.text());
                Ok::<_, String>(())
            })
            .await;
    });
    job_id
        .await
        .map_err(|_| "The download batch could not start".to_string())
}

/// One track of a batch: tries it, tells the UI how it ended (a rate-limited try is
/// repeated after the pause, so it says nothing yet).
async fn batch_item(
    app: &AppHandle,
    job: &JobHandle,
    track_id: u64,
    dir: &Path,
    item: BatchItem,
) -> Result<ItemOk, ItemError> {
    let batch_job_id = job.id();
    let emit = |result: Option<DownloadResult>, error: Option<String>| {
        let _ = app.emit(
            "download-item",
            DownloadItem {
                batch_job_id,
                track_id,
                result,
                error,
            },
        );
    };
    match attempt(
        app,
        job,
        track_id,
        dir,
        Priority::Bulk,
        Context::Batch(item),
    )
    .await
    {
        Ok(saved) => {
            let outcome = if saved.result.already_saved {
                ItemOk::AlreadySaved
            } else {
                ItemOk::Saved
            };
            emit(Some(saved.result), None);
            Ok(outcome)
        }
        Err(TrackError::RateLimited(pause)) => {
            warn!(track_id, "rate limited, pausing downloads");
            Err(ItemError::RateLimited(pause))
        }
        Err(TrackError::Unavailable(reason)) => {
            let reason = format!("Can't download this track: {reason}.");
            warn!(track = %logged_track(app, track_id), %reason, "skipped in Download all");
            emit(None, Some(reason.clone()));
            Err(ItemError::Skipped(reason))
        }
        Err(TrackError::Failed(reason)) => {
            warn!(track = %logged_track(app, track_id), %reason, "download failed in Download all");
            emit(None, Some(reason.clone()));
            Err(ItemError::Failed(reason))
        }
    }
}

/// A track for the log: "Artist – Title (id)", or just the id if it was never looked up.
pub(crate) fn logged_track(app: &AppHandle, track_id: u64) -> String {
    let state = app.state::<AppState>();
    match lock(&state.tracks).get(&track_id) {
        Some(track) => format!("{} ({track_id})", track_label(track)),
        None => track_id.to_string(),
    }
}

/// Links the saved file to the track in the library, storing the track first if needed.
/// The file exists either way, so a failure is only reported back (and logged), not fatal.
fn link_file(
    state: &AppState,
    track: &ScTrack,
    fetched: &FetchedAudio,
    format: &str,
) -> Result<(), String> {
    let result = try_link_file(state, track, fetched, format);
    if let Err(reason) = &result {
        warn!(%reason, "could not link the saved file to the track");
    }
    result
}

fn try_link_file(
    state: &AppState,
    track: &ScTrack,
    fetched: &FetchedAudio,
    format: &str,
) -> Result<(), String> {
    let mut library = state.library().map_err(|e| e.to_string())?;
    // A lossy path string would link to a file that doesn't exist.
    let absolute = std::path::absolute(&fetched.path).unwrap_or_else(|_| fetched.path.clone());
    let path = absolute
        .to_str()
        .ok_or("the path is not valid UTF-8")?
        .to_string();
    let internal = track_id_for_soundcloud(track.id);
    let stored = library
        .tracks_by_ids(std::slice::from_ref(&internal))
        .map(|found| found.contains_key(&internal))
        .unwrap_or(false);
    if !stored
        && !track.stub
        && let Err(e) = library.add_sc_tracks_to_library(std::slice::from_ref(track))
    {
        return Err(format!("could not store the track: {e}"));
    }
    library
        .execute(Command::SetTrackFile {
            sc_track_id: track.id,
            file: TrackFileInfo {
                path,
                format: format.to_string(),
                lossless: fetched.lossless,
                size: fetched.size,
                content_hash: fetched.content_hash.clone(),
                source: fetched.provider.to_string(),
                bitrate_kbps: fetched.bitrate_kbps,
            },
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The background jobs for the jobs drawer, oldest first (changes come as `job` events).
#[tauri::command]
pub fn jobs(state: State<'_, AppState>) -> Vec<JobInfo> {
    state.jobs.list().into_iter().map(JobInfo::from).collect()
}

/// Cancels a waiting or running job; `false` if it already ended.
#[tauri::command]
pub fn cancel_job(state: State<'_, AppState>, id: u64) -> bool {
    state.jobs.cancel(id)
}

/// Cancels every waiting and running download; how many there were.
#[tauri::command]
pub fn cancel_downloads(state: State<'_, AppState>) -> usize {
    state.jobs.cancel_kind(JobKind::Download)
}

/// Removes the finished jobs from the list.
#[tauri::command]
pub fn clear_finished_jobs(state: State<'_, AppState>) {
    state.jobs.clear_finished();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(source: &str) -> TrackFile {
        TrackFile {
            path: "/music/a.m4a".into(),
            format: "m4a".into(),
            lossless: Some(false),
            size: 1,
            content_hash: String::new(),
            source: source.into(),
            bitrate_kbps: Some(160),
            added_at: 0,
        }
    }

    #[test]
    fn only_a_stream_copy_is_upgraded_and_only_when_the_original_is_offered() {
        assert!(is_stream_upgrade(&file("soundcloud-stream"), true));
        assert!(!is_stream_upgrade(&file("soundcloud-stream"), false));
        assert!(!is_stream_upgrade(&file("soundcloud-download"), true));
    }
}

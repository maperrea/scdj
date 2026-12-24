//! Downloading original files, and the background jobs commands.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use scdj_acquire::{
    AudioProvider, Availability, FetchedAudio, ProviderChain, SoundCloudDownloadProvider,
};
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::settings::default_download_dir;
use scdj_core::{
    BatchItem, Command, DownloadTurn, ItemError, ItemOk, JobHandle, JobKind, JobSpec, Priority,
    TrackFile, TrackFileInfo, run_download_batch, setting_keys,
};
use scdj_soundcloud::{ScTrack, SoundCloudSource};
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::{debug, warn};

use super::{CmdResult, FlagGuard};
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

/// "Saved original as FLAC, lossless, 41.2 MB" / "Saved stream as M4A (AAC 160 kbps), 7.3 MB".
fn outcome_text(fetched: &FetchedAudio, format: &str) -> String {
    let quality = if fetched.provider == STREAM_PROVIDER {
        match (fetched.codec, fetched.bitrate_kbps) {
            (Some(codec), Some(kbps)) => format!(" ({codec} {kbps} kbps)"),
            (Some(codec), None) => format!(" ({codec})"),
            _ => String::new(),
        }
    } else {
        match fetched.lossless {
            Some(true) => ", lossless".to_string(),
            Some(false) => ", lossy".to_string(),
            None => String::new(),
        }
    };
    format!(
        "Saved {} as {}{quality}, {:.1} MB",
        if fetched.provider == STREAM_PROVIDER {
            "stream"
        } else {
            "original"
        },
        format.to_uppercase(),
        fetched.size as f64 / 1_000_000.0
    )
}

/// An error from the work done inside `turn`: a rate limit pauses the lane right away,
/// before the turn is released.
fn error_in_turn(turn: &DownloadTurn<'_>, e: impl Into<scdj_acquire::Error>) -> ItemError {
    let e = e.into();
    if e.is_rate_limited() {
        ItemError::RateLimited(turn.rate_limited(e.retry_after()))
    } else {
        ItemError::Failed(e.to_string())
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
) -> Result<Saved, ItemError> {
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
            Err(ItemError::Failed(format!("the download crashed ({e})")))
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
) -> Result<Saved, ItemError> {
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
    let stream_copy = saved_file(state, track_id);
    if let Some(file) = stream_copy
        .as_ref()
        .filter(|file| file.source != STREAM_PROVIDER)
    {
        return Ok(already_saved(track_id, file.clone()));
    }
    let track = state
        .client()
        .track(track_id)
        .await
        .map_err(|e| error_in_turn(&turn, e))?;
    state.remember_tracks([&track]);
    let label = track_label(&track);
    match &context {
        Context::Single => job.title(&label),
        Context::Batch(item) => item.label(&label),
    }

    // Only the original replaces a stream copy, so a failure never produces a second one.
    let provider: Box<dyn AudioProvider> = if let Some(file) = &stream_copy {
        let original = SoundCloudDownloadProvider::new(state.client(), state.http.clone());
        if original.availability(&track) != Availability::Available {
            return Ok(already_saved(track_id, file.clone()));
        }
        Box::new(original)
    } else {
        Box::new(ProviderChain::soundcloud(
            state.client(),
            state.http.clone(),
        ))
    };
    if let Availability::Unavailable(reason) = provider.availability(&track) {
        return Err(ItemError::Skipped(format!(
            "Can't download this track: {reason}."
        )));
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
        .map_err(|e| error_in_turn(&turn, e))?;
    job.fetched();
    debug!(path = %fetched.path.display(), source = fetched.provider, "downloaded");
    let format = fetched
        .format
        .extension()
        .map_or_else(|| "audio".to_string(), str::to_string);
    let linked = link_file(state, &track, &fetched, &format);
    let mut outcome = outcome_text(&fetched, &format);
    match (&linked, &stream_copy) {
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
            source: fetched.provider.to_string(),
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
            source: file.source,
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
) -> CmdResult<Option<DownloadResult>> {
    let dir = download_dir(&state);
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
                    Err(ItemError::RateLimited(pause)) => {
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
                    Err(ItemError::Skipped(reason) | ItemError::Failed(reason)) => {
                        return Err(reason);
                    }
                }
            }
        })
        .await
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
    let running =
        FlagGuard::acquire(&state.batch_running).ok_or("A download batch is already running")?;
    let dir = download_dir(&state);
    let (started, job_id) = tokio::sync::oneshot::channel();
    tauri::async_runtime::spawn(async move {
        let _running = running;
        let state = app.state::<AppState>();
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
        Err(e) => {
            match &e {
                ItemError::RateLimited(_) => warn!(track_id, "rate limited, pausing downloads"),
                ItemError::Skipped(reason) | ItemError::Failed(reason) => {
                    warn!(track = %logged_track(app, track_id), %reason, "not saved in Download all");
                    emit(None, Some(reason.clone()));
                }
            }
            Err(e)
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

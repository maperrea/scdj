//! Downloading original files, and the background jobs commands.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use scdj_acquire::{
    AudioProvider, Availability, FetchedAudio, ORIGINAL_PROVIDER, ProviderChain, STREAM_PROVIDER,
    SoundCloudDownloadProvider,
};
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::settings::default_download_dir;
use scdj_core::{
    BatchItem, BatchStopped, DownloadTurn, ItemError, ItemOk, JobHandle, JobInfo, JobKind, JobSpec,
    Priority, TrackFileInfo, run_download_batch, setting_keys,
};
use scdj_soundcloud::{ScTrack, SoundCloudSource};
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::{debug, warn};

use super::{CmdResult, err, youtube};
use crate::dto::{DownloadItem, DownloadResult};
use crate::state::{AppState, lock};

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
pub(crate) fn saved_file(state: &AppState, track_id: u64) -> Option<TrackFileInfo> {
    state.library().ok()?.saved_file(track_id).ok()?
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
    let original = fetched.provider == ORIGINAL_PROVIDER;
    let quality = if !original {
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
        if original { "original" } else { "stream" },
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
        not_saved(&e)
    }
}

/// `Skipped` if there is no file to be had for the track, `Failed` if it may work later
/// (network trouble, disk errors, an expired session).
fn not_saved(e: &scdj_acquire::Error) -> ItemError {
    use scdj_acquire::Error;
    let nothing_offered = matches!(
        e,
        Error::Unavailable(_) | Error::SoundCloud(scdj_soundcloud::Error::NoPlayableStream { .. })
    );
    if nothing_offered {
        ItemError::Skipped(e.to_string())
    } else {
        ItemError::Failed(e.to_string())
    }
}

/// Looking the track up showed that it was deleted (or is private now).
fn is_gone(e: &scdj_soundcloud::Error) -> bool {
    matches!(e, scdj_soundcloud::Error::Status { status, .. } if matches!(status.as_u16(), 404 | 410))
}

/// A track's file, and what the job says about it.
pub(crate) struct Saved {
    pub(crate) result: DownloadResult,
    outcome: String,
}

impl Saved {
    /// `linked`: the file belongs to the track in the library now.
    pub(super) fn new(track_id: u64, fetched: &FetchedAudio, linked: bool) -> Self {
        let format = file_format(fetched);
        Self {
            outcome: outcome_text(fetched, &format),
            result: DownloadResult {
                track_id,
                path: fetched.path.display().to_string(),
                format,
                lossless: fetched.lossless,
                size: fetched.size,
                source: fetched.provider.to_string(),
                bitrate_kbps: fetched.bitrate_kbps,
                linked,
                already_saved: false,
            },
        }
    }
}

/// "flac", "m4a", …
fn file_format(fetched: &FetchedAudio) -> String {
    fetched
        .format
        .extension()
        .map_or_else(|| "audio".to_string(), str::to_string)
}

/// Where a track's download is asked for.
pub(crate) enum Context {
    /// A click on one track: the job is the track's, with its progress and queue state.
    Single,
    /// One track of "Download all": the job is the batch's.
    Batch(BatchItem),
}

impl Context {
    /// Says which track the job is at.
    pub(super) fn label(&self, job: &JobHandle, label: &str) {
        match self {
            Self::Single => job.title(label),
            Self::Batch(item) => item.label(label),
        }
    }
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

/// Fetches a track's audio into `dir`, reporting to the job.
pub(super) async fn fetch_audio<T: Sync>(
    provider: &dyn AudioProvider<T>,
    track: &T,
    dir: &Path,
    job: &JobHandle,
    context: &Context,
) -> scdj_acquire::Result<FetchedAudio> {
    let last_sent = Mutex::new(0u64);
    let progress = |done: u64, total: Option<u64>| {
        // A batch's job shows its items, not the bytes of the current one.
        if matches!(context, Context::Batch(_)) {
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
    let fetched = provider.fetch(track, dir, &progress).await?;
    job.fetched();
    debug!(path = %fetched.path.display(), source = fetched.provider, "downloaded");
    Ok(fetched)
}

/// The work for one track, shared by single downloads and batches: a track with a file
/// already is done without a request or a turn; otherwise it waits for its turn in the
/// download lane, looks the track up again inside the turn (the download link in it
/// expires), then saves the original when the uploader allows downloads, otherwise
/// SoundCloud's own (non-DRM) stream. The file is linked to the track in the library
/// (which adds the track to it). A saved stream copy is replaced by the original once
/// the uploader allows downloads (the old file stays on disk). YouTube's videos go their
/// own way once it is their turn ([`youtube::save`]).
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
    if let Some(file) = saved_file(state, track_id).filter(|file| keeps(file, true)) {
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
    let video = lock(&state.youtube_videos).get(&track_id).cloned();
    if let Some(video) = video {
        return youtube::save(&job, track_id, &video, &dir, &context)
            .await
            .map_err(|e| error_in_turn(&turn, e));
    }
    // Another download may have saved it while this waited.
    let stream_copy = saved_file(state, track_id);
    if let Some(file) = stream_copy.as_ref().filter(|file| keeps(file, true)) {
        return Ok(already_saved(track_id, file.clone()));
    }
    let track = state.client().track(track_id).await.map_err(|e| {
        if is_gone(&e) {
            ItemError::Skipped(e.to_string())
        } else {
            error_in_turn(&turn, e)
        }
    })?;
    state.remember_tracks([&track]);
    context.label(&job, &track_label(&track));

    // Only the original replaces a stream copy, so a failure never produces a second one.
    let provider: Box<dyn AudioProvider> = if let Some(file) = &stream_copy {
        let original = SoundCloudDownloadProvider::new(state.client(), state.http.clone());
        if keeps(
            file,
            original.availability(&track) == Availability::Available,
        ) {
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
    let fetched = fetch_audio(provider.as_ref(), &track, &dir, &job, &context)
        .await
        .map_err(|e| error_in_turn(&turn, e))?;
    let linked = link_file(state, &track, &fetched)
        .inspect_err(|reason| warn!(%reason, "could not link the saved file to the track"));
    let mut saved = Saved::new(track_id, &fetched, linked.is_ok());
    match (&linked, &stream_copy) {
        (Err(reason), _) => {
            saved.outcome.push_str(&format!(
                "; not added to the library ({reason}), the file is at {}",
                fetched.path.display()
            ));
        }
        (Ok(()), Some(old)) => {
            saved.outcome.push_str(&format!(
                "; replaced the stream copy, the old file is kept at {}",
                old.path
            ));
        }
        (Ok(()), None) => {}
    }
    Ok(saved)
}

/// Whether a saved file stays: only a stream copy is replaced, and only by the original.
fn keeps(file: &TrackFileInfo, original_offered: bool) -> bool {
    file.source != STREAM_PROVIDER || !original_offered
}

fn already_saved(track_id: u64, file: TrackFileInfo) -> Saved {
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
        .or_else(|| {
            lock(&state.youtube_videos)
                .get(&track_id)
                .map(youtube::label)
        })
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
                    Err(
                        ItemError::Skipped(reason)
                        | ItemError::Failed(reason)
                        | ItemError::Stop(reason),
                    ) => {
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
/// Each finished track is sent as a `download-item` event. Batches run one after the
/// other, in the order they were started; until then a batch's job is queued. It saves to the
/// download folder chosen when it starts to run.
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
    let spec = JobSpec::new(JobKind::Download, title).after_batches();
    let (id, run) = state.jobs.prepare(spec, move |job| async move {
        let app = &app;
        let dir = download_dir(&app.state::<AppState>());
        let summary = run_download_batch(&job, &track_ids, |track_id, item| {
            batch_item(app, &job, track_id, &dir, item)
        })
        .await?;
        job.outcome(summary.text());
        Ok::<_, BatchStopped>(())
    });
    tauri::async_runtime::spawn(run);
    Ok(id)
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
            if let Some(reason) = final_reason(app, track_id, &e, "Download all") {
                emit(None, Some(reason));
            }
            Err(e)
        }
    }
}

/// Logs why a batch (`what`) didn't get a track. The reason to tell the UI, unless the
/// track is tried again after a rate limit.
pub(crate) fn final_reason(
    app: &AppHandle,
    track_id: u64,
    error: &ItemError,
    what: &str,
) -> Option<String> {
    let Some(reason) = error.reason() else {
        warn!(track_id, "rate limited, pausing downloads");
        return None;
    };
    warn!(track = %logged_track(app, track_id), %reason, "not saved in {what}");
    Some(reason.to_string())
}

/// A track for the log: "Artist – Title (id)", or just the id if it was never looked up.
fn logged_track(app: &AppHandle, track_id: u64) -> String {
    let state = app.state::<AppState>();
    match lock(&state.tracks).get(&track_id) {
        Some(track) => format!("{} ({track_id})", track_label(track)),
        None => track_id.to_string(),
    }
}

/// Links the saved file to the track in the library. The file exists either way, so a
/// failure isn't fatal.
fn link_file(state: &AppState, track: &ScTrack, fetched: &FetchedAudio) -> CmdResult<()> {
    let file = TrackFileInfo {
        path: String::new(),
        format: file_format(fetched),
        lossless: fetched.lossless,
        size: fetched.size,
        content_hash: fetched.content_hash.clone(),
        source: fetched.provider.to_string(),
        bitrate_kbps: fetched.bitrate_kbps,
    };
    state
        .library()?
        .link_track_file(track, &fetched.path, file)
        .map_err(err)
}

/// The background jobs for the jobs drawer, oldest first (changes come as `job` events).
#[tauri::command]
pub fn jobs(state: State<'_, AppState>) -> Vec<JobInfo> {
    state.jobs.list()
}

/// Cancels a waiting or running job; `false` if it already ended.
#[tauri::command]
pub fn cancel_job(state: State<'_, AppState>, id: u64) -> bool {
    state.jobs.cancel(id)
}

/// Removes the finished jobs from the list.
#[tauri::command]
pub fn clear_finished_jobs(state: State<'_, AppState>) {
    state.jobs.clear_finished();
}

#[cfg(test)]
mod tests {
    use scdj_acquire::ORIGINAL_PROVIDER;

    use super::*;

    #[test]
    fn a_track_without_a_file_is_skipped_and_trouble_fails() {
        use scdj_acquire::Error;
        use scdj_soundcloud::Error as SoundCloud;

        let status = |code: u16| SoundCloud::Status {
            url: "https://x".into(),
            status: reqwest::StatusCode::from_u16(code).unwrap(),
        };
        let no_stream = SoundCloud::NoPlayableStream {
            track_id: 1,
            encrypted_only: true,
        };
        for e in [Error::Unavailable("x".into()), no_stream.into()] {
            // Single downloads show this text.
            assert_eq!(not_saved(&e), ItemError::Skipped(e.to_string()));
        }
        for e in [
            Error::Status(503),
            Error::Status(403),
            Error::Status(404), // of a file that was offered
            Error::Io(std::io::ErrorKind::StorageFull.into()),
            status(401).into(),
            status(500).into(),
            SoundCloud::NotSignedIn.into(),
        ] {
            assert_eq!(not_saved(&e), ItemError::Failed(e.to_string()));
        }
        // Only the lookup tells that the track itself is gone.
        let gone = [401, 403, 404, 410, 500].map(|code| is_gone(&status(code)));
        assert_eq!(gone, [false, false, true, true, false]);
    }

    #[test]
    fn only_a_stream_copy_is_replaced_and_only_by_an_offered_original() {
        let file = |source: &str| TrackFileInfo {
            path: String::new(),
            format: "m4a".into(),
            lossless: None,
            size: 1,
            content_hash: String::new(),
            source: source.into(),
            bitrate_kbps: None,
        };
        assert!(keeps(&file(ORIGINAL_PROVIDER), true));
        assert!(keeps(&file(STREAM_PROVIDER), false));
        assert!(!keeps(&file(STREAM_PROVIDER), true));
    }
}

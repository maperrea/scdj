//! Downloading original files, and the background jobs commands.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use scdj_acquire::{
    AudioProvider, Availability, FetchedAudio, ProviderChain, SoundCloudDownloadProvider,
};
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::settings::default_download_dir;
use scdj_core::{Command, JobKind, JobSpec, TrackFile, TrackFileInfo, setting_keys};
use scdj_soundcloud::ScTrack;
use tauri::State;
use tracing::{debug, warn};

use super::{CmdResult, err, full_track};
use crate::dto::{DownloadResult, JobInfo};
use crate::state::{AppState, lock};

/// The chosen download folder, or the default.
fn download_dir(state: &AppState) -> PathBuf {
    state
        .library()
        .ok()
        .and_then(|library| library.setting(&setting_keys::DOWNLOAD_DIR).ok().flatten())
        .unwrap_or_else(default_download_dir)
}

/// A file saved for the track earlier that is still on disk.
fn saved_file(state: &AppState, track_id: u64) -> Option<TrackFile> {
    let file = state.library().ok()?.track_file(track_id).ok()??;
    Path::new(&file.path).is_file().then_some(file)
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
    saved.source == "soundcloud-stream" && original_available
}

/// Saves a track's audio as a file, as a job: the original when the uploader allows
/// downloads, otherwise SoundCloud's own (non-DRM) stream. The file is linked to the track
/// in the library (which adds the track to it). A track that has a file already is not
/// downloaded again, except to replace a stream copy with the original once the uploader
/// allows downloads (the old file stays on disk). `None` if the job was cancelled
/// (nothing is left behind).
#[tauri::command]
pub async fn download(
    state: State<'_, AppState>,
    track_id: u64,
    dir: Option<String>,
) -> CmdResult<Option<DownloadResult>> {
    let track = full_track(&state, track_id).await?;
    let mut provider: Box<dyn AudioProvider> = Box::new(ProviderChain::soundcloud(
        state.client(),
        state.http.clone(),
    ));
    let mut saved = saved_file(&state, track_id);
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
    if saved.is_none()
        && let Availability::Unavailable(reason) = provider.availability(&track)
    {
        return Err(format!("Can't download this track: {reason}."));
    }
    let dir = dir
        .map(PathBuf::from)
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| download_dir(&state));

    let title = if track.artist.is_empty() {
        track.title.clone()
    } else {
        format!("{} – {}", track.artist, track.title)
    };
    let spec = JobSpec::new(JobKind::Download, title).track(track_id);
    let library_state: &AppState = &state;
    state
        .jobs
        .run(spec, |job| async move {
            if let Some(file) = saved {
                job.outcome("Already saved".to_string());
                return Ok(DownloadResult {
                    track_id,
                    path: file.path,
                    format: file.format,
                    lossless: file.lossless,
                    size: file.size,
                    source: source_name(&file.source).to_string(),
                    bitrate_kbps: file.bitrate_kbps,
                    linked: true,
                    already_saved: true,
                });
            }
            let last_sent = Mutex::new(0u64);
            let progress = |done: u64, total: Option<u64>| {
                let mut last = lock(&last_sent);
                // At most every 256 kB, plus the final update (and a restart from 0 when
                // the next source takes over).
                if done < *last || done - *last >= 256 * 1024 || Some(done) == total {
                    *last = done;
                    job.progress(done, total);
                }
            };
            let fetched = provider.fetch(&track, &dir, &progress).await.map_err(err)?;
            debug!(path = %fetched.path.display(), source = fetched.provider, "downloaded");
            let source = source_name(fetched.provider);
            let format = fetched
                .format
                .extension()
                .map_or_else(|| "audio".to_string(), str::to_string);
            let linked = link_file(library_state, &track, &fetched, &format);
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
            let linked = linked.is_ok();
            job.outcome(outcome);
            Ok(DownloadResult {
                track_id,
                path: fetched.path.display().to_string(),
                format,
                lossless: fetched.lossless,
                size: fetched.size,
                source: source.to_string(),
                bitrate_kbps: fetched.bitrate_kbps,
                linked,
                already_saved: false,
            })
        })
        .await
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

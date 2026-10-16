//! Downloading original files, and the background jobs commands.

use std::path::PathBuf;
use std::sync::Mutex;

use scdj_acquire::{AudioProvider, Availability, SoundCloudDownloadProvider};
use scdj_core::settings::default_download_dir;
use scdj_core::{JobKind, JobSpec, setting_keys};
use tauri::State;
use tracing::debug;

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

/// Saves the original file of a downloadable track, as a job. `None` if the job was
/// cancelled (nothing is left behind).
#[tauri::command]
pub async fn download(
    state: State<'_, AppState>,
    track_id: u64,
    dir: Option<String>,
) -> CmdResult<Option<DownloadResult>> {
    let track = full_track(&state, track_id).await?;
    let provider = SoundCloudDownloadProvider::new(state.client(), state.http.clone());
    if let Availability::Unavailable(reason) = provider.availability(&track) {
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
    state
        .jobs
        .run(spec, |job| async move {
            let last_sent = Mutex::new(0u64);
            let progress = |done: u64, total: Option<u64>| {
                let mut last = lock(&last_sent);
                // At most every 256 kB, plus the final update.
                if done - *last >= 256 * 1024 || Some(done) == total {
                    *last = done;
                    job.progress(done, total);
                }
            };
            let fetched = provider.fetch(&track, &dir, &progress).await.map_err(err)?;
            debug!(path = %fetched.path.display(), "downloaded");
            let format = format!("{:?}", fetched.format).to_lowercase();
            let lossless = fetched.format.is_lossless();
            let quality = match lossless {
                Some(true) => ", lossless",
                Some(false) => ", lossy",
                None => "",
            };
            job.outcome(format!(
                "Saved as {}{quality}, {:.1} MB",
                format.to_uppercase(),
                fetched.size as f64 / 1_000_000.0
            ));
            Ok(DownloadResult {
                track_id,
                path: fetched.path.display().to_string(),
                format,
                lossless,
                size: fetched.size,
            })
        })
        .await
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

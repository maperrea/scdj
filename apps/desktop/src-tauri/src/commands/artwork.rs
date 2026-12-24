//! Waveforms and artwork: the waveform command, the `artwork://` handler, and cache pre-warming.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use scdj_core::{JobKind, JobSpec};
use scdj_soundcloud::artwork;
use tauri::{AppHandle, Manager, State};
use tracing::{debug, info};

use super::{CmdResult, err, full_track};
use crate::state::{AppState, lock};

/// The waveform of a track for the player bar: peak heights 0..=255. `None` when the
/// track has no waveform (or SoundCloud doesn't have it any more); an error only when
/// trying again later may work.
#[tauri::command]
pub async fn waveform(state: State<'_, AppState>, track_id: u64) -> CmdResult<Option<Vec<u8>>> {
    // The URL is already known for most tracks: the list rows in memory, or the library.
    // Only a track outside both (e.g. a search result after a restart) is fetched.
    let cached = lock(&state.tracks).get(&track_id).cloned();
    let known = match cached {
        Some(track) if !track.stub => Some(track.waveform_url),
        _ => state
            .library()?
            .waveform_url(track_id)
            .map_err(err)?
            .map(Some),
    };
    let url = match known {
        Some(url) => url,
        None => full_track(&state, track_id).await?.waveform_url,
    };
    let Some(url) = url else {
        return Ok(None);
    };
    match state.waveforms.get(&url).await {
        Ok(waveform) => Ok(Some(waveform.samples)),
        Err(e) if e.is_permanent() => {
            debug!(error = %e, "waveform unavailable");
            Ok(None)
        }
        Err(e) => Err(err(e)),
    }
}

/// Pause between artwork downloads when pre-warming: SoundCloud's image CDN, not the
/// API, but a library has thousands of covers, so stay gentle (at most 4 per second).
const PREWARM_PAUSE: Duration = Duration::from_millis(250);
/// Pre-warming stops after this many failures in a row (offline, or the CDN refuses).
const PREWARM_MAX_FAILURES: usize = 5;

/// Answers an `artwork://localhost/<encoded image URL>` request from the UI (see
/// `imageSrc` in `packages/backend/src/tauri.ts`): the image from the disk cache, or
/// downloaded and cached. 404 when it can't be had (the UI then hides the image).
pub async fn artwork_response(app: &AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    let response = tauri::http::Response::builder();
    let url =
        percent_encoding::percent_decode_str(path.trim_start_matches('/')).decode_utf8_lossy();
    match app.state::<AppState>().artwork.get(&url).await {
        Ok(image) => response
            .header(tauri::http::header::CONTENT_TYPE, image.content_type)
            // A URL's image never changes.
            .header(
                tauri::http::header::CACHE_CONTROL,
                "max-age=31536000, immutable",
            )
            .body(image.bytes),
        Err(e) => {
            debug!(error = %e, "artwork unavailable");
            response.status(404).body(Vec::new())
        }
    }
    .unwrap_or_default()
}

/// Downloads the list-size artwork of library tracks that isn't cached yet, as a quiet
/// background job (listed afterwards only if it saved something), so the whole library
/// shows artwork offline. If it's already running, it goes another round afterwards
/// (so tracks just imported are included).
pub(super) fn prewarm_artwork(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        state.prewarm_again.store(true, Ordering::SeqCst);
        // Checking again after the flag is released catches a request that arrived
        // just as the last round ended.
        while state.prewarm_again.load(Ordering::SeqCst) {
            if state.prewarming.swap(true, Ordering::SeqCst) {
                return;
            }
            let _running = ClearOnDrop(&state.prewarming);
            while state.prewarm_again.swap(false, Ordering::SeqCst) {
                if let Err(e) = run_artwork_prewarm(&state).await {
                    info!(error = %e, "artwork pre-warming stopped");
                }
            }
        }
    });
}

/// Clears a flag when dropped, also if the task panics.
struct ClearOnDrop<'a>(&'a AtomicBool);

impl Drop for ClearOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

async fn run_artwork_prewarm(state: &AppState) -> CmdResult<()> {
    let urls = state.library()?.artwork_urls().map_err(err)?;
    let unavailable = lock(&state.artwork_unavailable).clone();
    let cache = state.artwork.clone();
    // A file check per track: off the async runtime.
    let missing: Vec<String> = tokio::task::spawn_blocking(move || {
        urls.iter()
            .map(|url| artwork::sized(url, artwork::LIST_SIZE))
            .filter(|url| !unavailable.contains(url) && cache.cached_path(url).is_none())
            .collect()
    })
    .await
    .map_err(err)?;
    if missing.is_empty() {
        return Ok(());
    }
    let spec = JobSpec::new(JobKind::Artwork, "Cache artwork").quiet();
    state
        .jobs
        .run(spec, |job| async move {
            let total = missing.len() as u64;
            let (mut saved, mut failures) = (0u64, 0);
            for (done, url) in missing.iter().enumerate() {
                job.progress(done as u64, Some(total));
                match state.artwork.get(url).await {
                    Ok(_) => {
                        saved += 1;
                        failures = 0;
                    }
                    Err(e) if e.is_permanent() => {
                        debug!(error = %e, "artwork unavailable");
                        lock(&state.artwork_unavailable).insert(url.clone());
                    }
                    Err(e) => {
                        debug!(error = %e, "could not cache artwork");
                        failures += 1;
                        if failures >= PREWARM_MAX_FAILURES {
                            break;
                        }
                    }
                }
                tokio::time::sleep(PREWARM_PAUSE).await;
            }
            let stopped = failures >= PREWARM_MAX_FAILURES;
            if saved > 0 {
                let covers = if saved == 1 { "cover" } else { "covers" };
                job.outcome(if stopped {
                    format!("Saved {saved} {covers} for offline use, then lost the connection")
                } else {
                    format!("Saved {saved} {covers} for offline use")
                });
            } else if stopped {
                return Err(format!(
                    "stopped after {failures} failed downloads in a row"
                ));
            }
            Ok(())
        })
        .await
        .map(|_| ())
}

//! Resolving a track's stream: which codec and container, DRM results, and how it is described.

use scdj_core::Library;
use scdj_player::{StreamSource, stream_source};
use tauri::{AppHandle, Manager};
use tracing::warn;

use super::full_track;
use crate::state::{AboutAudio, AppState, lock};

/// Why a stream could not be resolved.
pub(super) struct ResolveError {
    pub(super) message: String,
    /// The track turned out to be DRM-only.
    pub(super) drm_only: bool,
}

impl<E: std::fmt::Display> From<E> for ResolveError {
    fn from(e: E) -> Self {
        Self {
            message: e.to_string(),
            drm_only: false,
        }
    }
}

/// Finds the stream to play for a track: loads the track if needed, asks for its stream
/// and sets up the renewal of the signed URL. This settles whether the track is DRM-only:
/// lists show that from now on.
pub(super) async fn resolve_stream(
    app: &AppHandle,
    track_id: u64,
) -> Result<(StreamSource, AboutAudio), ResolveError> {
    let state = app.state::<AppState>();
    let track = full_track(&state, track_id).await?;
    let client = {
        let app = app.clone();
        move || app.state::<AppState>().client()
    };
    match stream_source(client, &track).await {
        Ok(source) => {
            record_drm_result(&state, track_id, false);
            let about = AboutAudio {
                stream: source.info.describe(),
                duration_ms: source.duration.map(|d| d.as_millis() as u64),
                preview_only: source.info.snipped,
                local_file: false,
            };
            Ok((source, about))
        }
        Err(e) => {
            let drm_only = matches!(
                e,
                scdj_soundcloud::Error::NoPlayableStream {
                    encrypted_only: true,
                    ..
                }
            );
            if drm_only {
                record_drm_result(&state, track_id, true);
            }
            Err(ResolveError {
                message: e.to_string(),
                drm_only,
            })
        }
    }
}

/// Remembers whether the track is DRM-only: for this session, and in the library for
/// tracks that are in it.
fn record_drm_result(state: &AppState, sc_track_id: u64, drm_only: bool) {
    lock(&state.drm_results).insert(sc_track_id, drm_only);
    if let Ok(mut library) = state.library() {
        save_drm_result(&mut library, sc_track_id, drm_only);
    }
}

/// For tracks just stored: saves what playing them showed this session.
pub(super) fn save_known_drm_results(state: &AppState, library: &mut Library, track_ids: &[u64]) {
    // Not held while writing: the library lock is never taken while this one is.
    let known: Vec<(u64, bool)> = {
        let results = lock(&state.drm_results);
        track_ids
            .iter()
            .filter_map(|id| Some((*id, *results.get(id)?)))
            .collect()
    };
    for (sc_track_id, drm_only) in known {
        save_drm_result(library, sc_track_id, drm_only);
    }
}

/// Saves the result for a stored track, only when it changes (so plays don't fill the
/// change log).
fn save_drm_result(library: &mut Library, sc_track_id: u64, drm_only: bool) {
    let id = scdj_core::ids::track_id_for_soundcloud(sc_track_id);
    let known = match library.track(&id) {
        Ok(Some(track)) => track.sc_drm_only,
        _ => return,
    };
    if known != Some(drm_only)
        && let Err(e) = library.execute(scdj_core::Command::SetDrmOnly {
            sc_track_id,
            drm_only,
        })
    {
        warn!(error = %e, "could not save the DRM result");
    }
}

//! Resolving a track's stream: which codec and container, DRM results, and how it is described.

use scdj_player::{StreamSource, stream_source};
use tauri::{AppHandle, Manager};
use tracing::warn;

use super::{err, full_track};
use crate::state::{AppState, lock};

/// A resolved stream, with what the player state shows about it.
pub(super) struct ResolvedStream {
    pub(super) source: StreamSource,
    /// e.g. "AAC 160 kbps, HLS".
    pub(super) stream: String,
    pub(super) duration_ms: Option<u64>,
    pub(super) preview_only: bool,
}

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
/// and sets up the renewal of the signed URL.
pub(super) async fn resolve_stream(
    app: &AppHandle,
    track_id: u64,
) -> Result<ResolvedStream, ResolveError> {
    let state = app.state::<AppState>();
    let track = full_track(&state, track_id).await?;
    let source = {
        let app = app.clone();
        stream_source(move || app.state::<AppState>().client(), &track).await
    };
    let source = match source {
        Ok(source) => source,
        Err(e) => {
            let drm_only = matches!(
                e,
                scdj_soundcloud::Error::NoPlayableStream {
                    encrypted_only: true,
                    ..
                }
            );
            return Err(ResolveError {
                message: err(e),
                drm_only,
            });
        }
    };
    Ok(ResolvedStream {
        stream: source.info.describe(),
        duration_ms: source.duration.map(|d| d.as_millis() as u64),
        preview_only: source.info.snipped,
        source,
    })
}

/// Playing or preparing settles whether the track is DRM-only; lists show that from now on.
pub(super) fn record_drm_result(state: &AppState, track_id: u64, drm_only: bool) {
    lock(&state.drm_results).insert(track_id, drm_only);
    remember_drm_result(state, track_id, drm_only);
}

/// Keeps what playing showed in the library, for tracks that are in it (only when it
/// changes, so plays don't fill the change log).
fn remember_drm_result(state: &AppState, sc_track_id: u64, drm_only: bool) {
    let Ok(mut library) = state.library() else {
        return;
    };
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

//! Resolving a track's stream: which codec and container, DRM results, and how it is described.

use std::time::Duration;

use scdj_player::{Container, FreshStream, StreamKind, StreamRefresher, StreamSource};
use scdj_soundcloud::{SoundCloudSource, StreamCodec, StreamInfo, StreamProtocol};
use tauri::{AppHandle, Manager};
use tracing::warn;

use super::{err, full_track};
use crate::state::{AppState, lock};

fn stream_expiry(stream: &scdj_soundcloud::StreamInfo) -> Option<std::time::SystemTime> {
    stream
        .expires_at
        .map(|secs| std::time::UNIX_EPOCH + Duration::from_secs(secs))
}

fn stream_kind(stream: &StreamInfo) -> StreamKind {
    match stream.protocol {
        StreamProtocol::Hls => StreamKind::Hls,
        StreamProtocol::Progressive => StreamKind::Progressive,
    }
}

fn stream_container(stream: &StreamInfo) -> Container {
    match stream.codec {
        StreamCodec::Aac => Container::Mp4,
        StreamCodec::Mp3 => Container::Mp3,
    }
}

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
    let stream = match state.client().stream(&track).await {
        Ok(stream) => stream,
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
    let mut source = StreamSource::new(
        stream.url.parse()?,
        stream_kind(&stream),
        stream_container(&stream),
    );
    source.bitrate = stream.bitrate.map(|kbps| kbps * 1000);
    source.expires_at = stream_expiry(&stream);
    source.duration = (!stream.snipped)
        .then_some(track.duration_ms)
        .filter(|&d| d > 0)
        .map(Duration::from_millis);
    // Signed URLs expire after about two hours: resolve the stream again when that
    // happens (the client refreshes its client_id itself if that is what broke).
    source.refresh = Some({
        let app = app.clone();
        let snipped = stream.snipped;
        StreamRefresher::new(move || {
            let app = app.clone();
            async move {
                let state = app.state::<AppState>();
                // The track is loaded again: its `track_authorization` expires too.
                let track = state
                    .client()
                    .track(track_id)
                    .await
                    .map_err(|e| e.to_string())?;
                let stream = state
                    .client()
                    .stream(&track)
                    .await
                    .map_err(|e| e.to_string())?;
                state.remember_client_id().await;
                if stream.snipped && !snipped {
                    return Err("only a preview is available now".to_string());
                }
                Ok(FreshStream {
                    url: stream.url.parse().map_err(|_| "invalid stream URL")?,
                    expires_at: stream_expiry(&stream),
                    kind: stream_kind(&stream),
                    container: stream_container(&stream),
                })
            }
        })
    });
    Ok(ResolvedStream {
        source,
        stream: describe_stream(&stream),
        duration_ms: (!stream.snipped)
            .then_some(track.duration_ms)
            .filter(|&d| d > 0),
        preview_only: stream.snipped,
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

fn describe_stream(stream: &StreamInfo) -> String {
    let codec = match stream.codec {
        StreamCodec::Aac => "AAC",
        StreamCodec::Mp3 => "MP3",
    };
    let bitrate = stream
        .bitrate
        .map(|b| format!(" {b} kbps"))
        .unwrap_or_default();
    let protocol = match stream.protocol {
        StreamProtocol::Hls => "HLS",
        StreamProtocol::Progressive => "progressive",
    };
    format!("{codec}{bitrate}, {protocol}")
}

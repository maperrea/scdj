//! Playing SoundCloud tracks: resolving their stream and renewing its URL.

use std::sync::Arc;
use std::time::Duration;

use scdj_soundcloud::{ScTrack, SoundCloudSource};

use crate::stream::{StreamRefresher, StreamSource};

/// Resolves the stream of a (fully loaded) track. Its signed URL expires after about two
/// hours; `client` is asked again for every renewal, as an application may replace its
/// client meanwhile (e.g. at a login).
pub async fn stream_source<C: SoundCloudSource + ?Sized + 'static>(
    client: impl Fn() -> Arc<C> + Send + Sync + 'static,
    track: &ScTrack,
) -> scdj_soundcloud::Result<StreamSource> {
    let info = client().stream(track).await?;
    let duration =
        (!info.snipped && track.duration_ms > 0).then(|| Duration::from_millis(track.duration_ms));
    let track_id = track.id;
    let refresh = StreamRefresher::new(move || {
        let client = client();
        async move {
            let renewed = async {
                // The track is loaded again: its `track_authorization` expires too.
                let track = client.track(track_id).await?;
                client.stream(&track).await
            };
            renewed
                .await
                .map_err(|e: scdj_soundcloud::Error| e.to_string())
        }
    });
    Ok(StreamSource {
        info,
        duration,
        refresh: Some(refresh),
    })
}

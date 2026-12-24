//! The OS media controls (media keys, the desktop's now-playing widget): requests from
//! the OS run the same code as the playback commands, and the playback ticker keeps the
//! OS informed of what plays.

use std::time::{Duration, Instant};

use std::sync::Mutex;

use scdj_platform::system_media_controls;
use scdj_platform::{MediaControls, MediaError, MediaEvent, MediaState, NowPlaying};
use scdj_soundcloud::artwork::{DETAIL_SIZE, LIST_SIZE, sized};
use tauri::{AppHandle, Emitter, Manager};
use tracing::{debug, warn};

use crate::commands;
use crate::dto::{MediaCommand, PlaybackState, PlaybackStatus};
use crate::state::{AppState, lock};

/// A position that differs this much from where the last update said playback would
/// be counts as a seek.
const SEEK_THRESHOLD: Duration = Duration::from_secs(1);

/// How long the OS's view is republished at the latest (souvlaki's Position getter
/// returns the last value set and it never emits `Seeked`, so it must be kept fresh).
const REPUBLISH_EVERY: Duration = Duration::from_secs(1);

/// How long a requested seek target stands in for the player's position, so quick
/// relative seeks (the player takes a moment to reflect a seek) add up.
const SEEK_SETTLE: Duration = Duration::from_millis(1500);

/// The last seek target requested through the media controls (track, target, when).
static PENDING_SEEK: Mutex<Option<(u64, Duration, Instant)>> = Mutex::new(None);

/// Registers the media controls, if the OS has them; the app works without.
pub fn start(app: &AppHandle) {
    let handler_app = app.clone();
    match system_media_controls("scdj", "ScDJ", move |event| handle(&handler_app, event)) {
        Ok(controls) => *lock(&app.state::<AppState>().media) = Some(controls),
        Err(e) => warn!(error = %e, "no media controls (media keys, now playing)"),
    }
}

fn handle(app: &AppHandle, event: MediaEvent) {
    debug!(?event, "media control");
    match event {
        MediaEvent::Play => {
            commands::playback::resume_playback(app);
        }
        MediaEvent::Pause => {
            commands::playback::pause_playback(app);
        }
        MediaEvent::Toggle => {
            commands::playback::toggle_playback(app);
        }
        MediaEvent::Stop => {
            commands::playback::stop_playback(app);
        }
        MediaEvent::SeekBy(micros) => {
            let Some((track_id, playing)) = commands::playback::playing_position(app) else {
                return;
            };
            let pending = (*lock(&PENDING_SEEK))
                .filter(|(id, _, at)| *id == track_id && at.elapsed() < SEEK_SETTLE)
                .map(|(_, target, _)| target);
            let position = pending.unwrap_or(playing);
            let target = if micros >= 0 {
                position.saturating_add(Duration::from_micros(micros.unsigned_abs()))
            } else {
                position.saturating_sub(Duration::from_micros(micros.unsigned_abs()))
            };
            seek(app, target);
        }
        MediaEvent::SetPosition(position) => seek(app, position),
        MediaEvent::Raise => raise(app),
        // The queue lives in the UI.
        MediaEvent::Next => {
            let _ = app.emit("media-command", MediaCommand::Next);
        }
        MediaEvent::Previous => {
            let _ = app.emit("media-command", MediaCommand::Previous);
        }
    }
}

/// Forgets the last media-control seek target (a seek came from somewhere else).
pub fn clear_pending_seek() {
    *lock(&PENDING_SEEK) = None;
}

/// Seeks (the player clamps to the track's length).
fn seek(app: &AppHandle, target: Duration) {
    if let Some((track_id, _)) = commands::playback::playing_position(app) {
        *lock(&PENDING_SEEK) = Some((track_id, target, Instant::now()));
    }
    let app = app.clone();
    let position_ms = target.as_millis() as u64;
    tauri::async_runtime::spawn(async move {
        if let Err(e) = commands::playback::seek_playback(app, position_ms).await {
            warn!(error = %e, "could not seek from the media controls");
        }
    });
}

fn raise(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// What the OS was last told, to publish only changes (not every tick).
pub struct Published {
    track_id: u64,
    paused: bool,
    duration_ms: Option<u64>,
    position: Duration,
    at: Instant,
}

impl Published {
    /// Where playback should be by now if nothing but time passed.
    fn expected(&self) -> Duration {
        if self.paused {
            self.position
        } else {
            self.position + self.at.elapsed()
        }
    }
}

/// Publishes a changed playback state (new track, pause or resume, a seek, the end) to
/// the OS, and refreshes the position every second while playing. Called by the
/// playback ticker with each snapshot. Drops the controls at the first error.
pub fn sync(app: &AppHandle, snapshot: &PlaybackState, published: &mut Option<Published>) {
    let state = app.state::<AppState>();
    let mut media = lock(&state.media);
    let Some(controls) = media.as_mut() else {
        return;
    };
    if let Err(e) = publish(&state, controls.as_mut(), snapshot, published) {
        warn!(error = %e, "media controls failed, turning them off");
        *media = None;
    }
}

fn publish(
    state: &AppState,
    controls: &mut dyn MediaControls,
    snapshot: &PlaybackState,
    published: &mut Option<Published>,
) -> Result<(), MediaError> {
    let playing = match (snapshot.status, snapshot.track_id) {
        (PlaybackStatus::Playing, Some(id)) => Some((id, false)),
        (PlaybackStatus::Paused, Some(id)) => Some((id, true)),
        _ => None,
    };
    let Some((track_id, paused)) = playing else {
        // Loading, stopped or ended: nothing plays.
        if published.take().is_some() {
            controls.clear()?;
        }
        return Ok(());
    };
    let position = Duration::from_millis(snapshot.position_ms);
    let new_track = published.as_ref().is_none_or(|p| p.track_id != track_id);
    let new_length = published
        .as_ref()
        .is_some_and(|p| p.duration_ms != snapshot.duration_ms);
    let changed = new_track
        || new_length
        || published.as_ref().is_some_and(|p| {
            p.paused != paused
                || p.expected().abs_diff(position) > SEEK_THRESHOLD
                || (!paused && p.at.elapsed() >= REPUBLISH_EVERY)
        });
    if !changed {
        return Ok(());
    }
    if new_track || new_length {
        controls.set_now_playing(now_playing(state, track_id, snapshot))?;
    }
    controls.set_state(if paused {
        MediaState::Paused { position }
    } else {
        MediaState::Playing { position }
    })?;
    *published = Some(Published {
        track_id,
        paused,
        duration_ms: snapshot.duration_ms,
        position,
        at: Instant::now(),
    });
    Ok(())
}

fn now_playing(state: &AppState, track_id: u64, snapshot: &PlaybackState) -> NowPlaying {
    let track = lock(&state.tracks).get(&track_id).cloned();
    let Some(track) = track else {
        return NowPlaying::default();
    };
    let artwork_url = track
        .artwork_url
        .clone()
        .or_else(|| track.uploader.as_ref().and_then(|u| u.avatar_url.clone()));
    // A cached file (in a size the app shows) is the best cover; otherwise the shell may
    // fetch the URL itself.
    let cover_url = artwork_url.map(|url| {
        match [DETAIL_SIZE, LIST_SIZE]
            .iter()
            .find_map(|size| state.artwork.cached_path(&sized(&url, size)))
            .and_then(|path| url::Url::from_file_path(path).ok())
        {
            Some(file_url) => file_url.into(),
            None => url,
        }
    });
    // A preview is shorter than the track: only the player's length counts.
    let duration_ms = snapshot
        .duration_ms
        .or((!snapshot.preview_only && track.duration_ms > 0).then_some(track.duration_ms));
    NowPlaying {
        title: track.title,
        artist: track.artist,
        duration: duration_ms.map(Duration::from_millis),
        cover_url,
    }
}

//! Playback commands, the preload slot, and the playback ticker that sends `playback` events.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use scdj_core::hlc::wall_clock_ms;
use scdj_player::{PlayOptions, Playback, StreamSource};
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::{debug, warn};

use super::stream::{ResolveError, record_drm_result, resolve_stream};
use super::{CmdResult, err};
use crate::dto::{PlayRecorded, PlaybackState, PlaybackStatus};
use crate::media;
use crate::state::{
    AboutAudio, ActivePlayback, AppState, Listening, PlayerSlot, PreloadEntry, Preloaded, lock,
};

/// How long before a prepared stream's URL expires it is not used any more.
const PRELOAD_EXPIRY_MARGIN: Duration = Duration::from_secs(120);

/// The file saved for a track, if the library has one and it is still on disk.
fn local_file_path(state: &AppState, track_id: u64) -> Option<PathBuf> {
    let file = state.library().ok()?.track_file(track_id).ok()??;
    let path = PathBuf::from(file.path);
    path.is_file().then_some(path)
}

/// Plays the track's saved file, if it has one. A file that can't be played (gone, not
/// a format the player decodes) is only logged: the caller then streams the track.
fn play_local(
    state: &AppState,
    track_id: u64,
    options: &PlayOptions,
) -> Option<(Playback, AboutAudio)> {
    let path = local_file_path(state, track_id)?;
    match scdj_player::play_file(&path, options.clone()) {
        Ok(playback) => {
            let kind = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("audio")
                .to_uppercase();
            let about = AboutAudio {
                stream: format!("Local file, {kind}"),
                duration_ms: playback.duration().map(|d| d.as_millis() as u64),
                preview_only: false,
                local_file: true,
            };
            Some((playback, about))
        }
        Err(e) => {
            warn!(track_id, error = %e, "could not play the saved file, streaming instead");
            None
        }
    }
}

/// Finds the track's stream, which settles whether the track is DRM-only: lists show that
/// from now on.
async fn resolve(
    app: &AppHandle,
    track_id: u64,
) -> Result<(StreamSource, AboutAudio), ResolveError> {
    let state = app.state::<AppState>();
    let resolved = resolve_stream(app, track_id).await;
    match &resolved {
        Ok(_) => record_drm_result(&state, track_id, false),
        Err(e) if e.drm_only => record_drm_result(&state, track_id, true),
        Err(_) => {}
    }
    let resolved = resolved?;
    let about = AboutAudio {
        stream: resolved.stream,
        duration_ms: resolved.duration_ms,
        preview_only: resolved.preview_only,
        local_file: false,
    };
    Ok((resolved.source, about))
}

/// Gets the next track ready in the background, so playing it starts at once. Replaces
/// an earlier preload. Failures are only logged: playing the track reports them.
#[tauri::command]
pub async fn preload(app: AppHandle, state: State<'_, AppState>, track_id: u64) -> CmdResult<()> {
    // The track that plays (or is about to) needs no preparing.
    let current = match &*lock(&state.player) {
        PlayerSlot::Loading { track_id, .. } => Some(*track_id),
        PlayerSlot::Active(active) => Some(active.track_id),
        _ => None,
    };
    if current == Some(track_id) {
        return Ok(());
    }
    // A saved file starts instantly, so there is nothing to prepare.
    if local_file_path(&state, track_id).is_some() {
        *lock(&state.preloaded) = None;
        return Ok(());
    }
    let generation = {
        let mut slot = lock(&state.preloaded);
        if slot
            .as_ref()
            .is_some_and(|entry| entry.track_id == track_id)
        {
            return Ok(());
        }
        let generation = state.next_play_generation();
        // Dropping the old entry cancels its downloads.
        *slot = Some(PreloadEntry {
            track_id,
            generation,
            ready: None,
        });
        generation
    };
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let (source, about) = match resolve(&app, track_id).await {
            Ok(resolved) => resolved,
            Err(e) => {
                debug!(track_id, error = %e.message, "could not preload");
                return;
            }
        };
        let wanted = |entry: &&mut PreloadEntry| entry.generation == generation;
        if lock(&state.preloaded).as_mut().filter(wanted).is_none() {
            return;
        }
        let expires_at = source.expires_at;
        let prepared = match scdj_player::prepare(state.http.clone(), source) {
            Ok(prepared) => prepared,
            Err(e) => {
                debug!(track_id, error = %e, "could not prepare");
                return;
            }
        };
        if let Some(entry) = lock(&state.preloaded).as_mut().filter(wanted) {
            entry.ready = Some(Preloaded {
                prepared,
                about,
                expires_at,
            });
        }
    });
    Ok(())
}

/// Takes the preload of `track_id` if it is ready and its stream is still good; any
/// other preload is dropped.
fn take_preloaded(state: &AppState, track_id: u64) -> Option<Preloaded> {
    let entry = lock(&state.preloaded).take()?;
    if entry.track_id != track_id {
        return None;
    }
    let ready = entry.ready?;
    let fresh = ready
        .expires_at
        .is_none_or(|t| t > std::time::SystemTime::now() + PRELOAD_EXPIRY_MARGIN);
    fresh.then_some(ready)
}

/// Starts the track's audio: its saved file, else what was preloaded, else its stream.
async fn start_audio(
    app: &AppHandle,
    track_id: u64,
) -> Result<(Playback, AboutAudio), ResolveError> {
    let state = app.state::<AppState>();
    let options = PlayOptions {
        volume: state.volume.clone(),
    };
    if let Some(local) = play_local(&state, track_id, &options) {
        *lock(&state.preloaded) = None;
        return Ok(local);
    }
    if let Some(ready) = take_preloaded(&state, track_id) {
        let playback = scdj_player::play_prepared(ready.prepared, options)?;
        return Ok((playback, ready.about));
    }
    let (source, about) = resolve(app, track_id).await?;
    let playback = scdj_player::play_opts(state.http.clone(), source, options)?;
    Ok((playback, about))
}

#[tauri::command]
pub async fn play(
    app: AppHandle,
    state: State<'_, AppState>,
    track_id: u64,
) -> CmdResult<PlaybackState> {
    let started_at = wall_clock_ms() as i64;
    let generation = state.next_play_generation();
    let previous = std::mem::replace(
        &mut *lock(&state.player),
        PlayerSlot::Loading {
            track_id,
            generation,
        },
    );
    end_playback(&app, previous);
    emit_now(&app, &state);

    let started = start_audio(&app, track_id).await;
    state.remember_client_id().await;

    let (next, result) = match started {
        Ok((playback, about)) => {
            let active = ActivePlayback {
                listening: Listening::start(started_at),
                track_id,
                playback: Arc::new(playback),
                about,
            };
            (PlayerSlot::Active(active), Ok(()))
        }
        Err(e) => {
            let failed = PlaybackState {
                status: PlaybackStatus::Error,
                track_id: Some(track_id),
                error: Some(e.message.clone()),
                drm_only: e.drm_only,
                ..PlaybackState::default()
            };
            (PlayerSlot::Finished(failed), Err(e.message))
        }
    };
    let overtaken = {
        let mut slot = lock(&state.player);
        if matches!(*slot, PlayerSlot::Loading { generation: g, .. } if g == generation) {
            *slot = next;
            None
        } else {
            Some(next)
        }
    };
    // A newer request (or a stop) took over meanwhile: how this one ended, a failure
    // included, doesn't matter any more.
    if let Some(unwanted) = overtaken {
        end_playback(&app, unwanted);
        return Ok(current_state(&state.player));
    }
    let snapshot = emit_now(&app, &state);
    result.map(|()| snapshot)
}

#[tauri::command]
pub fn pause(app: AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    if let PlayerSlot::Active(active) = &*lock(&state.player) {
        active.playback.pause();
    }
    emit_now(&app, &state)
}

/// Jumps to a position in the playing track (no-op when nothing plays).
#[tauri::command]
pub async fn seek(app: AppHandle, position_ms: u64) -> CmdResult<PlaybackState> {
    // The seek bar moved on its own: an earlier media-control target is stale.
    media::clear_pending_seek();
    seek_playback(app, position_ms).await
}

pub async fn seek_playback(app: AppHandle, position_ms: u64) -> CmdResult<PlaybackState> {
    let state = app.state::<AppState>();
    // Cloned out of the slot: a seek waits for the decoder thread and the audio device,
    // and must not hold up the ticker and the other commands meanwhile.
    let playback = match &*lock(&state.player) {
        PlayerSlot::Active(active) => Some(active.playback.clone()),
        _ => None,
    };
    // Seeking joins the decoder thread, so do it off the async runtime.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if let Some(playback) = playback {
            playback
                .seek(Duration::from_millis(position_ms))
                .map_err(err)?;
        }
        Ok(emit_now(&app, &state))
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn resume(app: AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    if let PlayerSlot::Active(active) = &*lock(&state.player) {
        active.playback.resume();
    }
    emit_now(&app, &state)
}

#[tauri::command]
pub fn stop(app: AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    let previous = std::mem::replace(&mut *lock(&state.player), PlayerSlot::Idle);
    end_playback(&app, previous);
    emit_now(&app, &state)
}

/// Pauses a playing track and resumes a paused one (what a media key does).
pub fn toggle(app: AppHandle) {
    let paused = match &*lock(&app.state::<AppState>().player) {
        PlayerSlot::Active(active) if !active.playback.is_finished() => active.playback.is_paused(),
        _ => return,
    };
    if paused {
        resume(app);
    } else {
        pause(app);
    }
}

/// The track and position of the active playback, if one is playing or paused.
pub fn playing_position(app: &AppHandle) -> Option<(u64, Duration)> {
    let state = app.state::<AppState>();
    match &*lock(&state.player) {
        PlayerSlot::Active(active) if !active.playback.is_finished() => {
            Some((active.track_id, active.playback.position()))
        }
        _ => None,
    }
}

#[tauri::command]
pub fn playback_state(state: State<'_, AppState>) -> PlaybackState {
    current_state(&state.player)
}

fn emit_now(app: &AppHandle, state: &AppState) -> PlaybackState {
    let snapshot = current_state(&state.player);
    let _ = app.emit("playback", snapshot.clone());
    snapshot
}

/// Ends a playback: stops it and records the listen in the play history. Both happen
/// off the async runtime (stopping joins the decoder thread, recording uses the database).
fn end_playback(app: &AppHandle, slot: PlayerSlot) {
    if let PlayerSlot::Active(mut active) = slot {
        let handle_app = app.clone();
        let handle = std::thread::spawn(move || {
            // Record first: quitting waits for this thread, and stopping can take a while.
            active.tick_listening();
            record_listen(&handle_app, &active);
            active.playback.stop();
        });
        let state = app.state::<AppState>();
        let mut threads = lock(&state.record_threads);
        threads.retain(|t| !t.is_finished());
        threads.push(handle);
    }
}

/// Records how long the playback was heard (short listens are ignored by the library) and
/// tells the UI.
fn record_listen(app: &AppHandle, active: &ActivePlayback) {
    let state = app.state::<AppState>();
    let Ok(mut library) = state.library() else {
        return;
    };
    match library.record_play(
        active.track_id,
        active.listening.started_at,
        active.listening.listened_ms(),
    ) {
        Ok(Some(stats)) => {
            drop(library);
            let _ = app.emit(
                "play-recorded",
                PlayRecorded {
                    track_id: active.track_id,
                    play_count: stats.play_count,
                    last_played_at: stats.last_played_at,
                },
            );
        }
        Ok(None) => {}
        Err(e) => warn!(error = %e, "could not record the play"),
    }
}

/// Records the playback in progress, if any (called when the app exits).
pub fn flush_play(app: &AppHandle) {
    let state = app.state::<AppState>();
    let threads = std::mem::take(&mut *lock(&state.record_threads));
    for thread in threads {
        let _ = thread.join();
    }
    let previous = std::mem::replace(&mut *lock(&state.player), PlayerSlot::Idle);
    if let PlayerSlot::Active(mut active) = previous {
        active.tick_listening();
        record_listen(app, &active);
    }
}

fn current_state(player: &Mutex<PlayerSlot>) -> PlaybackState {
    slot_state(&lock(player))
}

fn slot_state(slot: &PlayerSlot) -> PlaybackState {
    match slot {
        PlayerSlot::Idle => PlaybackState::default(),
        PlayerSlot::Loading { track_id, .. } => PlaybackState {
            status: PlaybackStatus::Loading,
            track_id: Some(*track_id),
            ..PlaybackState::default()
        },
        PlayerSlot::Active(active) => {
            let playback = &active.playback;
            let status = if playback.is_finished() {
                if playback.error().is_some() {
                    PlaybackStatus::Error
                } else {
                    PlaybackStatus::Ended
                }
            } else if playback.is_paused() {
                PlaybackStatus::Paused
            } else {
                PlaybackStatus::Playing
            };
            PlaybackState {
                status,
                track_id: Some(active.track_id),
                position_ms: playback.position().as_millis() as u64,
                duration_ms: playback
                    .duration()
                    .map(|d| d.as_millis() as u64)
                    .or(active.about.duration_ms),
                stream: Some(active.about.stream.clone()),
                preview_only: active.about.preview_only,
                local_file: active.about.local_file,
                error: playback.error(),
                drm_only: false,
            }
        }
        PlayerSlot::Finished(last) => last.clone(),
    }
}

/// Sends `playback` events while something plays (and whenever the state changes),
/// and cleans up finished playbacks.
pub async fn playback_ticker(app: AppHandle) {
    let mut last: Option<PlaybackState> = None;
    let mut published = None;
    let mut interval = tokio::time::interval(Duration::from_millis(200));
    loop {
        interval.tick().await;
        let state = app.state::<AppState>();
        let mut ended = None;
        let snapshot = {
            let mut slot = lock(&state.player);
            if let PlayerSlot::Active(active) = &mut *slot {
                active.tick_listening();
            }
            let mut snapshot = slot_state(&slot);
            if matches!(*slot, PlayerSlot::Active(_))
                && matches!(
                    snapshot.status,
                    PlaybackStatus::Ended | PlaybackStatus::Error
                )
            {
                // Keep the final position and length on screen; played to the end means
                // the whole track.
                if snapshot.status == PlaybackStatus::Ended
                    && let Some(duration) = snapshot.duration_ms
                {
                    snapshot.position_ms = duration;
                }
                let finished = PlayerSlot::Finished(snapshot.clone());
                ended = Some(std::mem::replace(&mut *slot, finished));
            }
            snapshot
        };
        if let Some(ended) = ended {
            end_playback(&app, ended);
        }
        // Every tick: a seek moves the position without changing the status.
        media::sync(&app, &snapshot, &mut published);
        if last.as_ref() != Some(&snapshot) {
            let _ = app.emit("playback", snapshot.clone());
            last = Some(snapshot);
        }
    }
}

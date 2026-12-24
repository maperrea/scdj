//! Playback commands, the preload slot, and the playback ticker that sends `playback` events.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use scdj_core::hlc::wall_clock_ms;
use scdj_player::device_output;
use tauri::{AppHandle, Emitter, Manager, State};
use tracing::{debug, warn};

use super::stream::{record_drm_result, resolve_stream};
use super::{CmdResult, err};
use crate::dto::{PlayRecorded, PlaybackState, PlaybackStatus};
use crate::media;
use crate::state::{
    ActivePlayback, AppState, Listening, PlayerSlot, PreloadEntry, Preloaded, lock,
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
fn play_local(state: &AppState, track_id: u64, started_at: i64) -> Option<ActivePlayback> {
    let path = local_file_path(state, track_id)?;
    match scdj_player::play_file(&path, device_output(state.volume.clone())) {
        Ok(playback) => {
            let kind = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("audio")
                .to_uppercase();
            Some(ActivePlayback {
                listening: Listening::start(started_at),
                track_id,
                duration_ms: playback.duration().map(|d| d.as_millis() as u64),
                playback: Arc::new(playback),
                stream: format!("Local file, {kind}"),
                preview_only: false,
            })
        }
        Err(e) => {
            warn!(track_id, error = %e, "could not play the saved file, streaming instead");
            None
        }
    }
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
        let resolved = resolve_stream(&app, track_id).await;
        let wanted = |state: &AppState| {
            lock(&state.preloaded)
                .as_ref()
                .is_some_and(|entry| entry.generation == generation)
        };
        let resolved = match resolved {
            Ok(resolved) => resolved,
            Err(e) => {
                debug!(track_id, error = %e.message, "could not preload");
                if e.drm_only {
                    record_drm_result(&state, track_id, true);
                }
                return;
            }
        };
        if !wanted(&state) {
            return;
        }
        record_drm_result(&state, track_id, false);
        let expires_at = resolved.source.info.expiry();
        let prepared = match scdj_player::prepare(
            state.http.clone(),
            resolved.source,
            device_output(state.volume.clone()),
        ) {
            Ok(prepared) => prepared,
            Err(e) => {
                debug!(track_id, error = %e, "could not prepare");
                return;
            }
        };
        if let Some(entry) = lock(&state.preloaded)
            .as_mut()
            .filter(|entry| entry.generation == generation)
        {
            entry.ready = Some(Preloaded {
                prepared,
                stream: resolved.stream,
                duration_ms: resolved.duration_ms,
                preview_only: resolved.preview_only,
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
    let _ = app.emit("playback", current_state(&state.player));

    let mut drm_only = false;
    let result: CmdResult<ActivePlayback> = async {
        if let Some(active) = play_local(&state, track_id, started_at) {
            *lock(&state.preloaded) = None;
            return Ok(active);
        }
        if let Some(preloaded) = take_preloaded(&state, track_id) {
            let playback = preloaded.prepared.play().map_err(err)?;
            return Ok(ActivePlayback {
                listening: Listening::start(started_at),
                track_id,
                playback: Arc::new(playback),
                stream: preloaded.stream,
                duration_ms: preloaded.duration_ms,
                preview_only: preloaded.preview_only,
            });
        }
        let resolved = resolve_stream(&app, track_id).await.map_err(|e| {
            drm_only = e.drm_only;
            e.message
        })?;
        let playback = Arc::new(
            scdj_player::play(
                state.http.clone(),
                resolved.source,
                device_output(state.volume.clone()),
            )
            .map_err(err)?,
        );
        Ok(ActivePlayback {
            listening: Listening::start(started_at),
            track_id,
            playback,
            stream: resolved.stream,
            duration_ms: resolved.duration_ms,
            preview_only: resolved.preview_only,
        })
    }
    .await;
    state.remember_client_id().await;
    // Playing settles whether the track is DRM-only; lists show that from now on.
    if result.is_ok() || drm_only {
        record_drm_result(&state, track_id, drm_only);
    }

    let mut slot = lock(&state.player);
    let still_wanted =
        matches!(*slot, PlayerSlot::Loading { generation: g, .. } if g == generation);
    match result {
        Ok(active) if still_wanted => *slot = PlayerSlot::Active(active),
        Ok(active) => {
            // A newer play request took over meanwhile.
            drop(slot);
            stop_in_background(PlayerSlot::Active(active));
            return Ok(current_state(&state.player));
        }
        Err(error) if still_wanted => {
            *slot = PlayerSlot::Finished(PlaybackState {
                status: PlaybackStatus::Error,
                track_id: Some(track_id),
                error: Some(error.clone()),
                drm_only,
                ..PlaybackState::idle()
            });
            drop(slot);
            let _ = app.emit("playback", current_state(&state.player));
            return Err(error);
        }
        Err(error) => return Err(error),
    }
    drop(slot);
    let snapshot = current_state(&state.player);
    let _ = app.emit("playback", snapshot.clone());
    Ok(snapshot)
}

#[tauri::command]
pub fn pause(app: AppHandle) -> PlaybackState {
    pause_playback(&app)
}

pub fn pause_playback(app: &AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    if let PlayerSlot::Active(active) = &*lock(&state.player) {
        active.playback.pause();
    }
    emit_now(app, &state)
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
    resume_playback(&app)
}

pub fn resume_playback(app: &AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    if let PlayerSlot::Active(active) = &*lock(&state.player) {
        active.playback.resume();
    }
    emit_now(app, &state)
}

#[tauri::command]
pub fn stop(app: AppHandle) -> PlaybackState {
    stop_playback(&app)
}

pub fn stop_playback(app: &AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    let previous = std::mem::replace(&mut *lock(&state.player), PlayerSlot::Idle);
    end_playback(app, previous);
    emit_now(app, &state)
}

/// Pauses a playing track and resumes a paused one (what a media key does).
pub fn toggle_playback(app: &AppHandle) -> PlaybackState {
    let state = app.state::<AppState>();
    let paused = match &*lock(&state.player) {
        PlayerSlot::Active(active) if !active.playback.is_finished() => {
            Some(active.playback.is_paused())
        }
        _ => None,
    };
    match paused {
        Some(true) => resume_playback(app),
        Some(false) => pause_playback(app),
        None => current_state(&state.player),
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

/// Stopping joins the decoder thread, so do it off the async runtime.
fn stop_in_background(slot: PlayerSlot) {
    if let PlayerSlot::Active(active) = slot {
        std::thread::spawn(move || active.playback.stop());
    }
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

/// Records how long the playback was heard (once per playback; short listens are
/// ignored by the library) and tells the UI.
fn record_listen(app: &AppHandle, active: &ActivePlayback) {
    if !active.listening.claim() {
        return;
    }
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
        PlayerSlot::Idle => PlaybackState::idle(),
        PlayerSlot::Loading { track_id, .. } => PlaybackState {
            status: PlaybackStatus::Loading,
            track_id: Some(*track_id),
            ..PlaybackState::idle()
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
                    .or(active.duration_ms),
                stream: Some(active.stream.clone()),
                preview_only: active.preview_only,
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
        if let PlayerSlot::Active(active) = &mut *lock(&state.player) {
            active.tick_listening();
        }
        let snapshot = current_state(&state.player);
        let observed = match &*lock(&state.player) {
            PlayerSlot::Active(active) => Some(active.playback.clone()),
            _ => None,
        };
        if matches!(
            snapshot.status,
            PlaybackStatus::Ended | PlaybackStatus::Error
        ) {
            let mut slot = lock(&state.player);
            // Still the playback that was seen finished: a seek may have restarted it,
            // or another track replaced it, since.
            if matches!(&*slot, PlayerSlot::Active(active)
                if observed.as_ref().is_some_and(|p| Arc::ptr_eq(p, &active.playback))
                    && active.playback.is_finished())
            {
                // Keep the final position and length on screen; played to the end
                // means the whole track.
                let mut last = slot_state(&slot);
                if last.status == PlaybackStatus::Ended
                    && let Some(duration) = last.duration_ms
                {
                    last.position_ms = duration;
                }
                let previous = std::mem::replace(&mut *slot, PlayerSlot::Finished(last));
                drop(slot);
                end_playback(&app, previous);
            }
        }
        // Every tick: a seek moves the position without changing the status.
        media::sync(&app, &snapshot, &mut published);
        if last.as_ref() != Some(&snapshot) {
            let _ = app.emit("playback", snapshot.clone());
            last = Some(snapshot);
        }
    }
}

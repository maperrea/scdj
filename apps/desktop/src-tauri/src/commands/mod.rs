//! Commands the UI calls (`invoke`), by area.
//!
//! - `session`: login state, login, logout
//! - `import`: importing into the library, the automatic quick sync
//! - `library`: local library reads and writes, SoundCloud lists
//! - `search`: SoundCloud search and pasted links
//! - `youtube`: YouTube search and downloads
//! - `artwork`: waveform, the `artwork://` handler, pre-warming
//! - `stream`: stream resolving and DRM results
//! - `playback`: playing, preloading, the playback ticker
//! - `volume`: volume and mute
//! - `settings`: app settings
//! - `downloads`: downloads and background jobs
//! - `export_folder`: copying a list's files into a folder
//! - `export_target`: the folders exports copy into, and checking that they are still there
//! - `new_exports`: creating exports of several lists at once, each in its own subfolder
//! - `saved_exports`: the exports remembered, and syncing them
//! - `tags`, `crates`: the user's tags and crates
//! - `track_meta`: the user's own data on tracks, the table's layout
//! - `data`: backups, JSON export and import, the Log view

pub mod artwork;
pub mod crates;
pub mod data;
pub mod downloads;
pub mod export_folder;
mod export_target;
pub mod import;
pub mod library;
pub mod new_exports;
pub mod playback;
pub mod saved_exports;
pub mod search;
pub mod session;
pub mod settings;
pub mod stream;
pub mod tags;
pub mod track_meta;
pub mod volume;
mod youtube;

use std::fmt::Display;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use scdj_soundcloud::{ScTrack, SoundCloudSource};

use crate::state::{AppState, lock};

type CmdResult<T> = Result<T, String>;

fn err(e: impl Display) -> String {
    e.to_string()
}

/// Holds a "running" flag, so only one task of a kind runs; cleared when dropped, however
/// the task ends.
struct FlagGuard(Arc<AtomicBool>);

impl FlagGuard {
    /// `None` if the flag is held already.
    fn acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        (!flag.swap(true, Ordering::SeqCst)).then(|| Self(flag.clone()))
    }
}

impl Drop for FlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A fully loaded track by id.
async fn full_track(state: &AppState, track_id: u64) -> CmdResult<ScTrack> {
    let cached = lock(&state.tracks).get(&track_id).cloned();
    if let Some(track) = cached
        && !track.stub
    {
        return Ok(track);
    }
    let track = state.client().track(track_id).await.map_err(err)?;
    state.remember_tracks([&track]);
    Ok(track)
}

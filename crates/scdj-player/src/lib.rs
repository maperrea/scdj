//! Audio playback for ScDJ.
//!
//! Streams are downloaded into memory while they play (nothing is written to disk),
//! decoded with symphonia (AAC in fragmented MP4, MP3), and played through cpal. Local
//! files (M4A, MP3) play the same way. Encrypted (DRM) HLS streams are refused.

mod buffer;
mod decode;
mod download;
mod engine;
mod error;
mod output;
mod player;
mod soundcloud;
mod stream;
mod volume;

pub use decode::AudioFormat;
pub use error::{Error, Result};
pub use output::{AudioOutput, OutputFactory, device_output};
pub use player::{Playback, Prepared, play, play_file, prepare};
pub use soundcloud::stream_source;
pub use stream::{StreamRefresher, StreamSource};
pub use volume::Volume;

/// Locks a mutex, also after a panic of another holder.
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

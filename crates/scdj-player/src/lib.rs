//! Audio playback for ScDJ.
//!
//! Streams are downloaded into memory while they play (nothing is written to disk),
//! decoded with symphonia (AAC in fragmented MP4, MP3), and played through cpal. Local
//! files (M4A, MP3) play the same way. Encrypted (DRM) HLS streams are refused.

pub mod buffer;
pub mod decode;
pub mod download;
mod engine;
pub mod error;
pub mod hls;
pub mod output;
pub mod player;
mod volume;

pub use decode::{AudioFormat, Container};
pub use error::{Error, Result};
pub use output::AudioOutput;
pub use player::{
    FreshStream, OutputFactory, PlayOptions, Playback, Prepared, RefreshFuture, StreamKind,
    StreamRefresher, StreamSource, play, play_file, play_file_with, play_opts, play_prepared,
    play_prepared_with, play_with, prepare,
};
pub use volume::Volume;

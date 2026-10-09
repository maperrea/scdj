//! Audio acquisition: turning a SoundCloud track into a local audio file.
//!
//! Everything goes through the [`AudioProvider`] interface (PLAN.md §0), so the rest of
//! the app only sees "a track with a local file". Providers:
//! - [`SoundCloudDownloadProvider`]: the original file, when the uploader enabled
//!   downloads on SoundCloud (often lossless).
//!
//! Streams are never saved; only sources the user may download are used.

pub mod file;
pub mod provider;
pub mod soundcloud;

pub use file::AudioFileFormat;
pub use provider::{AudioProvider, Availability, Error, FetchedAudio, Progress, Result};
pub use soundcloud::SoundCloudDownloadProvider;

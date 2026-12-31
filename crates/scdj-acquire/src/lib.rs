//! Audio acquisition: turning a track into a local audio file.
//!
//! Everything goes through the [`AudioProvider`] interface (PLAN.md §0), so the rest of
//! the app only sees "a track with a local file". Providers:
//! - [`SoundCloudDownloadProvider`]: the original file, when the uploader enabled
//!   downloads on SoundCloud (often lossless).
//! - [`SoundCloudStreamProvider`]: SoundCloud's own plain stream, saved as `.m4a`/`.mp3`
//!   (lossy). Encrypted (DRM) streams are never used.
//! - [`YouTubeProvider`]: the audio of a YouTube video, fetched with yt-dlp (lossy).
//!
//! [`ProviderChain`] tries SoundCloud's in order.

pub mod chain;
pub mod file;
pub mod provider;
pub mod remux;
pub mod soundcloud;
pub mod stream;
pub mod youtube;

pub use chain::ProviderChain;
pub use file::AudioFileFormat;
pub use provider::{AudioProvider, Availability, Error, FetchedAudio, Progress, Result};
pub use soundcloud::{ORIGINAL_PROVIDER, SoundCloudDownloadProvider};
pub use stream::{STREAM_PROVIDER, SoundCloudStreamProvider};
pub use youtube::{YOUTUBE_PROVIDER, YouTubeProvider};

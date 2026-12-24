//! SoundCloud access for ScDJ through the public web API (`api-v2.soundcloud.com`),
//! the same API soundcloud.com itself uses. No app registration is needed: the
//! `client_id` is discovered from the web app (see [`client_id`]).
//!
//! The API is undocumented and can change; keep all knowledge about it in this crate.
//! The rest of ScDJ uses the [`SoundCloudSource`] trait and its domain types
//! ([`ScTrack`], [`ScUser`], [`ScPlaylist`]); the api-v2 response types in [`models`]
//! stay inside this crate's backend ([`Client`]).

mod api_v2;
pub mod artwork;
mod cdn;
pub mod client;
pub mod client_id;
pub mod error;
pub mod hls;
pub mod models;
pub mod rate_limit;
pub mod source;
pub mod stream;
pub mod waveform;

pub use artwork::{Artwork, ArtworkCache, ArtworkError};
pub use client::{Client, Config, profile_url};
pub use error::{DownloadUnavailable, Error, Result};
pub use rate_limit::RateLimit;
pub use source::{
    OriginalDownload, Playability, ScFeedEntry, ScFeedItem, ScPlaylist, ScPlaylistLike, ScResolved,
    ScSearchPage, ScTrack, ScTrackLike, ScUser, SoundCloudSource, parse_tag_list,
};
pub use stream::{StreamCodec, StreamInfo, StreamProtocol};
pub use waveform::{Waveform, WaveformCache, WaveformError};

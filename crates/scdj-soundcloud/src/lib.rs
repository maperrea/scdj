//! SoundCloud access for ScDJ through the public web API (`api-v2.soundcloud.com`),
//! the same API soundcloud.com itself uses. No app registration is needed: the
//! `client_id` is discovered from the web app (see `client_id.rs`).
//!
//! The API is undocumented and can change; keep all knowledge about it in this crate.
//! The rest of ScDJ uses the [`SoundCloudSource`] trait and its domain types
//! ([`ScTrack`], [`ScUser`], [`ScPlaylist`]); the api-v2 response types in [`models`]
//! stay inside this crate's backend ([`Client`]); tests elsewhere build tracks from them.

mod api_v2;
pub mod artwork;
mod cdn;
pub mod client;
mod client_id;
mod error;
pub mod hls;
mod links;
pub mod models;
mod rate_limit;
mod source;
pub mod stream;
mod waveform;

pub use artwork::{Artwork, ArtworkCache};
pub use cdn::CdnError;
pub use client::{Client, Config, http_client};
pub use error::{DownloadUnavailable, Error, Result};
pub use links::soundcloud_link;
pub use rate_limit::RateLimit;
pub use source::{
    OriginalDownload, Playability, ScFeedEntry, ScFeedItem, ScPlaylist, ScPlaylistLike, ScResolved,
    ScSearchPage, ScTrack, ScTrackLike, ScUser, SoundCloudSource, parse_tag_list,
};
pub use stream::{StreamCodec, StreamInfo, StreamProtocol};
pub use waveform::{Waveform, WaveformCache};

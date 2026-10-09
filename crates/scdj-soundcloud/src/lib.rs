//! SoundCloud access for ScDJ through the public web API (`api-v2.soundcloud.com`),
//! the same API soundcloud.com itself uses. No app registration is needed: the
//! `client_id` is discovered from the web app (see [`client_id`]).
//!
//! The API is undocumented and can change; keep all knowledge about it in this crate.

pub mod client;
pub mod client_id;
pub mod error;
pub mod models;
pub mod rate_limit;
pub mod stream;

pub use client::{Client, Config, profile_url};
pub use error::{DownloadUnavailable, Error, Result};
pub use models::{Availability, Playlist, PlaylistLike, Track, TrackLike, User};
pub use rate_limit::RateLimit;
pub use stream::{StreamCodec, StreamInfo, StreamProtocol};

//! The ScDJ library: SQLite storage, the repository layer, and the command layer that
//! all changes go through (PLAN.md §3, Phase 1). Shared by the desktop app, the CLI,
//! and later the sync server.

pub mod command;
pub mod db;
pub mod dev;
pub mod error;
pub mod hlc;
pub mod ids;
pub mod import;
pub mod inbox;
pub mod jobs;
pub mod library;
pub mod model;
mod repo;
pub mod settings;

pub use command::{Command, Outcome};
pub use error::{Error, Result};
pub use jobs::{JobEvent, JobHandle, JobId, JobInfo, JobKind, JobSpec, JobStatus, Jobs};
pub use library::Library;
pub use model::{
    Change, FeedItemData, FeedSource, InboxEntry, LinkedAccount, ScLikeData, ScPlaylist,
    ScPlaylistData, ScTrackData, SessionAccount, Track,
};
pub use settings::{SettingKey, keys as setting_keys};

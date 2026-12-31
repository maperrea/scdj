//! The ScDJ library: SQLite storage, the repository layer, and the command layer that
//! all changes go through (PLAN.md §3, Phase 1). Shared by the desktop app, the CLI,
//! and later the sync server.

pub mod backup;
pub mod command;
mod crates;
pub mod db;
pub mod dev;
pub mod error;
pub mod export;
pub mod feed;
pub mod hlc;
pub mod ids;
pub mod import;
pub mod jobs;
pub mod library;
pub mod model;
pub mod music_key;
pub mod position;
mod repo;
pub mod settings;
mod tags;
mod track_fields;
pub mod view;

pub use command::{Command, CrateEntry, Outcome};
pub use error::{Error, Result};
pub use export::{ExportCounts, LibraryExport};
pub use jobs::{
    BatchItem, BatchStopped, BatchSummary, DownloadTurn, ItemError, ItemOk, JobEvent, JobHandle,
    JobId, JobInfo, JobKind, JobSpec, JobStatus, Jobs, Priority, RateLimitPause, count,
    run_download_batch, summary_text,
};
pub use library::{HEARD_MIN_MS, Library};
pub use model::{
    Change, Crate, CrateKind, DeviceKind, ExportSource, FeedEntry, FeedItemData, FeedSource,
    LibraryQuery, LinkedAccount, LocalFile, NewSavedExport, PlayStats, SavedExport, ScLikeData,
    ScPlaylistData, ScTrackData, SessionAccount, SortColumn, Tag, TagFilter, Track, TrackFileInfo,
    TrackScope, TrackSort, ValueFilter,
};
pub use settings::{SettingKey, keys as setting_keys};
pub use track_fields::TrackField;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("could not encode a command: {0}")]
    Json(#[from] serde_json::Error),

    #[error(
        "the library was created by a newer version of ScDJ (schema {found}, this version knows up to {known})"
    )]
    SchemaTooNew { found: i64, known: i64 },

    #[error("invalid command: {0}")]
    Invalid(String),

    #[error("backup failed: {0}")]
    Backup(String),

    #[error(
        "could not back up the library before upgrading its database, so it was left as it was: {0}"
    )]
    BackupBeforeMigration(String),

    #[error("export or import failed: {0}")]
    Export(String),

    #[error(transparent)]
    SoundCloud(#[from] scdj_soundcloud::Error),

    #[error(
        "this library belongs to the SoundCloud account {linked}; import {attempted} into a separate library (set SCDJ_LIBRARY to another file)"
    )]
    OtherAccount { linked: String, attempted: String },
}

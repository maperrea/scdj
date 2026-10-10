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
}

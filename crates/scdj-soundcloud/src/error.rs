use reqwest::StatusCode;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("request to {url} failed: {source}")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("SoundCloud returned HTTP {status} for {url}")]
    Status { url: String, status: StatusCode },

    #[error("could not parse the SoundCloud response from {url}: {source}")]
    Json {
        url: String,
        #[source]
        source: serde_json::Error,
    },

    #[error("no client_id found in SoundCloud's web app scripts (did the page layout change?)")]
    ClientIdNotFound,

    #[error("not a SoundCloud profile: {0}")]
    InvalidProfile(String),

    #[error("{url} is a {kind}, not a {expected}")]
    UnexpectedKind {
        url: String,
        kind: String,
        expected: &'static str,
    },

    #[error("track {track_id} has no playable stream{}", if *.encrypted_only { " (only DRM-protected streams, which aren't supported)" } else { "" })]
    NoPlayableStream { track_id: u64, encrypted_only: bool },

    #[error("this needs a SoundCloud session token (signed-in mode)")]
    NotSignedIn,

    #[error("invalid URL: {0}")]
    Url(#[from] url::ParseError),

    #[error("could not write raw response to {path}: {source}")]
    Dump {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

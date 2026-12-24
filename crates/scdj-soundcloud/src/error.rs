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

    /// Not `Status`: that one is the API's answer to the request itself.
    #[error("couldn't look up a client_id: soundcloud.com returned HTTP {status}")]
    ClientIdLookup { status: StatusCode },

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

    #[error(
        "SoundCloud's bot protection blocked the request ({url}). Wait a few minutes before trying \
         again; if it keeps happening, open soundcloud.com in your browser (it may ask for a captcha)"
    )]
    BotProtection { url: String },

    #[error("this needs your SoundCloud account; log in first")]
    NotSignedIn,

    #[error("track {track_id} can't be downloaded: {reason}")]
    NotDownloadable {
        track_id: u64,
        reason: DownloadUnavailable,
    },

    #[error("SoundCloud kept sending empty pages for {url}, so the list may be incomplete")]
    EndlessPages { url: String },

    #[error("invalid URL: {0}")]
    Url(#[from] url::ParseError),

    #[error("could not write raw response to {path}: {source}")]
    Dump {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

impl Error {
    /// SoundCloud couldn't be reached at all (offline, DNS, timeout), as opposed to
    /// SoundCloud answering with an error.
    pub fn is_network(&self) -> bool {
        matches!(self, Error::Http { .. })
    }

    /// SoundCloud rejected the login: there is no session, or it expired or was logged out.
    /// Only meaningful for requests that any valid session may make.
    pub fn is_auth(&self) -> bool {
        match self {
            Error::NotSignedIn => true,
            Error::Status { status, .. } => {
                matches!(*status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
            }
            _ => false,
        }
    }

    /// SoundCloud refuses requests for now: HTTP 429 or its bot protection.
    pub fn is_rate_limited(&self) -> bool {
        match self {
            Error::BotProtection { .. } => true,
            Error::Status { status, .. } | Error::ClientIdLookup { status } => {
                *status == StatusCode::TOO_MANY_REQUESTS
            }
            _ => false,
        }
    }
}

/// Why an original download isn't available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadUnavailable {
    /// The uploader hasn't enabled downloads.
    NotEnabled,
    /// The uploader's download limit is used up.
    LimitReached,
    /// SoundCloud refused (HTTP 403/404), e.g. not available for this account.
    Refused,
}

impl std::fmt::Display for DownloadUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotEnabled => "the uploader hasn't enabled downloads",
            Self::LimitReached => "the uploader's download limit is used up",
            Self::Refused => "SoundCloud refused the download for this account",
        })
    }
}

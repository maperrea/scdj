pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("download failed: {0}")]
    Http(reqwest::Error),

    #[error("HTTP {0} while downloading the stream")]
    Status(u16),

    #[error("could not renew the stream URL: {0}")]
    Refresh(String),

    #[error(transparent)]
    Playlist(#[from] scdj_soundcloud::hls::HlsError),

    #[error("the server cannot resume the download")]
    NoRange,

    #[error("could not decode the audio: {0}")]
    Decode(#[from] symphonia::core::errors::Error),

    #[error("the stream contains no playable audio track")]
    NoAudioTrack,

    #[error("audio output: {0}")]
    Output(String),

    #[error("cannot open the file: {0}")]
    File(std::io::Error),

    #[error("{0}")]
    Unsupported(String),

    #[error("playback was stopped")]
    Stopped,
}

impl From<reqwest::Error> for Error {
    /// Without the URL: it is a signed CDN URL or carries tokens.
    fn from(e: reqwest::Error) -> Self {
        Error::Http(e.without_url())
    }
}

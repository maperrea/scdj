//! What the artwork and waveform caches share: files from SoundCloud's CDN
//! (`*.sndcdn.com`) kept on disk, one per URL. Only HTTPS files on the CDN are fetched, so
//! a cache can't be used to fetch anything else.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tracing::warn;
use url::Url;

/// A download that takes longer is given up (a stalled connection must not hang a list or
/// the pre-warming).
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, thiserror::Error)]
pub enum CdnError {
    #[error("not a SoundCloud image or waveform: {0}")]
    NotOnCdn(String),
    #[error("could not download {url}: {source}")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("SoundCloud returned HTTP {status} for {url}")]
    Status { url: String, status: u16 },
    #[error("{0} is too large")]
    TooLarge(String),
    #[error("not a valid waveform: {0}")]
    Invalid(String),
}

impl CdnError {
    /// Trying again won't help: not a file for this cache, too large, invalid, or refused
    /// (4xx other than rate limiting, e.g. removed artwork).
    pub fn is_permanent(&self) -> bool {
        match self {
            Self::NotOnCdn(_) | Self::TooLarge(_) | Self::Invalid(_) => true,
            Self::Status { status, .. } => (400..500).contains(status) && *status != 429,
            Self::Http { .. } => false,
        }
    }
}

/// Files in `dir`, named after their URLs (see [`file_name`]).
#[derive(Debug, Clone)]
pub(crate) struct CdnCache {
    dir: PathBuf,
    http: reqwest::Client,
    /// Larger files are refused.
    max_bytes: usize,
}

impl CdnCache {
    pub(crate) fn new(dir: PathBuf, http: reqwest::Client, max_bytes: usize) -> Self {
        Self {
            dir,
            http,
            max_bytes,
        }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// The cached file, if there is one that can be read.
    pub(crate) async fn read(&self, name: &str) -> Option<Vec<u8>> {
        match tokio::fs::read(self.path(name)).await {
            Ok(bytes) => Some(bytes),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    warn!(error = %e, name, "could not read a cached file");
                }
                None
            }
        }
    }

    pub(crate) async fn download(&self, url: &str) -> Result<Vec<u8>, CdnError> {
        let http = |source: reqwest::Error| CdnError::Http {
            url: url.to_string(),
            source: source.without_url(),
        };
        let too_large = || CdnError::TooLarge(url.to_string());
        let mut response = self
            .http
            .get(url)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(http)?;
        // A redirect must stay on the CDN too.
        if !on_cdn(response.url()) {
            return Err(CdnError::NotOnCdn(response.url().to_string()));
        }
        let status = response.status();
        if !status.is_success() {
            return Err(CdnError::Status {
                url: url.to_string(),
                status: status.as_u16(),
            });
        }
        if response
            .content_length()
            .is_some_and(|n| n > self.max_bytes as u64)
        {
            return Err(too_large());
        }
        // Read in pieces, so a body without a length can't grow past the limit.
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(http)? {
            if bytes.len() + chunk.len() > self.max_bytes {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    /// Saves a downloaded file; a failure is only logged.
    pub(crate) async fn save(&self, name: &str, bytes: &[u8]) {
        if let Err(e) = self.try_save(name, bytes).await {
            warn!(error = %e, dir = %self.dir.display(), "could not save a file in the cache");
        }
    }

    /// Writes a temporary file and renames it, so a half-written file is never used (also
    /// when the same one is saved twice at once).
    async fn try_save(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        tokio::fs::create_dir_all(&self.dir).await?;
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let partial = self.path(&format!(".{name}.{pid}-{unique}.part"));
        tokio::fs::write(&partial, bytes).await?;
        let result = tokio::fs::rename(&partial, self.path(name)).await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&partial).await;
        }
        result
    }
}

/// An HTTPS URL on SoundCloud's CDN (in tests also the local mock server).
fn on_cdn(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    (url.scheme() == "https" && host.ends_with(".sndcdn.com"))
        || (cfg!(test) && host == "127.0.0.1")
}

/// The cache file's name for a CDN URL (its path segments joined with `_`), and the
/// extension, which must be one of `extensions`. `None` for anything else: other hosts,
/// unsafe path segments, other file types.
pub(crate) fn file_name(url: &str, extensions: &[&'static str]) -> Option<(String, &'static str)> {
    let parsed = Url::parse(url).ok()?;
    if !on_cdn(&parsed) {
        return None;
    }
    let segments: Vec<&str> = parsed.path_segments()?.collect();
    let safe = |s: &&str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if segments.is_empty() || !segments.iter().all(safe) {
        return None;
    }
    let name = segments.join("_");
    let ext = name.rsplit_once('.').map(|(_, ext)| ext)?;
    let ext = extensions.iter().copied().find(|e| *e == ext)?;
    Some((name, ext))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn names_files_after_their_urls() {
        let name = |url| file_name(url, &["jpg", "png"]);
        assert_eq!(
            name("https://i1.sndcdn.com/artworks-000123-abc-t67x67.jpg"),
            Some(("artworks-000123-abc-t67x67.jpg".into(), "jpg"))
        );
        assert_eq!(
            name("https://a1.sndcdn.com/images/default_avatar_large.png?1"),
            Some(("images_default_avatar_large.png".into(), "png"))
        );
        for url in [
            "http://i1.sndcdn.com/artworks-1-large.jpg",
            "https://example.com/artworks-1-large.jpg",
            "https://sndcdn.com.example.com/a.jpg",
            "https://i1.sndcdn.com/artworks-1-large",
            "https://i1.sndcdn.com/artworks-1-large.json",
            "https://i1.sndcdn.com/x/..%2F..%2Fetc.jpg",
            "https://i1.sndcdn.com/.hidden.jpg",
            "not a url",
        ] {
            assert_eq!(name(url), None, "{url}");
        }
    }

    #[tokio::test]
    async fn refuses_oversize_and_missing_files() {
        let server = MockServer::start().await;
        Mock::given(path("/big.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b' '; 11]))
            .mount(&server)
            .await;
        let cache = CdnCache::new("unused".into(), reqwest::Client::new(), 10);
        let big = cache.download(&format!("{}/big.json", server.uri())).await;
        let big = big.unwrap_err();
        assert!(matches!(big, CdnError::TooLarge(_)) && big.is_permanent());
        let missing = cache.download(&format!("{}/gone.json", server.uri())).await;
        let missing = missing.unwrap_err();
        assert!(matches!(missing, CdnError::Status { status: 404, .. }));
        assert!(missing.is_permanent(), "removed artwork isn't retried");
    }
}

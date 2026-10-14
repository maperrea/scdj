//! SoundCloud artwork and avatars kept on disk, so lists show them offline (PLAN.md
//! Phase 2). The images come from SoundCloud's image CDN (`*.sndcdn.com`, not the API,
//! so no `client_id` and no API rate limit); the file name in the URL
//! (`artworks-000123-abcdef-t67x67.jpg`) identifies the image and its size, so it is
//! the cache file's name too.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tracing::warn;
use url::Url;

/// The size the track lists show (67 px), and what pre-warming downloads.
pub const LIST_SIZE: &str = "t67x67";

/// Larger images are refused (artwork is a few KB to a few hundred KB).
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// A download that takes longer is given up (a stalled connection must not hang a list
/// or the pre-warming).
const TIMEOUT: Duration = Duration::from_secs(20);

/// The same artwork in another size: `-large` (100 px) → `-t67x67`, `-t500x500`, …
/// (the UI's `artwork()` in `packages/ui/src/format.ts` does the same). URLs in other
/// forms (e.g. default avatars) stay as they are.
pub fn sized(url: &str, size: &str) -> String {
    for ext in ["jpg", "png"] {
        if let Some(base) = url.strip_suffix(&format!("-large.{ext}")) {
            return format!("{base}-{size}.{ext}");
        }
    }
    url.to_string()
}

#[derive(Debug, thiserror::Error)]
pub enum ArtworkError {
    #[error("not a SoundCloud image: {0}")]
    NotArtwork(String),
    #[error("could not download {url}: {source}")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("SoundCloud returned HTTP {status} for {url}")]
    Status { url: String, status: u16 },
    #[error("{0} is too large for artwork")]
    TooLarge(String),
    #[error("could not use the artwork cache: {0}")]
    Io(#[from] io::Error),
}

impl ArtworkError {
    /// Trying again won't help: not a SoundCloud image, too large, or refused (4xx other
    /// than rate limiting, e.g. removed artwork).
    pub fn is_permanent(&self) -> bool {
        match self {
            Self::NotArtwork(_) | Self::TooLarge(_) => true,
            Self::Status { status, .. } => (400..500).contains(status) && *status != 429,
            Self::Http { .. } | Self::Io(_) => false,
        }
    }
}

/// An image, from the cache or just downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artwork {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

/// The artwork cache: one file per image URL in `dir`.
#[derive(Debug, Clone)]
pub struct ArtworkCache {
    dir: PathBuf,
    http: reqwest::Client,
}

impl ArtworkCache {
    pub fn new(dir: impl Into<PathBuf>, http: reqwest::Client) -> Self {
        Self {
            dir: dir.into(),
            http,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether the image is on disk already.
    pub fn is_cached(&self, url: &str) -> bool {
        file_name(url).is_ok_and(|(name, _)| self.dir.join(name).is_file())
    }

    /// The image from the cache, or downloaded (and saved) if it isn't there yet. A
    /// download that can't be saved is still returned (and the problem logged).
    pub async fn get(&self, url: &str) -> Result<Artwork, ArtworkError> {
        let (name, content_type) = file_name(url)?;
        let path = self.dir.join(&name);
        match tokio::fs::read(&path).await {
            Ok(bytes) => {
                return Ok(Artwork {
                    bytes,
                    content_type,
                });
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let bytes = self.download(url).await?;
        if let Err(e) = self.save(&name, &bytes).await {
            warn!(error = %e, dir = %self.dir.display(), "could not save artwork in the cache");
        }
        Ok(Artwork {
            bytes,
            content_type,
        })
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>, ArtworkError> {
        let http = |source: reqwest::Error| ArtworkError::Http {
            url: url.to_string(),
            source: source.without_url(),
        };
        let response = self
            .http
            .get(url)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(http)?;
        // A redirect must stay on the CDN too.
        if !on_cdn(response.url()) {
            return Err(ArtworkError::NotArtwork(response.url().to_string()));
        }
        let status = response.status();
        if !status.is_success() {
            return Err(ArtworkError::Status {
                url: url.to_string(),
                status: status.as_u16(),
            });
        }
        if response
            .content_length()
            .is_some_and(|n| n > MAX_BYTES as u64)
        {
            return Err(ArtworkError::TooLarge(url.to_string()));
        }
        let bytes = response.bytes().await.map_err(http)?;
        if bytes.len() > MAX_BYTES {
            return Err(ArtworkError::TooLarge(url.to_string()));
        }
        Ok(bytes.to_vec())
    }

    /// Writes a temporary file and renames it, so a half-written image is never used
    /// (also when the same image is saved twice at once).
    async fn save(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        tokio::fs::create_dir_all(&self.dir).await?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let partial = self.dir.join(format!(".{name}.{pid}-{unique}.part"));
        tokio::fs::write(&partial, bytes).await?;
        let result = tokio::fs::rename(&partial, self.dir.join(name)).await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&partial).await;
        }
        result
    }
}

/// The cache file's name for an image URL, and its content type. Only HTTPS images
/// on SoundCloud's CDN are accepted, so the cache can't be used to fetch anything else.
fn file_name(url: &str) -> Result<(String, &'static str), ArtworkError> {
    let not_artwork = || ArtworkError::NotArtwork(url.to_string());
    let parsed = Url::parse(url).map_err(|_| not_artwork())?;
    if !on_cdn(&parsed) {
        return Err(not_artwork());
    }
    let segments: Vec<&str> = parsed.path_segments().ok_or_else(not_artwork)?.collect();
    let safe = |s: &&str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if segments.is_empty() || !segments.iter().all(safe) {
        return Err(not_artwork());
    }
    let name = segments.join("_");
    let content_type = match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => return Err(not_artwork()),
    };
    Ok((name, content_type))
}

/// An HTTPS URL on SoundCloud's image CDN (in tests also the local mock server).
fn on_cdn(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    (url.scheme() == "https" && host.ends_with(".sndcdn.com"))
        || (cfg!(test) && host == "127.0.0.1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn resizes_soundcloud_artwork() {
        assert_eq!(
            sized(
                "https://i1.sndcdn.com/artworks-000123-abc-large.jpg",
                LIST_SIZE
            ),
            "https://i1.sndcdn.com/artworks-000123-abc-t67x67.jpg"
        );
        assert_eq!(
            sized("https://i1.sndcdn.com/avatars-9-x-large.png", "t500x500"),
            "https://i1.sndcdn.com/avatars-9-x-t500x500.png"
        );
        let default_avatar = "https://a1.sndcdn.com/images/default_avatar_large.png";
        assert_eq!(sized(default_avatar, LIST_SIZE), default_avatar);
    }

    #[test]
    fn names_cache_files_after_the_image() {
        assert_eq!(
            file_name("https://i1.sndcdn.com/artworks-000123-abc-t67x67.jpg").unwrap(),
            ("artworks-000123-abc-t67x67.jpg".to_string(), "image/jpeg")
        );
        assert_eq!(
            file_name("https://a1.sndcdn.com/images/default_avatar_large.png?1").unwrap(),
            ("images_default_avatar_large.png".to_string(), "image/png")
        );
    }

    #[test]
    fn accepts_only_images_on_soundcloud_cdn() {
        for url in [
            "http://i1.sndcdn.com/artworks-1-large.jpg",
            "https://example.com/artworks-1-large.jpg",
            "https://sndcdn.com.example.com/a.jpg",
            "https://i1.sndcdn.com/artworks-1-large",
            "https://i1.sndcdn.com/x/..%2F..%2Fetc.jpg",
            "https://i1.sndcdn.com/.hidden.jpg",
            "not a url",
        ] {
            assert!(file_name(url).is_err(), "{url}");
        }
    }

    #[tokio::test]
    async fn downloads_once_then_reads_from_disk() {
        let server = MockServer::start().await;
        Mock::given(path("/artworks-1-t67x67.jpg"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"jpeg".to_vec()))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let cache = ArtworkCache::new(dir.path().join("artwork"), reqwest::Client::new());

        // The CDN check is skipped by saving under the name a real URL would get.
        let real = "https://i1.sndcdn.com/artworks-1-t67x67.jpg";
        assert!(!cache.is_cached(real));
        let (name, _) = file_name(real).unwrap();
        let bytes = cache
            .download(&format!("{}/artworks-1-t67x67.jpg", server.uri()))
            .await
            .unwrap();
        cache.save(&name, &bytes).await.unwrap();

        assert!(cache.is_cached(real));
        let image = cache.get(real).await.unwrap();
        assert_eq!(image.bytes, b"jpeg");
        assert_eq!(image.content_type, "image/jpeg");
        // Only the finished file is left.
        assert_eq!(std::fs::read_dir(cache.dir()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn reports_missing_images() {
        let server = MockServer::start().await;
        let cache = ArtworkCache::new("unused", reqwest::Client::new());
        let missing = cache.download(&format!("{}/gone.jpg", server.uri())).await;
        let missing = missing.unwrap_err();
        assert!(matches!(missing, ArtworkError::Status { status: 404, .. }));
        assert!(missing.is_permanent(), "removed artwork isn't retried");
    }
}

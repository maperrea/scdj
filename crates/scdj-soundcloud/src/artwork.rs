//! SoundCloud artwork and avatars kept on disk, so lists show them offline (PLAN.md
//! Phase 2). The images come from SoundCloud's image CDN (`*.sndcdn.com`, not the API,
//! so no `client_id` and no API rate limit); the file name in the URL
//! (`artworks-000123-abcdef-t67x67.jpg`) identifies the image and its size, so it is
//! the cache file's name too.

use std::path::PathBuf;

use crate::cdn::{self, CdnCache, CdnError};

/// The size the track lists show (67 px), and what pre-warming downloads.
pub const LIST_SIZE: &str = "t67x67";
/// The size the detail panel shows (500 px).
pub const DETAIL_SIZE: &str = "t500x500";

/// Artwork is a few KB to a few hundred KB.
const MAX_BYTES: usize = 8 * 1024 * 1024;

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

/// An image, from the cache or just downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artwork {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

/// The artwork cache: one file per image URL.
#[derive(Debug, Clone)]
pub struct ArtworkCache(CdnCache);

impl ArtworkCache {
    pub fn new(dir: impl Into<PathBuf>, http: reqwest::Client) -> Self {
        Self(CdnCache::new(dir.into(), http, MAX_BYTES))
    }

    /// Where the image is on disk, if it is cached.
    pub fn cached_path(&self, url: &str) -> Option<PathBuf> {
        let (name, _) = file_name(url).ok()?;
        Some(self.0.path(&name)).filter(|path| path.is_file())
    }

    /// The image from the cache, or downloaded (and saved) if it isn't there yet.
    pub async fn get(&self, url: &str) -> Result<Artwork, CdnError> {
        let (name, content_type) = file_name(url)?;
        let bytes = match self.0.read(&name).await {
            Some(bytes) => bytes,
            None => {
                let bytes = self.0.download(url).await?;
                self.0.save(&name, &bytes).await;
                bytes
            }
        };
        Ok(Artwork {
            bytes,
            content_type,
        })
    }
}

/// The cache file's name for an image URL, and its content type.
fn file_name(url: &str) -> Result<(String, &'static str), CdnError> {
    let (name, ext) = cdn::file_name(url, &["jpg", "jpeg", "png", "gif", "webp"])
        .ok_or_else(|| CdnError::NotOnCdn(url.to_string()))?;
    let content_type = match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        _ => "image/webp",
    };
    Ok((name, content_type))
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
            sized("https://i1.sndcdn.com/avatars-9-x-large.png", DETAIL_SIZE),
            "https://i1.sndcdn.com/avatars-9-x-t500x500.png"
        );
        let default_avatar = "https://a1.sndcdn.com/images/default_avatar_large.png";
        assert_eq!(sized(default_avatar, LIST_SIZE), default_avatar);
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
        // The mock server is on 127.0.0.1, which the CDN check allows in tests.
        let url = format!("{}/artworks-1-t67x67.jpg", server.uri());
        assert_eq!(cache.cached_path(&url), None);
        let first = cache.get(&url).await.unwrap();
        assert_eq!(first.bytes, b"jpeg");
        assert_eq!(first.content_type, "image/jpeg");
        assert_eq!(cache.get(&url).await.unwrap(), first);
        let path = cache.cached_path(&url).unwrap();
        // Only the finished file is left.
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap();
        assert_eq!(files.count(), 1);
    }
}

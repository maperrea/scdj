//! SoundCloud's waveform data kept on disk, for the player bar. It comes from the image
//! CDN (`wave.sndcdn.com`, no `client_id`): a small JSON file
//! `{"width":1800,"height":140,"samples":[0..=height, …]}` named after the waveform
//! (`m7UOowoBElEz_m.json`). Older tracks list the same waveform as a `.png` image;
//! the `.json` next to it has the data.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Deserialize;
use tracing::warn;

use crate::cdn;

/// Larger files are refused (a waveform is about 8 KB).
const MAX_BYTES: usize = 1024 * 1024;
/// More samples than this is not a waveform (they have 1800).
const MAX_SAMPLES: usize = 20_000;
/// A download that takes longer is given up.
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, thiserror::Error)]
pub enum WaveformError {
    #[error("not a SoundCloud waveform: {0}")]
    NotWaveform(String),
    #[error("could not download the waveform: {0}")]
    Http(#[source] reqwest::Error),
    #[error("SoundCloud returned HTTP {0} for the waveform")]
    Status(u16),
    #[error("{0} is too large for a waveform")]
    TooLarge(String),
    #[error("not a valid waveform: {0}")]
    Invalid(String),
    #[error("could not use the waveform cache: {0}")]
    Io(#[from] io::Error),
}

impl WaveformError {
    /// Trying again won't help: not a waveform URL, too large, invalid, or refused (4xx
    /// other than rate limiting, e.g. a removed track).
    pub fn is_permanent(&self) -> bool {
        match self {
            Self::NotWaveform(_) | Self::TooLarge(_) | Self::Invalid(_) => true,
            Self::Status(status) => (400..500).contains(status) && *status != 429,
            Self::Http(_) | Self::Io(_) => false,
        }
    }
}

/// A track's waveform: peak heights from 0 (silence) to 255, one per sample of the
/// source (SoundCloud has 1800).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waveform {
    pub samples: Vec<u8>,
}

#[derive(Deserialize)]
struct RawWaveform {
    height: u32,
    samples: Vec<u32>,
}

/// Reads SoundCloud's waveform JSON, scaling the samples to 0..=255.
pub fn parse_waveform(body: &[u8]) -> Result<Waveform, WaveformError> {
    let invalid = |why: &str| WaveformError::Invalid(why.to_string());
    let raw: RawWaveform =
        serde_json::from_slice(body).map_err(|_| invalid("not the expected JSON"))?;
    if raw.height == 0 {
        return Err(invalid("height is 0"));
    }
    if raw.samples.is_empty() || raw.samples.len() > MAX_SAMPLES {
        return Err(invalid("unexpected number of samples"));
    }
    let samples = raw
        .samples
        .iter()
        .map(|&s| (u64::from(s) * 255 / u64::from(raw.height)).min(255) as u8)
        .collect();
    Ok(Waveform { samples })
}

/// The URL of the waveform's JSON data: `.png` URLs (older tracks) have it next to them.
fn json_url(url: &str) -> String {
    match url.strip_suffix(".png") {
        Some(base) => format!("{base}.json"),
        None => url.to_string(),
    }
}

/// The waveform cache: one JSON file per waveform in `dir`.
#[derive(Debug, Clone)]
pub struct WaveformCache {
    dir: PathBuf,
    http: reqwest::Client,
}

impl WaveformCache {
    pub fn new(dir: impl Into<PathBuf>, http: reqwest::Client) -> Self {
        Self {
            dir: dir.into(),
            http,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The waveform from the cache, or downloaded (and saved) if it isn't there yet. A
    /// download that can't be saved is still returned (and the problem logged).
    pub async fn get(&self, url: &str) -> Result<Waveform, WaveformError> {
        let url = json_url(url);
        let (name, _) = cdn::file_name(&url, &["json"])
            .ok_or_else(|| WaveformError::NotWaveform(url.clone()))?;
        let path = self.dir.join(&name);
        match tokio::fs::read(&path).await {
            Ok(body) => match parse_waveform(&body) {
                Ok(waveform) => return Ok(waveform),
                // A damaged file is downloaded again.
                Err(e) => warn!(error = %e, "ignoring a damaged waveform in the cache"),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            // Any other read error: just download again.
            Err(e) => warn!(error = %e, "could not read the waveform cache"),
        }
        let body = self.download(&url).await?;
        let waveform = parse_waveform(&body)?;
        if let Err(e) = self.save(&name, &body).await {
            warn!(error = %e, dir = %self.dir.display(), "could not save the waveform in the cache");
        }
        Ok(waveform)
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>, WaveformError> {
        let http = |source: reqwest::Error| WaveformError::Http(source.without_url());
        let mut response = self
            .http
            .get(url)
            .timeout(TIMEOUT)
            .send()
            .await
            .map_err(http)?;
        // A redirect must stay on the CDN too.
        if !cdn::on_cdn(response.url()) {
            return Err(WaveformError::NotWaveform(response.url().to_string()));
        }
        let status = response.status();
        if !status.is_success() {
            return Err(WaveformError::Status(status.as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|n| n > MAX_BYTES as u64)
        {
            return Err(WaveformError::TooLarge(url.to_string()));
        }
        // Read in pieces, so a body without a length can't grow past the limit.
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(http)? {
            if bytes.len() + chunk.len() > MAX_BYTES {
                return Err(WaveformError::TooLarge(url.to_string()));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    /// Writes a temporary file and renames it, so a half-written file is never used
    /// (also when the same waveform is saved twice at once).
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

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const BODY: &str = r#"{"width":4,"height":100,"samples":[0,50,100,250]}"#;

    #[test]
    fn scales_samples_to_a_byte() {
        let waveform = parse_waveform(BODY.as_bytes()).unwrap();
        // 250 is above the stated height: clamped.
        assert_eq!(waveform.samples, vec![0, 127, 255, 255]);
    }

    #[test]
    fn rejects_invalid_bodies() {
        for body in [
            "",
            "not json",
            r#"{"width":1,"height":0,"samples":[1]}"#,
            r#"{"width":1,"height":10,"samples":[]}"#,
            r#"{"width":1,"height":10,"samples":[-1]}"#,
            r#"{"width":1,"height":10}"#,
        ] {
            assert!(parse_waveform(body.as_bytes()).is_err(), "{body}");
        }
        let many = format!(
            r#"{{"height":10,"samples":[{}]}}"#,
            vec!["1"; MAX_SAMPLES + 1].join(",")
        );
        assert!(parse_waveform(many.as_bytes()).is_err());
    }

    #[test]
    fn png_urls_use_the_json_next_to_them() {
        assert_eq!(
            json_url("https://wave.sndcdn.com/abc_m.png"),
            "https://wave.sndcdn.com/abc_m.json"
        );
        assert_eq!(
            json_url("https://wave.sndcdn.com/abc_m.json"),
            "https://wave.sndcdn.com/abc_m.json"
        );
    }

    #[tokio::test]
    async fn accepts_only_json_on_soundcloud_cdn() {
        let cache = WaveformCache::new("unused", reqwest::Client::new());
        for url in [
            "http://wave.sndcdn.com/abc_m.json",
            "https://example.com/abc_m.json",
            "https://wave.sndcdn.com/abc_m.jpg",
            "https://wave.sndcdn.com/.hidden.json",
            "not a url",
        ] {
            let e = cache.get(url).await.unwrap_err();
            assert!(matches!(e, WaveformError::NotWaveform(_)), "{url}");
            assert!(e.is_permanent());
        }
    }

    #[tokio::test]
    async fn downloads_once_then_reads_from_disk() {
        let server = MockServer::start().await;
        Mock::given(path("/abc_m.json"))
            .respond_with(ResponseTemplate::new(200).set_body_string(BODY))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let cache = WaveformCache::new(dir.path().join("waveforms"), reqwest::Client::new());

        // The mock server is on 127.0.0.1, which the CDN check allows in tests; its
        // `.png` URL is rewritten to the JSON.
        let url = format!("{}/abc_m.png", server.uri());
        let first = cache.get(&url).await.unwrap();
        let second = cache.get(&url).await.unwrap();
        assert_eq!(first, second);
        assert_eq!(first.samples, vec![0, 127, 255, 255]);
        // Only the finished file is left.
        assert_eq!(std::fs::read_dir(cache.dir()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn refuses_oversize_bodies() {
        let server = MockServer::start().await;
        Mock::given(path("/big_m.json"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_BYTES + 1]))
            .mount(&server)
            .await;
        let cache = WaveformCache::new("unused", reqwest::Client::new());
        let e = cache
            .get(&format!("{}/big_m.json", server.uri()))
            .await
            .unwrap_err();
        assert!(matches!(e, WaveformError::TooLarge(_)));
        assert!(e.is_permanent());
    }

    #[tokio::test]
    async fn missing_waveforms_are_permanent() {
        let server = MockServer::start().await;
        let cache = WaveformCache::new("unused", reqwest::Client::new());
        let e = cache
            .get(&format!("{}/gone_m.json", server.uri()))
            .await
            .unwrap_err();
        assert!(matches!(e, WaveformError::Status(404)));
        assert!(e.is_permanent());
    }
}

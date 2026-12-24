//! SoundCloud's waveform data kept on disk, for the player bar. It comes from the image
//! CDN (`wave.sndcdn.com`, no `client_id`): a small JSON file
//! `{"width":1800,"height":140,"samples":[0..=height, …]}` named after the waveform
//! (`m7UOowoBElEz_m.json`). Older tracks list the same waveform as a `.png` image;
//! the `.json` next to it has the data.

use std::path::PathBuf;

use serde::Deserialize;
use tracing::warn;

use crate::cdn::{self, CdnCache, CdnError};

/// A waveform is about 8 KB.
const MAX_BYTES: usize = 1024 * 1024;
/// More samples than this is not a waveform (they have 1800).
const MAX_SAMPLES: usize = 20_000;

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
fn parse_waveform(body: &[u8]) -> Result<Waveform, CdnError> {
    let invalid = |why: &str| CdnError::Invalid(why.to_string());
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

/// The waveform cache: one JSON file per waveform.
#[derive(Debug, Clone)]
pub struct WaveformCache(CdnCache);

impl WaveformCache {
    pub fn new(dir: impl Into<PathBuf>, http: reqwest::Client) -> Self {
        Self(CdnCache::new(dir.into(), http, MAX_BYTES))
    }

    /// The waveform from the cache, or downloaded (and saved) if it isn't there yet.
    pub async fn get(&self, url: &str) -> Result<Waveform, CdnError> {
        let url = json_url(url);
        let (name, _) =
            cdn::file_name(&url, &["json"]).ok_or_else(|| CdnError::NotOnCdn(url.clone()))?;
        if let Some(body) = self.0.read(&name).await {
            match parse_waveform(&body) {
                Ok(waveform) => return Ok(waveform),
                Err(e) => warn!(error = %e, "downloading a damaged cached waveform again"),
            }
        }
        let body = self.0.download(&url).await?;
        let waveform = parse_waveform(&body)?;
        self.0.save(&name, &body).await;
        Ok(waveform)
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

    #[tokio::test]
    async fn downloads_once_and_replaces_damaged_files() {
        let server = MockServer::start().await;
        Mock::given(path("/abc_m.json"))
            .respond_with(ResponseTemplate::new(200).set_body_string(BODY))
            .expect(2)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let cache = WaveformCache::new(dir.path(), reqwest::Client::new());
        // The mock server is on 127.0.0.1, which the CDN check allows in tests; its
        // `.png` URL is rewritten to the JSON.
        let url = format!("{}/abc_m.png", server.uri());
        let first = cache.get(&url).await.unwrap();
        assert_eq!(first.samples, vec![0, 127, 255, 255]);
        assert_eq!(cache.get(&url).await.unwrap(), first);
        std::fs::write(dir.path().join("abc_m.json"), "{").unwrap();
        assert_eq!(cache.get(&url).await.unwrap(), first);
        assert_eq!(cache.get(&url).await.unwrap(), first);
    }
}

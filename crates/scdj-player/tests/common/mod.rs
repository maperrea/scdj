//! What the playback tests share: `fixtures/audio` (3 s of a 440 Hz sine tone, stereo,
//! 44.1 kHz) served by a local server, and a recording fake instead of an audio device.

// Every test binary compiles this module and uses only a part of it.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use scdj_player::{AudioFormat, AudioOutput, Error, OutputFactory, Playback, Result, StreamSource};
use scdj_soundcloud::{StreamCodec, StreamInfo, StreamProtocol};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub const RATE: f64 = 44_100.0;

pub fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(fixture_path(name)).unwrap()
}

/// Records what is written; a flush forgets it, like the real output's ring buffer.
#[derive(Clone, Default)]
pub struct Fake {
    pub samples: Arc<Mutex<Vec<f32>>>,
    pub opened: Arc<AtomicUsize>,
    pub flushes: Arc<AtomicUsize>,
    /// The next write fails as if the device was unplugged.
    pub lost: Arc<AtomicBool>,
}

struct FakeOutput {
    format: AudioFormat,
    fake: Fake,
}

impl AudioOutput for FakeOutput {
    fn source_format(&self) -> AudioFormat {
        self.format
    }
    fn device_rate(&self) -> u32 {
        self.format.sample_rate
    }
    fn write(&mut self, samples: &[f32], stop: &AtomicBool) -> Result<()> {
        if self.fake.lost.swap(false, Ordering::Relaxed) {
            return Err(Error::Output("the device is gone".into()));
        }
        self.fake.samples.lock().unwrap().extend_from_slice(samples);
        if stop.load(Ordering::Relaxed) {
            return Err(Error::Stopped);
        }
        Ok(())
    }
    fn flush(&mut self) {
        self.fake.samples.lock().unwrap().clear();
        self.fake.flushes.fetch_add(1, Ordering::Relaxed);
    }
    fn drain(&mut self, _: &AtomicBool) -> Result<()> {
        Ok(())
    }
}

impl Fake {
    pub fn output(&self) -> OutputFactory {
        let fake = self.clone();
        Arc::new(move |format, _, _| {
            fake.opened.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(FakeOutput {
                format,
                fake: fake.clone(),
            }))
        })
    }

    pub fn seconds(&self) -> f64 {
        self.samples.lock().unwrap().len() as f64 / 2.0 / RATE
    }

    /// Asserts that about `seconds` of the 440 Hz tone were written since the last flush.
    pub fn assert_tone(&self, seconds: f64, tolerance: f64) {
        let written = self.seconds();
        assert!(
            (written - seconds).abs() < tolerance,
            "{written} s, expected about {seconds} s"
        );
        // Zero crossings of the left channel, leaving out the near-silent noise of AAC
        // priming and padding.
        let samples = self.samples.lock().unwrap();
        let signs: Vec<bool> = samples
            .iter()
            .step_by(2)
            .filter(|s| s.abs() > 0.05)
            .map(|s| *s > 0.0)
            .collect();
        let crossings = signs.windows(2).filter(|w| w[0] != w[1]).count();
        let frequency = crossings as f64 / 2.0 / written;
        // The missing edges weigh more in short pieces.
        assert!((400.0..450.0).contains(&frequency), "{frequency} Hz");
    }
}

pub async fn finished(playback: &Playback) {
    let started = Instant::now();
    while !playback.is_finished() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "playback did not finish"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub fn hls_info(server: &MockServer, dir: &str) -> StreamInfo {
    StreamInfo {
        url: format!("{}/{dir}/playlist.m3u8", server.uri()),
        protocol: StreamProtocol::Hls,
        codec: StreamCodec::Aac,
        preset: "aac_160k".into(),
        bitrate: Some(160),
        snipped: false,
        expires_at: None,
    }
}

pub fn mp3_info(server: &MockServer) -> StreamInfo {
    StreamInfo {
        url: format!("{}/tone.mp3", server.uri()),
        protocol: StreamProtocol::Progressive,
        codec: StreamCodec::Mp3,
        preset: "mp3_0_1".into(),
        // The fixture's (the default guess would be 128 kbps).
        bitrate: Some(96),
        snipped: false,
        expires_at: None,
    }
}

pub fn source(info: StreamInfo) -> StreamSource {
    StreamSource {
        info,
        duration: None,
        refresh: None,
    }
}

/// How [`serve_hls`] answers for a file instead of right away with its content.
pub enum Answer {
    Status(u16),
    After(Duration),
}

/// Serves the HLS fixture (init + 4 segments) under `/{dir}/`, with other answers for
/// some of the files.
pub async fn serve_hls(server: &MockServer, dir: &str, special: &[(&str, Answer)]) {
    for name in [
        "playlist.m3u8",
        "init.mp4",
        "data000.m4s",
        "data001.m4s",
        "data002.m4s",
        "data003.m4s",
    ] {
        let content =
            ResponseTemplate::new(200).set_body_bytes(fixture(&format!("hls-aac/{name}")));
        let response = match special.iter().find(|(n, _)| *n == name) {
            Some((_, Answer::Status(status))) => ResponseTemplate::new(*status),
            Some((_, Answer::After(delay))) => content.set_delay(*delay),
            None => content,
        };
        Mock::given(method("GET"))
            .and(path(format!("/{dir}/{name}")))
            .respond_with(response)
            .mount(server)
            .await;
    }
}

/// The paths of all requests so far, sorted.
pub async fn requests(server: &MockServer) -> Vec<String> {
    let requests = server.received_requests().await.unwrap();
    let mut paths: Vec<_> = requests.iter().map(|r| r.url.path().to_string()).collect();
    paths.sort();
    paths
}

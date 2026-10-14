//! Seeking, the segment cache and stream URL renewal, against a local server serving
//! `fixtures/audio` (3 s sine tone), with a recording fake instead of an audio device.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use scdj_player::{
    AudioFormat, AudioOutput, Container, FreshStream, Playback, StreamKind, StreamRefresher,
    StreamSource, play_with,
};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const RATE: f64 = 44_100.0;

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name);
    std::fs::read(path).unwrap()
}

/// Records what is written; a flush forgets it, like the real output's ring buffer.
struct FakeOutput {
    format: AudioFormat,
    samples: Arc<Mutex<Vec<f32>>>,
    flushes: Arc<AtomicUsize>,
}

impl AudioOutput for FakeOutput {
    fn source_format(&self) -> AudioFormat {
        self.format
    }
    fn device_rate(&self) -> u32 {
        self.format.sample_rate
    }
    fn write(&mut self, samples: &[f32], stop: &std::sync::atomic::AtomicBool) -> bool {
        self.samples.lock().unwrap().extend_from_slice(samples);
        !stop.load(Ordering::Relaxed)
    }
    fn flush(&mut self) {
        self.samples.lock().unwrap().clear();
        self.flushes.fetch_add(1, Ordering::Relaxed);
    }
    fn drain(&mut self, _: &std::sync::atomic::AtomicBool) {}
}

struct Fake {
    samples: Arc<Mutex<Vec<f32>>>,
    flushes: Arc<AtomicUsize>,
}

impl Fake {
    fn frames(&self) -> usize {
        self.samples.lock().unwrap().len() / 2
    }
    fn peak(&self) -> f32 {
        let samples = self.samples.lock().unwrap();
        samples.iter().fold(0.0, |peak, s| s.abs().max(peak))
    }
}

fn start(source: StreamSource) -> (Playback, Fake) {
    let fake = Fake {
        samples: Arc::default(),
        flushes: Arc::default(),
    };
    let (samples, flushes) = (fake.samples.clone(), fake.flushes.clone());
    let playback = play_with(
        reqwest::Client::new(),
        source,
        Arc::new(move |format, _, _| {
            Ok(Box::new(FakeOutput {
                format,
                samples: samples.clone(),
                flushes: flushes.clone(),
            }) as Box<dyn AudioOutput>)
        }),
    )
    .unwrap();
    (playback, fake)
}

async fn finished(playback: &Playback) {
    let started = Instant::now();
    while !playback.is_finished() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "playback did not finish"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn url(server: &MockServer, path: &str) -> Url {
    Url::parse(&format!("{}{path}", server.uri())).unwrap()
}

/// Serves the HLS fixture under `/{dir}/`; `forbidden` answers 403, `slow` answers late.
async fn serve_hls(server: &MockServer, dir: &str, forbidden: &[&str], slow: &[(&str, u64)]) {
    for name in [
        "playlist.m3u8",
        "init.mp4",
        "data000.m4s",
        "data001.m4s",
        "data002.m4s",
        "data003.m4s",
    ] {
        let mut response = if forbidden.contains(&name) {
            ResponseTemplate::new(403)
        } else {
            ResponseTemplate::new(200).set_body_bytes(fixture(&format!("hls-aac/{name}")))
        };
        if let Some((_, secs)) = slow.iter().find(|(n, _)| *n == name) {
            response = response.set_delay(Duration::from_secs(*secs));
        }
        Mock::given(method("GET"))
            .and(path(format!("/{dir}/{name}")))
            .respond_with(response)
            .mount(server)
            .await;
    }
}

fn hls_source(url: Url) -> StreamSource {
    StreamSource::new(url, StreamKind::Hls, Container::Mp4)
}

async fn request_count(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

#[tokio::test(flavor = "multi_thread")]
async fn hls_seek_plays_from_the_target() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[], &[]).await;
    let (playback, fake) = start(hls_source(url(&server, "/a/playlist.m3u8")));
    finished(&playback).await;
    let whole = fake.frames();

    playback.seek(Duration::from_millis(1500)).unwrap();
    // The jump shows right away, before anything of the new run is heard.
    assert_eq!(playback.position(), Duration::from_millis(1500));
    finished(&playback).await;
    assert_eq!(fake.flushes.load(Ordering::Relaxed), 1);
    assert!(playback.error().is_none());
    let frames = fake.frames() as f64;
    let expected = (3.04 - 1.5) * RATE;
    assert!(
        (frames - expected).abs() < 2_500.0,
        "{frames} frames after the seek, expected about {expected} (whole track: {whole})"
    );
    assert!(fake.peak() > 0.05);
}

#[tokio::test(flavor = "multi_thread")]
async fn seeking_into_downloaded_segments_makes_no_request() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[], &[]).await;
    let (playback, fake) = start(hls_source(url(&server, "/a/playlist.m3u8")));
    finished(&playback).await;
    let requests = request_count(&server).await;
    assert_eq!(requests, 6); // playlist, init, 4 segments

    let started = Instant::now();
    playback.seek(Duration::from_millis(500)).unwrap();
    finished(&playback).await;
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(request_count(&server).await, requests);
    let expected = (3.04 - 0.5) * RATE;
    assert!((fake.frames() as f64 - expected).abs() < 2_500.0);

    // Seeking after the end works too, and a target past the end is clamped.
    playback.seek(Duration::from_secs(600)).unwrap();
    assert!(playback.position() < Duration::from_secs(4));
    finished(&playback).await;
    assert_eq!(request_count(&server).await, requests);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seek_does_not_wait_for_the_old_download() {
    let server = MockServer::start().await;
    // Segment 1 takes forever: the first run is stuck on it.
    serve_hls(&server, "a", &[], &[("data001.m4s", 30)]).await;
    let (playback, fake) = start(hls_source(url(&server, "/a/playlist.m3u8")));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!playback.is_finished());

    let started = Instant::now();
    playback.seek(Duration::from_millis(2500)).unwrap();
    finished(&playback).await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the seek waited for the old download"
    );
    let expected = (3.04 - 2.5) * RATE;
    assert!(
        (fake.frames() as f64 - expected).abs() < 2_500.0,
        "{} frames",
        fake.frames()
    );
}

/// Serves the MP3 like a real server: ranges get 206, the rest 200 (after `delay`).
struct Mp3Server {
    body: Vec<u8>,
    delay: Duration,
}

impl Respond for Mp3Server {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let range = request
            .headers
            .get("range")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("bytes="))
            .and_then(|v| v.strip_suffix('-'))
            .and_then(|v| v.parse::<usize>().ok());
        match range {
            Some(from) => ResponseTemplate::new(206)
                .insert_header(
                    "content-range",
                    format!("bytes {from}-{}/{}", self.body.len() - 1, self.body.len()),
                )
                .set_body_bytes(self.body[from..].to_vec()),
            None => ResponseTemplate::new(200)
                .set_body_bytes(self.body.clone())
                .set_delay(self.delay),
        }
    }
}

fn mp3_source(url: Url) -> StreamSource {
    let mut source = StreamSource::new(url, StreamKind::Progressive, Container::Mp3);
    // The fixture is about 96 kbps (the default guess would be 128 kbps).
    source.bitrate = Some(96_000);
    source
}

async fn serve_mp3(server: &MockServer, delay: Duration) {
    Mock::given(method("GET"))
        .and(path("/tone.mp3"))
        .respond_with(Mp3Server {
            body: fixture("tone.mp3"),
            delay,
        })
        .mount(server)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn progressive_seek_beyond_the_download_requests_a_range() {
    let server = MockServer::start().await;
    // The first response never arrives in time: nothing is downloaded yet.
    serve_mp3(&server, Duration::from_secs(30)).await;
    let (playback, fake) = start(mp3_source(url(&server, "/tone.mp3")));
    tokio::time::sleep(Duration::from_millis(200)).await;

    playback.seek(Duration::from_millis(1500)).unwrap();
    finished(&playback).await;
    assert!(playback.error().is_none(), "{:?}", playback.error());
    let requests = server.received_requests().await.unwrap();
    let ranges: Vec<_> = requests
        .iter()
        .filter_map(|r| r.headers.get("range"))
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    assert_eq!(ranges, ["bytes=18000-"]);
    let seconds = fake.frames() as f64 / RATE;
    assert!((1.2..1.8).contains(&seconds), "{seconds} s after the seek");
    assert!(fake.peak() > 0.05);
}

#[tokio::test(flavor = "multi_thread")]
async fn progressive_seek_within_the_download_makes_no_request() {
    let server = MockServer::start().await;
    serve_mp3(&server, Duration::ZERO).await;
    let (playback, fake) = start(mp3_source(url(&server, "/tone.mp3")));
    finished(&playback).await;
    let duration = playback.duration().unwrap();
    assert!((duration.as_secs_f64() - 3.06).abs() < 0.05, "{duration:?}");

    playback.seek(Duration::from_secs(1)).unwrap();
    finished(&playback).await;
    assert_eq!(request_count(&server).await, 1);
    assert!(playback.error().is_none());
    let seconds = fake.frames() as f64 / RATE;
    assert!((1.8..2.3).contains(&seconds), "{seconds} s after the seek");
    assert!(fake.peak() > 0.05);
}

/// A renewer that hands out the playlist under `/b/` and counts its calls.
fn renewer(server: &MockServer) -> (StreamRefresher, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let new_url = url(server, "/b/playlist.m3u8");
    let counter = calls.clone();
    let refresher = StreamRefresher::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
        let url = new_url.clone();
        async move {
            Ok(FreshStream {
                url,
                expires_at: None,
                kind: StreamKind::Hls,
                container: Container::Mp4,
            })
        }
    });
    (refresher, calls)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_url_is_renewed_once() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &["data002.m4s"], &[]).await;
    serve_hls(&server, "b", &[], &[]).await;
    let (refresher, calls) = renewer(&server);
    let mut source = hls_source(url(&server, "/a/playlist.m3u8"));
    source.refresh = Some(refresher);
    let (playback, fake) = start(source);
    finished(&playback).await;
    assert!(playback.error().is_none(), "{:?}", playback.error());
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let seconds = fake.frames() as f64 / RATE;
    assert!((2.9..3.2).contains(&seconds), "{seconds} s");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_renewed_url_fails_playback() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &["data002.m4s"], &[]).await;
    serve_hls(&server, "b", &["data002.m4s"], &[]).await;
    let (refresher, calls) = renewer(&server);
    let mut source = hls_source(url(&server, "/a/playlist.m3u8"));
    source.refresh = Some(refresher);
    let (playback, _fake) = start(source);
    finished(&playback).await;
    let error = playback.error().expect("playback fails");
    assert!(error.contains("403"), "{error}");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_time_in_the_past_renews_before_the_first_request() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &["playlist.m3u8"], &[]).await;
    serve_hls(&server, "b", &[], &[]).await;
    let (refresher, calls) = renewer(&server);
    let mut source = hls_source(url(&server, "/a/playlist.m3u8"));
    source.refresh = Some(refresher);
    source.expires_at = Some(std::time::SystemTime::now() - Duration::from_secs(60));
    let (playback, _fake) = start(source);
    finished(&playback).await;
    assert!(playback.error().is_none(), "{:?}", playback.error());
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|r| !r.url.path().starts_with("/a/")));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_known_duration_is_reported_and_clamps_seeks() {
    let server = MockServer::start().await;
    serve_mp3(&server, Duration::ZERO).await;
    let mut source = mp3_source(url(&server, "/tone.mp3"));
    source.duration = Some(Duration::from_millis(2_500));
    let (playback, _fake) = start(source);
    // Known from the start, and not replaced by the estimate from the size.
    assert_eq!(playback.duration(), Some(Duration::from_millis(2_500)));
    finished(&playback).await;
    assert_eq!(playback.duration(), Some(Duration::from_millis(2_500)));

    playback.seek(Duration::from_secs(60)).unwrap();
    assert!(playback.position() < Duration::from_millis(2_500));
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_seeks_end_at_the_latest_target() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[], &[]).await;
    let (playback, fake) = start(hls_source(url(&server, "/a/playlist.m3u8")));
    finished(&playback).await;
    let playback = Arc::new(playback);

    // Targets requested in order from different threads; whatever the order the
    // threads get the lock in, the last request must win.
    let early: Vec<_> = [200u64, 400, 600]
        .into_iter()
        .map(|ms| {
            let playback = playback.clone();
            std::thread::spawn(move || playback.seek(Duration::from_millis(ms)).unwrap())
        })
        .collect();
    for thread in early {
        thread.join().unwrap();
    }
    playback.seek(Duration::from_millis(2_000)).unwrap();
    assert_eq!(playback.position(), Duration::from_millis(2_000));
    finished(&playback).await;
    let expected = (3.04 - 2.0) * RATE;
    assert!(
        (fake.frames() as f64 - expected).abs() < 2_500.0,
        "{} frames",
        fake.frames()
    );
    assert!(playback.error().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seek_on_a_stopped_playback_does_nothing() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[], &[]).await;
    let (playback, fake) = start(hls_source(url(&server, "/a/playlist.m3u8")));
    finished(&playback).await;
    let flushes = fake.flushes.load(Ordering::Relaxed);
    let requests = request_count(&server).await;

    playback.stop();
    playback.seek(Duration::from_millis(500)).unwrap();
    assert_eq!(fake.flushes.load(Ordering::Relaxed), flushes);
    assert_eq!(request_count(&server).await, requests);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_of_another_kind_fails_playback_clearly() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &["data002.m4s"], &[]).await;
    let new_url = url(&server, "/b/tone.mp3");
    let refresher = StreamRefresher::new(move || {
        let url = new_url.clone();
        async move {
            Ok(FreshStream {
                url,
                expires_at: None,
                kind: StreamKind::Progressive,
                container: Container::Mp3,
            })
        }
    });
    let mut source = hls_source(url(&server, "/a/playlist.m3u8"));
    source.refresh = Some(refresher);
    let (playback, _fake) = start(source);
    finished(&playback).await;
    let error = playback.error().expect("playback fails");
    assert!(error.contains("different kind"), "{error}");
}

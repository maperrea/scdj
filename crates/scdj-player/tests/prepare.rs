//! Preparing a track (prefetch) without playing it, against a local server serving
//! `fixtures/audio` (HLS: init + 4 segments), with a fake output instead of a device.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use scdj_player::{
    AudioFormat, AudioOutput, Container, OutputFactory, StreamKind, StreamSource,
    play_prepared_with, prepare,
};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name);
    std::fs::read(path).unwrap()
}

struct FakeOutput {
    format: AudioFormat,
    frames: Arc<AtomicUsize>,
}

impl AudioOutput for FakeOutput {
    fn source_format(&self) -> AudioFormat {
        self.format
    }
    fn device_rate(&self) -> u32 {
        self.format.sample_rate
    }
    fn write(&mut self, samples: &[f32], stop: &std::sync::atomic::AtomicBool) -> bool {
        self.frames.fetch_add(samples.len() / 2, Ordering::Relaxed);
        !stop.load(Ordering::Relaxed)
    }
    fn flush(&mut self) {}
    fn drain(&mut self, _: &std::sync::atomic::AtomicBool) {}
}

/// A factory that counts how often the output is opened, and the frames written.
fn factory() -> (OutputFactory, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let opened = Arc::new(AtomicUsize::new(0));
    let frames = Arc::new(AtomicUsize::new(0));
    let (o, f) = (opened.clone(), frames.clone());
    let factory: OutputFactory = Arc::new(move |format, _, _| {
        o.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeOutput {
            format,
            frames: f.clone(),
        }) as Box<dyn AudioOutput>)
    });
    (factory, opened, frames)
}

async fn serve_hls(server: &MockServer, delay: Option<Duration>) {
    serve_hls_slow(server, delay, &[]).await;
}

/// `delay` applies to every file, `slow` adds a longer one for some.
async fn serve_hls_slow(server: &MockServer, delay: Option<Duration>, slow: &[(&str, Duration)]) {
    for name in [
        "playlist.m3u8",
        "init.mp4",
        "data000.m4s",
        "data001.m4s",
        "data002.m4s",
        "data003.m4s",
    ] {
        let mut response =
            ResponseTemplate::new(200).set_body_bytes(fixture(&format!("hls-aac/{name}")));
        if let Some(delay) = delay {
            response = response.set_delay(delay);
        }
        if let Some((_, slow)) = slow.iter().find(|(n, _)| *n == name) {
            response = response.set_delay(*slow);
        }
        Mock::given(method("GET"))
            .and(path(format!("/a/{name}")))
            .respond_with(response)
            .mount(server)
            .await;
    }
}

fn source(server: &MockServer, file: &str, kind: StreamKind, container: Container) -> StreamSource {
    StreamSource::new(
        Url::parse(&format!("{}/a/{file}", server.uri())).unwrap(),
        kind,
        container,
    )
}

fn hls(server: &MockServer) -> StreamSource {
    source(server, "playlist.m3u8", StreamKind::Hls, Container::Mp4)
}

async fn paths(server: &MockServer) -> Vec<String> {
    let mut paths: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_string())
        .collect();
    paths.sort();
    paths
}

/// Waits until the server has seen `count` requests.
async fn wait_for_requests(server: &MockServer, count: usize) {
    let started = Instant::now();
    while server.received_requests().await.unwrap().len() < count {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "too few requests"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn prepare_fetches_the_start_and_nothing_more() {
    let server = MockServer::start().await;
    serve_hls(&server, None).await;
    let prepared = prepare(reqwest::Client::new(), hls(&server)).unwrap();
    wait_for_requests(&server, 4).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        paths(&server).await,
        [
            "/a/data000.m4s",
            "/a/data001.m4s",
            "/a/init.mp4",
            "/a/playlist.m3u8"
        ]
    );
    drop(prepared);
}

#[tokio::test(flavor = "multi_thread")]
async fn playing_a_prepared_track_reuses_what_it_fetched() {
    let server = MockServer::start().await;
    serve_hls(&server, None).await;
    let prepared = prepare(reqwest::Client::new(), hls(&server)).unwrap();
    wait_for_requests(&server, 4).await;
    let (open, opened, frames) = factory();
    assert_eq!(opened.load(Ordering::Relaxed), 0, "prepare opens no output");
    let playback = play_prepared_with(prepared, open).unwrap();
    let started = Instant::now();
    while !playback.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(playback.error(), None);
    assert_eq!(opened.load(Ordering::Relaxed), 1);
    assert!(frames.load(Ordering::Relaxed) > 44_100 * 2);
    // Every file exactly once.
    assert_eq!(paths(&server).await.len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn playing_during_the_prefetch_does_not_fetch_twice() {
    let server = MockServer::start().await;
    serve_hls(&server, Some(Duration::from_millis(150))).await;
    let prepared = prepare(reqwest::Client::new(), hls(&server)).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (open, _, _) = factory();
    let playback = play_prepared_with(prepared, open).unwrap();
    let started = Instant::now();
    while !playback.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(playback.error(), None);
    assert_eq!(paths(&server).await.len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_a_prepared_track_stops_its_downloads() {
    let server = MockServer::start().await;
    serve_hls(&server, Some(Duration::from_millis(200))).await;
    let prepared = prepare(reqwest::Client::new(), hls(&server)).unwrap();
    wait_for_requests(&server, 1).await;
    drop(prepared);
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        paths(&server).await.len(),
        1,
        "only the playlist was asked for"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn preparing_a_progressive_stream_downloads_nothing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(fixture("tone.mp3")))
        .mount(&server)
        .await;
    let prepared = prepare(
        reqwest::Client::new(),
        source(&server, "tone.mp3", StreamKind::Progressive, Container::Mp3),
    )
    .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(paths(&server).await.is_empty());
    drop(prepared);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seek_does_not_wait_for_a_stalled_prefetch() {
    let server = MockServer::start().await;
    let stall = Duration::from_secs(30);
    serve_hls_slow(
        &server,
        None,
        &[("data000.m4s", stall), ("data001.m4s", stall)],
    )
    .await;
    let prepared = prepare(reqwest::Client::new(), hls(&server)).unwrap();
    let (open, _, frames) = factory();
    let playback = play_prepared_with(prepared, open).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    playback.seek(Duration::from_millis(2500)).unwrap();
    let started = Instant::now();
    while frames.load(Ordering::Relaxed) == 0 {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the seek waited for the prefetch"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

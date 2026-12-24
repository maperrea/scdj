//! Preparing a track (prefetch) without playing it.

mod common;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::{Answer, Fake, finished, hls_info, mp3_info, requests, serve_hls, source};
use scdj_player::{Prepared, prepare};
use scdj_soundcloud::StreamInfo;
use wiremock::MockServer;

fn start(info: StreamInfo) -> (Prepared, Fake) {
    let fake = Fake::default();
    let prepared = prepare(reqwest::Client::new(), source(info), fake.output()).unwrap();
    (prepared, fake)
}

/// Waits until the server has seen `count` requests.
async fn wait_for_requests(server: &MockServer, count: usize) {
    let started = Instant::now();
    while requests(server).await.len() < count {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "too few requests"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prepared_track_has_its_start_and_plays_without_fetching_it_again() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[]).await;
    let (prepared, fake) = start(hls_info(&server, "a"));
    wait_for_requests(&server, 4).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        requests(&server).await,
        [
            "/a/data000.m4s",
            "/a/data001.m4s",
            "/a/init.mp4",
            "/a/playlist.m3u8"
        ]
    );
    assert_eq!(fake.opened.load(Ordering::Relaxed), 0);

    let playback = prepared.play().unwrap();
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    assert_eq!(fake.opened.load(Ordering::Relaxed), 1);
    fake.assert_tone(3.04, 0.1);
    // Every file exactly once.
    assert_eq!(requests(&server).await.len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn playing_during_the_prefetch_does_not_fetch_twice() {
    let server = MockServer::start().await;
    let slow = Answer::After(Duration::from_millis(300));
    serve_hls(&server, "a", &[("data000.m4s", slow)]).await;
    let (prepared, _fake) = start(hls_info(&server, "a"));
    wait_for_requests(&server, 3).await;
    let playback = prepared.play().unwrap();
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    assert_eq!(requests(&server).await.len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_a_prepared_track_stops_its_downloads() {
    let server = MockServer::start().await;
    let slow = Answer::After(Duration::from_millis(200));
    serve_hls(&server, "a", &[("playlist.m3u8", slow)]).await;
    let (prepared, _fake) = start(hls_info(&server, "a"));
    wait_for_requests(&server, 1).await;
    drop(prepared);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(requests(&server).await, ["/a/playlist.m3u8"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn preparing_a_progressive_stream_downloads_nothing() {
    let server = MockServer::start().await;
    let (_prepared, _fake) = start(mp3_info(&server));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(requests(&server).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seek_does_not_wait_for_a_stalled_prefetch() {
    let server = MockServer::start().await;
    let stall = || Answer::After(Duration::from_secs(30));
    serve_hls(
        &server,
        "a",
        &[("data000.m4s", stall()), ("data001.m4s", stall())],
    )
    .await;
    let (prepared, fake) = start(hls_info(&server, "a"));
    let playback = prepared.play().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    playback.seek(Duration::from_millis(2500)).unwrap();
    finished(&playback).await;
    fake.assert_tone(0.54, 0.06);
}

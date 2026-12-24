//! Playing and seeking in streams, the segment cache and stream URL renewal.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::{Answer, Fake, finished, fixture, hls_info, mp3_info, requests, serve_hls, source};
use scdj_player::{Playback, StreamRefresher, StreamSource, play};
use scdj_soundcloud::StreamInfo;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// Length of the HLS fixture in seconds.
const LENGTH: f64 = 3.04;
/// The accepted difference between expected and played seconds.
const TOLERANCE: f64 = 0.06;

fn start(source: StreamSource) -> (Playback, Fake) {
    let fake = Fake::default();
    let playback = play(reqwest::Client::new(), source, fake.output()).unwrap();
    (playback, fake)
}

#[tokio::test(flavor = "multi_thread")]
async fn hls_plays_to_the_end_and_from_a_seek_target() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[]).await;
    let (playback, fake) = start(source(hls_info(&server, "a")));
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    fake.assert_tone(LENGTH, TOLERANCE);

    playback.seek(Duration::from_millis(1500)).unwrap();
    // The jump shows right away, before anything of the new run is heard.
    assert_eq!(playback.position(), Duration::from_millis(1500));
    finished(&playback).await;
    assert_eq!(fake.flushes.load(Ordering::Relaxed), 1);
    assert_eq!(playback.error(), None);
    fake.assert_tone(LENGTH - 1.5, TOLERANCE);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_segment_ends_playback_with_an_error() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[("data001.m4s", Answer::Status(404))]).await;
    let (playback, _fake) = start(source(hls_info(&server, "a")));
    finished(&playback).await;
    let error = playback.error().expect("playback fails");
    assert!(error.contains("404"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_playlist_is_refused() {
    let server = MockServer::start().await;
    let playlist = "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://key\"\n\
                    #EXTINF:1.0,\ndata000.m4s\n#EXT-X-ENDLIST\n";
    Mock::given(method("GET"))
        .and(path("/a/playlist.m3u8"))
        .respond_with(ResponseTemplate::new(200).set_body_string(playlist))
        .mount(&server)
        .await;
    let (playback, _fake) = start(source(hls_info(&server, "a")));
    finished(&playback).await;
    let error = playback.error().expect("playback fails");
    assert!(error.contains("encrypted"), "{error}");
    assert_eq!(requests(&server).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn seeking_into_downloaded_segments_makes_no_request() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[]).await;
    let (playback, fake) = start(source(hls_info(&server, "a")));
    finished(&playback).await;
    assert_eq!(requests(&server).await.len(), 6); // playlist, init, 4 segments

    playback.seek(Duration::from_millis(500)).unwrap();
    finished(&playback).await;
    fake.assert_tone(LENGTH - 0.5, TOLERANCE);

    // Seeking after the end works too, and a target past the end is clamped.
    playback.seek(Duration::from_secs(600)).unwrap();
    assert!(playback.position() < Duration::from_secs(4));
    finished(&playback).await;
    assert_eq!(requests(&server).await.len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seek_does_not_wait_for_the_old_download() {
    let server = MockServer::start().await;
    // Segment 1 takes forever: the first run is stuck on it.
    let stall = Answer::After(Duration::from_secs(30));
    serve_hls(&server, "a", &[("data001.m4s", stall)]).await;
    let (playback, fake) = start(source(hls_info(&server, "a")));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!playback.is_finished());

    let started = Instant::now();
    playback.seek(Duration::from_millis(2500)).unwrap();
    finished(&playback).await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the seek waited for the old download"
    );
    fake.assert_tone(LENGTH - 2.5, TOLERANCE);
}

/// Serves the MP3 like a real server: ranges get 206, the rest 200 (after `delay`).
struct Mp3Server {
    body: Vec<u8>,
    delay: Duration,
}

impl Respond for Mp3Server {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        match range_start(request) {
            Some(from) => {
                ResponseTemplate::new(206).set_body_bytes(self.body[from as usize..].to_vec())
            }
            None => ResponseTemplate::new(200)
                .set_body_bytes(self.body.clone())
                .set_delay(self.delay),
        }
    }
}

fn range_start(request: &Request) -> Option<u64> {
    let range = request.headers.get("range")?.to_str().ok()?;
    range
        .strip_prefix("bytes=")?
        .strip_suffix('-')?
        .parse()
        .ok()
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
    let (playback, fake) = start(source(mp3_info(&server)));
    tokio::time::sleep(Duration::from_millis(200)).await;

    playback.seek(Duration::from_millis(1500)).unwrap();
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    let received = server.received_requests().await.unwrap();
    let ranges: Vec<_> = received.iter().filter_map(range_start).collect();
    assert_eq!(ranges, [18_000]);
    fake.assert_tone(1.5, 0.3);
}

#[tokio::test(flavor = "multi_thread")]
async fn progressive_seek_within_the_download_makes_no_request() {
    let server = MockServer::start().await;
    serve_mp3(&server, Duration::ZERO).await;
    let (playback, fake) = start(source(mp3_info(&server)));
    finished(&playback).await;
    let duration = playback.duration().unwrap();
    assert!((duration.as_secs_f64() - 3.06).abs() < 0.05, "{duration:?}");

    playback.seek(Duration::from_secs(1)).unwrap();
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    fake.assert_tone(2.05, 0.25);

    // At the very end too little is left for the decoder to recognize the format.
    playback.seek(duration).unwrap();
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    assert_eq!(requests(&server).await.len(), 1);
}

/// `source` with a renewer that hands out `fresh`, and how often it was called.
fn renewed_with(info: StreamInfo, fresh: StreamInfo) -> (StreamSource, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let refresh = StreamRefresher::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
        std::future::ready(Ok(fresh.clone()))
    });
    let mut source = source(info);
    source.refresh = Some(refresh);
    (source, calls)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_url_is_renewed_once() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[("data002.m4s", Answer::Status(403))]).await;
    serve_hls(&server, "b", &[]).await;
    let (source, calls) = renewed_with(hls_info(&server, "a"), hls_info(&server, "b"));
    let (playback, fake) = start(source);
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    fake.assert_tone(LENGTH, TOLERANCE);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_renewed_url_fails_playback() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[("data002.m4s", Answer::Status(403))]).await;
    serve_hls(&server, "b", &[("data002.m4s", Answer::Status(403))]).await;
    let (source, calls) = renewed_with(hls_info(&server, "a"), hls_info(&server, "b"));
    let (playback, _fake) = start(source);
    finished(&playback).await;
    let error = playback.error().expect("playback fails");
    assert!(error.contains("403"), "{error}");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_time_in_the_past_renews_before_the_first_request() {
    let server = MockServer::start().await;
    serve_hls(&server, "b", &[]).await;
    let mut expired = hls_info(&server, "a");
    expired.expires_at = Some(1);
    let (source, calls) = renewed_with(expired, hls_info(&server, "b"));
    let (playback, _fake) = start(source);
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(requests(&server).await.iter().all(|p| p.starts_with("/b/")));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_known_duration_is_reported_and_clamps_seeks() {
    let server = MockServer::start().await;
    serve_mp3(&server, Duration::ZERO).await;
    let mut source = source(mp3_info(&server));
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
    serve_hls(&server, "a", &[]).await;
    let (playback, fake) = start(source(hls_info(&server, "a")));
    finished(&playback).await;

    // Whatever the order the threads get the lock in, the last request must win.
    std::thread::scope(|scope| {
        for ms in [200, 400, 600] {
            let playback = &playback;
            scope.spawn(move || playback.seek(Duration::from_millis(ms)).unwrap());
        }
    });
    playback.seek(Duration::from_millis(2_000)).unwrap();
    assert_eq!(playback.position(), Duration::from_millis(2_000));
    finished(&playback).await;
    fake.assert_tone(LENGTH - 2.0, TOLERANCE);
    assert_eq!(playback.error(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stopped_playback_is_finished_and_ignores_seeks() {
    let server = MockServer::start().await;
    let stall = Answer::After(Duration::from_secs(30));
    serve_hls(&server, "a", &[("data001.m4s", stall)]).await;
    let (playback, fake) = start(source(hls_info(&server, "a")));
    tokio::time::sleep(Duration::from_millis(200)).await;
    playback.stop();
    assert!(playback.is_finished());

    let before = requests(&server).await;
    playback.seek(Duration::from_millis(500)).unwrap();
    assert_eq!(fake.flushes.load(Ordering::Relaxed), 0);
    assert_eq!(requests(&server).await, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_audio_device_is_reported_and_reopened_by_a_seek() {
    let server = MockServer::start().await;
    serve_hls(&server, "a", &[]).await;
    let fake = Fake::default();
    fake.lost.store(true, Ordering::Relaxed);
    let info = source(hls_info(&server, "a"));
    let playback = play(reqwest::Client::new(), info, fake.output()).unwrap();
    finished(&playback).await;
    let error = playback.error().expect("playback fails");
    assert!(error.contains("the device is gone"), "{error}");

    playback.seek(Duration::ZERO).unwrap();
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    assert_eq!(fake.opened.load(Ordering::Relaxed), 2);
    fake.assert_tone(LENGTH, TOLERANCE);
}

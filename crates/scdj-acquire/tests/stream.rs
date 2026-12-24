//! SoundCloudStreamProvider and ProviderChain against a mock SoundCloud API and CDN.

mod common;

use std::path::Path;
use std::time::Duration;

use common::{
    client, fetch, files, fixture, mount, mount_client_id, mount_download_link, mount_once, track,
};
use scdj_acquire::remux::is_fragmented;
use scdj_acquire::{
    AudioFileFormat, AudioProvider, Availability, Error, FetchedAudio, ProviderChain,
    SoundCloudStreamProvider,
};
use scdj_soundcloud::ScTrack;
use serde_json::{Value, json};
use wiremock::{MockServer, ResponseTemplate};

const AAC: &str = "audio/mp4; codecs=\"mp4a.40.2\"";

fn stream_provider(server: &MockServer) -> SoundCloudStreamProvider {
    SoundCloudStreamProvider::new(client(server, true), reqwest::Client::new())
        .with_retry_delay(Duration::from_millis(1))
}

fn transcoding(server: &MockServer, name: &str, protocol: &str, mime: &str, preset: &str) -> Value {
    json!({
        "url": format!("{}/media/{name}", server.uri()),
        "preset": preset, "quality": "sq",
        "format": { "protocol": protocol, "mime_type": mime }
    })
}

/// The API resolves the transcoding `name` to the file at `target`.
async fn mount_resolve(server: &MockServer, name: &str, target: &str) {
    let url = json!({ "url": format!("{}{target}", server.uri()) });
    let response = ResponseTemplate::new(200).set_body_json(url);
    mount(server, &format!("/media/{name}"), response).await;
}

async fn mount_file(server: &MockServer, at: &str, body: Vec<u8>) {
    mount(server, at, ResponseTemplate::new(200).set_body_bytes(body)).await;
}

/// The AAC HLS fixture served under `/hls/`.
async fn mount_hls(server: &MockServer) {
    mount_resolve(server, "hls", "/hls/playlist.m3u8").await;
    for file in [
        "playlist.m3u8",
        "init.mp4",
        "data000.m4s",
        "data001.m4s",
        "data002.m4s",
        "data003.m4s",
    ] {
        let body = fixture(&format!("hls-aac/{file}"));
        mount_file(server, &format!("/hls/{file}"), body).await;
    }
}

fn hls_track(server: &MockServer) -> ScTrack {
    let hls = transcoding(server, "hls", "hls", AAC, "aac_160k");
    track(json!({ "media": { "transcodings": [hls] } }))
}

/// [`hls_track`] with downloads enabled.
fn downloadable_hls_track(server: &MockServer) -> ScTrack {
    let hls = transcoding(server, "hls", "hls", AAC, "aac_160k");
    track(json!({
        "downloadable": true, "has_downloads_left": true,
        "media": { "transcodings": [hls] }
    }))
}

#[tokio::test]
async fn hls_aac_becomes_a_plain_m4a() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let provider = stream_provider(&server);
    let t = hls_track(&server);
    assert_eq!(provider.availability(&t), Availability::Available);

    let last = std::sync::atomic::AtomicU64::new(0);
    let progress =
        |done: u64, _: Option<u64>| last.store(done, std::sync::atomic::Ordering::Relaxed);
    let fetched = provider.fetch(&t, dir.path(), &progress).await.unwrap();

    assert_eq!(fetched.path, dir.path().join("Artist - Tune _ Edit.m4a"));
    assert_eq!(fetched.format, AudioFileFormat::M4a);
    assert_eq!(fetched.provider, "soundcloud-stream");
    assert_eq!(fetched.lossless, Some(false));
    assert_eq!(fetched.bitrate_kbps, Some(160));
    assert_eq!(fetched.codec, Some("AAC"));
    let data = std::fs::read(&fetched.path).unwrap();
    assert_eq!(fetched.size, data.len() as u64);
    assert_eq!(
        fetched.content_hash,
        blake3::hash(&data).to_hex().to_string()
    );
    assert!(!is_fragmented(&data));
    assert_eq!(&data[4..8], b"ftyp");
    assert!(last.load(std::sync::atomic::Ordering::Relaxed) > 30_000);
    assert_eq!(files(dir.path()), 1);

    // Saving again keeps the first file.
    let again = provider.fetch(&t, dir.path(), &|_, _| {}).await.unwrap();
    assert_eq!(again.path, dir.path().join("Artist - Tune _ Edit (2).m4a"));
}

#[tokio::test]
async fn progressive_mp3_is_saved_as_is() {
    let server = MockServer::start().await;
    let mp3 = fixture("tone.mp3");
    mount_resolve(&server, "mp3", "/files/tone").await;
    mount_once(&server, "/files/tone", ResponseTemplate::new(503)).await;
    mount_file(&server, "/files/tone", mp3.clone()).await;
    let transcoding = transcoding(&server, "mp3", "progressive", "audio/mpeg", "mp3_0_1");
    let t = track(json!({ "media": { "transcodings": [transcoding] } }));
    let dir = tempfile::tempdir().unwrap();
    let last = std::sync::Mutex::new((0, None));
    let progress = |done: u64, total: Option<u64>| *last.lock().unwrap() = (done, total);
    let fetched = stream_provider(&server)
        .fetch(&t, dir.path(), &progress)
        .await
        .unwrap();
    assert_eq!(fetched.path, dir.path().join("Artist - Tune _ Edit.mp3"));
    assert_eq!(fetched.format, AudioFileFormat::Mp3);
    assert_eq!(fetched.lossless, Some(false));
    assert_eq!(fetched.codec, Some("MP3"));
    assert_eq!(std::fs::read(&fetched.path).unwrap(), mp3);
    let size = mp3.len() as u64;
    assert_eq!(*last.lock().unwrap(), (size, Some(size)));
    assert_eq!(files(dir.path()), 1);
}

#[tokio::test]
async fn drm_preview_and_blocked_are_unavailable() {
    let server = MockServer::start().await;
    let provider = stream_provider(&server);
    let dir = tempfile::tempdir().unwrap();
    let drm = track(json!({
        "policy": "MONETIZE",
        "media": { "transcodings": [
            transcoding(&server, "a", "ctr-encrypted-hls", AAC, "aac_160k"),
            transcoding(&server, "b", "progressive", "audio/mpeg", "mp3_0_1"),
        ] }
    }));
    let preview = track(json!({ "policy": "SNIP" }));
    let blocked = track(json!({ "policy": "BLOCK" }));
    for (t, word) in [(&drm, "DRM"), (&preview, "preview"), (&blocked, "playable")] {
        assert!(
            matches!(provider.availability(t), Availability::Unavailable(r) if r.contains(word)),
            "{word}"
        );
        let err = fetch(&provider, t, dir.path()).await.unwrap_err();
        assert!(matches!(err, Error::Unavailable(_)), "{err}");
    }
    // Nothing was requested.
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(files(dir.path()), 0);
}

#[tokio::test]
async fn an_encrypted_playlist_is_refused_and_leaves_nothing() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    let playlist = String::from_utf8(fixture("hls-aac/playlist.m3u8")).unwrap();
    let encrypted = playlist.replace("#EXT-X-MAP", "#EXT-X-KEY:METHOD=\"SAMPLE-AES\"\n#EXT-X-MAP");
    let response = ResponseTemplate::new(200).set_body_string(encrypted);
    mount_once(&server, "/hls/playlist.m3u8", response).await;
    let dir = tempfile::tempdir().unwrap();
    let err = fetch(&stream_provider(&server), &hls_track(&server), dir.path())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Unavailable(r) if r.contains("encrypted")));
    assert_eq!(files(dir.path()), 0);
}

#[tokio::test]
async fn a_failing_segment_leaves_nothing_behind() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    mount_once(&server, "/hls/data001.m4s", ResponseTemplate::new(404)).await;
    let dir = tempfile::tempdir().unwrap();
    let err = fetch(&stream_provider(&server), &hls_track(&server), dir.path())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Status(404)), "{err}");
    assert_eq!(files(dir.path()), 0);
}

#[tokio::test]
async fn transient_errors_are_retried_and_expired_urls_re_resolved() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    // The first request for a segment fails with 503, the first for another with 403
    // (an expired URL): the stream is resolved again and the download continues.
    mount_once(&server, "/hls/data000.m4s", ResponseTemplate::new(503)).await;
    mount_once(&server, "/hls/data002.m4s", ResponseTemplate::new(403)).await;
    let dir = tempfile::tempdir().unwrap();
    let fetched = stream_provider(&server)
        .fetch(&hls_track(&server), dir.path(), &|_, _| {})
        .await
        .unwrap();
    assert!(!is_fragmented(&std::fs::read(&fetched.path).unwrap()));
    let resolves = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/media/hls")
        .count();
    assert_eq!(resolves, 2);
}

#[tokio::test]
async fn the_chain_uses_the_stream_when_the_original_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    // Refused by the API, or by the file server.
    for (link, file) in [(403, 200), (404, 200), (200, 403), (200, 410)] {
        let server = MockServer::start().await;
        mount_hls(&server).await;
        if link == 200 {
            mount_download_link(&server).await;
        } else {
            mount(&server, "/tracks/5/download", ResponseTemplate::new(link)).await;
        }
        mount(&server, "/files/original", ResponseTemplate::new(file)).await;
        let chain = ProviderChain::soundcloud(client(&server, true), reqwest::Client::new());
        let t = downloadable_hls_track(&server);
        assert_eq!(chain.availability(&t), Availability::Available);
        let fetched = fetch(&chain, &t, dir.path()).await.unwrap();
        assert_eq!(fetched.provider, "soundcloud-stream", "{link} {file}");
    }
    // The failed originals left no part files.
    assert_eq!(files(dir.path()), 4);
}

#[tokio::test]
async fn the_chain_does_not_fall_back_when_the_original_can_be_had_later() {
    let dir = tempfile::tempdir().unwrap();
    // An expired session, one that can't be told from a rotated client_id because
    // soundcloud.com is unavailable, and a file server in trouble.
    for (home, link, file, message) in [
        (200, 401, 200, "log in"),
        (404, 401, 200, "client_id"),
        (200, 200, 503, "503"),
    ] {
        let server = MockServer::start().await;
        mount_hls(&server).await;
        if home == 200 {
            mount_client_id(&server, &"A".repeat(32)).await;
        }
        if link == 200 {
            mount_download_link(&server).await;
        } else {
            mount(&server, "/tracks/5/download", ResponseTemplate::new(link)).await;
        }
        mount(&server, "/files/original", ResponseTemplate::new(file)).await;
        let chain = ProviderChain::soundcloud(client(&server, true), reqwest::Client::new());
        let err = fetch(&chain, &downloadable_hls_track(&server), dir.path())
            .await
            .unwrap_err();
        assert!(err.to_string().contains(message), "{err}");
        let requests = server.received_requests().await.unwrap();
        assert!(requests.iter().all(|r| r.url.path() != "/media/hls"));
    }
    assert_eq!(files(dir.path()), 0);
}

#[tokio::test]
async fn the_chain_reports_when_nothing_works() {
    let server = MockServer::start().await;
    let chain = ProviderChain::soundcloud(client(&server, true), reqwest::Client::new());
    let t = track(json!({ "policy": "SNIP" }));
    let Availability::Unavailable(reason) = chain.availability(&t) else {
        panic!("should be unavailable");
    };
    assert!(
        reason.contains("preview") && reason.contains("downloads"),
        "{reason}"
    );
    let dir = tempfile::tempdir().unwrap();
    assert!(fetch(&chain, &t, dir.path()).await.is_err());
}

#[tokio::test]
async fn hls_progress_only_grows_and_ends_at_the_size() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let seen = std::sync::Mutex::new(Vec::new());
    let progress = |done: u64, _: Option<u64>| seen.lock().unwrap().push(done);
    stream_provider(&server)
        .fetch(&hls_track(&server), dir.path(), &progress)
        .await
        .unwrap();
    let seen = seen.into_inner().unwrap();
    assert!(seen.len() >= 5, "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
}

#[tokio::test]
async fn nameless_tracks_get_a_fallback_name() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    let mut t = hls_track(&server);
    t.artist = " ".into();
    t.title = String::new();
    let dir = tempfile::tempdir().unwrap();
    let fetched = fetch(&stream_provider(&server), &t, dir.path())
        .await
        .unwrap();
    assert_eq!(fetched.path, dir.path().join("soundcloud-5.m4a"));
}

async fn progressive_aac(body: Vec<u8>, dir: &Path) -> Result<FetchedAudio, Error> {
    let server = MockServer::start().await;
    mount_resolve(&server, "aac", "/files/aac").await;
    mount_file(&server, "/files/aac", body).await;
    let transcoding = transcoding(&server, "aac", "progressive", AAC, "aac_160k");
    let t = track(json!({ "media": { "transcodings": [transcoding] } }));
    fetch(&stream_provider(&server), &t, dir).await
}

#[tokio::test]
async fn progressive_aac_is_checked_before_it_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    // A plain MP4 is saved as .m4a.
    let plain = fixture("tone.m4a");
    let fetched = progressive_aac(plain.clone(), dir.path()).await.unwrap();
    assert_eq!(fetched.format, AudioFileFormat::M4a);
    assert_eq!(std::fs::read(&fetched.path).unwrap(), plain);

    // Raw ADTS becomes .aac.
    let mut adts = vec![0xFF, 0xF1, 0x50, 0x80, 0x02, 0x1F, 0xFC];
    adts.extend([0u8; 64]);
    let fetched = progressive_aac(adts, dir.path()).await.unwrap();
    assert_eq!(fetched.format, AudioFileFormat::Aac);
    assert_eq!(fetched.path.extension().unwrap(), "aac");

    // Anything else is refused and leaves nothing.
    let result = progressive_aac(b"<html>not audio</html>".to_vec(), dir.path()).await;
    assert!(matches!(result, Err(Error::Format(_))));
    assert_eq!(files(dir.path()), 2);
}

#[tokio::test]
async fn an_encrypted_plain_mp4_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = fixture("tone.m4a");
    let at = data.windows(4).position(|w| w == b"mp4a").unwrap();
    data[at..at + 4].copy_from_slice(b"enca");
    let error = progressive_aac(data, dir.path()).await.unwrap_err();
    assert!(error.to_string().contains("encrypted"), "{error}");
    assert_eq!(files(dir.path()), 0);
}

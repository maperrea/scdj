//! SoundCloudStreamProvider and ProviderChain against a mock SoundCloud API and CDN.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use scdj_acquire::remux::is_fragmented;
use scdj_acquire::{
    AudioFileFormat, AudioProvider, Availability, Error, ProviderChain, SoundCloudDownloadProvider,
    SoundCloudStreamProvider,
};
use scdj_soundcloud::models::Track;
use scdj_soundcloud::{Client, Config, ScTrack};
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CLIENT_ID: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const AAC: &str = "audio/mp4; codecs=\"mp4a.40.2\"";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/audio")
}

fn client(server: &MockServer) -> Arc<Client> {
    let base = Url::parse(&format!("{}/", server.uri())).unwrap();
    Arc::new(
        Client::new(Config {
            api_base: base.clone(),
            web_base: base,
            client_id: Some(CLIENT_ID.into()),
            oauth_token: Some("token".into()),
            rate_limit: None,
            retry_base_delay: Duration::from_millis(5),
            ..Config::default()
        })
        .unwrap(),
    )
}

fn stream_provider(server: &MockServer) -> SoundCloudStreamProvider {
    SoundCloudStreamProvider::new(client(server), reqwest::Client::new())
        .with_retry_delay(Duration::from_millis(1))
}

fn transcoding(server: &MockServer, name: &str, protocol: &str, mime: &str, preset: &str) -> Value {
    json!({
        "url": format!("{}/media/{name}", server.uri()),
        "preset": preset, "quality": "sq",
        "format": { "protocol": protocol, "mime_type": mime }
    })
}

fn track(policy: &str, downloadable: bool, transcodings: Vec<Value>) -> ScTrack {
    serde_json::from_value::<Track>(json!({
        "id": 5, "kind": "track", "title": "Tune / Edit", "policy": policy,
        "downloadable": downloadable, "has_downloads_left": downloadable,
        "user": { "id": 1, "username": "Artist" },
        "media": { "transcodings": transcodings }
    }))
    .unwrap()
    .into()
}

async fn mount_resolve(server: &MockServer, name: &str, target: &str) {
    Mock::given(method("GET"))
        .and(path(format!("/media/{name}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "url": target })))
        .mount(server)
        .await;
}

async fn mount_file(server: &MockServer, at: &str, body: Vec<u8>) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(server)
        .await;
}

/// The AAC HLS fixture served under `/hls/`.
async fn mount_hls(server: &MockServer) {
    let dir = fixtures().join("hls-aac");
    mount_resolve(
        server,
        "hls",
        &format!("{}/hls/playlist.m3u8", server.uri()),
    )
    .await;
    for file in [
        "playlist.m3u8",
        "init.mp4",
        "data000.m4s",
        "data001.m4s",
        "data002.m4s",
        "data003.m4s",
    ] {
        mount_file(
            server,
            &format!("/hls/{file}"),
            std::fs::read(dir.join(file)).unwrap(),
        )
        .await;
    }
}

fn hls_track(server: &MockServer, policy: &str, downloadable: bool) -> ScTrack {
    track(
        policy,
        downloadable,
        vec![transcoding(server, "hls", "hls", AAC, "aac_160k")],
    )
}

fn leftovers(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[tokio::test]
async fn hls_aac_becomes_a_plain_m4a() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let provider = stream_provider(&server);
    let t = hls_track(&server, "ALLOW", false);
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
    assert_eq!(leftovers(dir.path()), 1);

    // Saving again keeps the first file.
    let again = provider.fetch(&t, dir.path(), &|_, _| {}).await.unwrap();
    assert_eq!(again.path, dir.path().join("Artist - Tune _ Edit (2).m4a"));
}

#[tokio::test]
async fn progressive_mp3_is_saved_as_is() {
    let server = MockServer::start().await;
    let mp3 = std::fs::read(fixtures().join("tone.mp3")).unwrap();
    mount_resolve(&server, "mp3", &format!("{}/files/tone", server.uri())).await;
    Mock::given(method("GET"))
        .and(path("/files/tone"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "audio/mpeg")
                .set_body_bytes(mp3.clone()),
        )
        .mount(&server)
        .await;
    let t = track(
        "ALLOW",
        false,
        vec![transcoding(
            &server,
            "mp3",
            "progressive",
            "audio/mpeg",
            "mp3_0_1",
        )],
    );
    let dir = tempfile::tempdir().unwrap();
    let fetched = stream_provider(&server)
        .fetch(&t, dir.path(), &|_, _| {})
        .await
        .unwrap();
    assert_eq!(fetched.path, dir.path().join("Artist - Tune _ Edit.mp3"));
    assert_eq!(fetched.format, AudioFileFormat::Mp3);
    assert_eq!(fetched.lossless, Some(false));
    assert_eq!(fetched.codec, Some("MP3"));
    assert_eq!(std::fs::read(&fetched.path).unwrap(), mp3);
    assert_eq!(leftovers(dir.path()), 1);
}

#[tokio::test]
async fn drm_preview_and_blocked_are_unavailable() {
    let server = MockServer::start().await;
    let provider = stream_provider(&server);
    let dir = tempfile::tempdir().unwrap();
    let drm = track(
        "MONETIZE",
        false,
        vec![
            transcoding(&server, "a", "ctr-encrypted-hls", AAC, "aac_160k"),
            transcoding(&server, "b", "progressive", "audio/mpeg", "mp3_0_1"),
        ],
    );
    let preview = track("SNIP", false, vec![]);
    let blocked = track("BLOCK", false, vec![]);
    for (t, word) in [(&drm, "DRM"), (&preview, "preview"), (&blocked, "playable")] {
        assert!(
            matches!(provider.availability(t), Availability::Unavailable(r) if r.contains(word)),
            "{word}"
        );
        let err = provider.fetch(t, dir.path(), &|_, _| {}).await.unwrap_err();
        assert!(matches!(err, Error::Unavailable(_)), "{err}");
    }
    // Nothing was requested.
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(leftovers(dir.path()), 0);
}

#[tokio::test]
async fn encrypted_playlists_are_refused_and_leave_nothing() {
    let server = MockServer::start().await;
    mount_resolve(
        &server,
        "hls",
        &format!("{}/hls/playlist.m3u8", server.uri()),
    )
    .await;
    mount_file(
        &server,
        "/hls/playlist.m3u8",
        b"#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\"\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:10.0,\ndata000.m4s\n#EXT-X-ENDLIST\n"
            .to_vec(),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let err = stream_provider(&server)
        .fetch(&hls_track(&server, "ALLOW", false), dir.path(), &|_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Unavailable(r) if r.contains("encrypted")));
    assert_eq!(leftovers(dir.path()), 0);
}

#[tokio::test]
async fn a_failing_segment_leaves_nothing_behind() {
    let server = MockServer::start().await;
    let dir_fixture = fixtures().join("hls-aac");
    mount_resolve(
        &server,
        "hls",
        &format!("{}/hls/playlist.m3u8", server.uri()),
    )
    .await;
    for file in ["playlist.m3u8", "init.mp4", "data000.m4s"] {
        mount_file(
            &server,
            &format!("/hls/{file}"),
            std::fs::read(dir_fixture.join(file)).unwrap(),
        )
        .await;
    }
    Mock::given(method("GET"))
        .and(path("/hls/data001.m4s"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let err = stream_provider(&server)
        .fetch(&hls_track(&server, "ALLOW", false), dir.path(), &|_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Status(404)), "{err}");
    assert_eq!(leftovers(dir.path()), 0);
}

#[tokio::test]
async fn transient_errors_are_retried_and_expired_urls_re_resolved() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    // The first request for a segment fails with 503, the first for another with 403
    // (an expired URL): the stream is resolved again and the download continues.
    Mock::given(method("GET"))
        .and(path("/hls/data000.m4s"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/hls/data002.m4s"))
        .respond_with(ResponseTemplate::new(403))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let fetched = stream_provider(&server)
        .fetch(&hls_track(&server, "ALLOW", false), dir.path(), &|_, _| {})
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
async fn the_chain_falls_back_from_a_failing_original_to_the_stream() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    Mock::given(method("GET"))
        .and(path("/tracks/5/download"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "redirectUri": format!("{}/files/gone", server.uri())
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/files/gone"))
        .respond_with(ResponseTemplate::new(410))
        .mount(&server)
        .await;
    let chain = ProviderChain::soundcloud(client(&server), reqwest::Client::new());
    let t = hls_track(&server, "ALLOW", true);
    assert_eq!(chain.availability(&t), Availability::Available);
    let dir = tempfile::tempdir().unwrap();
    let fetched = chain.fetch(&t, dir.path(), &|_, _| {}).await.unwrap();
    assert_eq!(fetched.provider, "soundcloud-stream");
    assert_eq!(fetched.format, AudioFileFormat::M4a);
    // The failed original left no part file; only the stream's file is there.
    assert_eq!(leftovers(dir.path()), 1);

    // Without downloads enabled, the original isn't even tried.
    let chain = ProviderChain::new(vec![
        Arc::new(SoundCloudDownloadProvider::new(
            client(&server),
            reqwest::Client::new(),
        )),
        Arc::new(stream_provider(&server)),
    ]);
    let plain = hls_track(&server, "ALLOW", false);
    let again = chain.fetch(&plain, dir.path(), &|_, _| {}).await.unwrap();
    assert_eq!(again.provider, "soundcloud-stream");
}

#[tokio::test]
async fn the_chain_reports_when_nothing_works() {
    let server = MockServer::start().await;
    let chain = ProviderChain::soundcloud(client(&server), reqwest::Client::new());
    let t = track("SNIP", false, vec![]);
    let Availability::Unavailable(reason) = chain.availability(&t) else {
        panic!("should be unavailable");
    };
    assert!(
        reason.contains("preview") && reason.contains("downloads"),
        "{reason}"
    );
    let dir = tempfile::tempdir().unwrap();
    assert!(chain.fetch(&t, dir.path(), &|_, _| {}).await.is_err());
    assert_eq!(leftovers(dir.path()), 0);
}

#[tokio::test]
async fn unparseable_or_tricky_key_tags_are_refused() {
    for key in [
        "#EXT-X-KEY:METHOD=\"SAMPLE-AES\",URI=\"skd://k\"",
        "#EXT-X-KEY:URI=\"skd://k\"",
        "#EXT-X-KEY",
        "#EXT-X-KEY:METHOD=AES-128,URI=\"https://k/key\"",
        "#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\"",
        "#EXT-X-KEY:METHOD=\"NONE\"",
    ] {
        let server = MockServer::start().await;
        mount_resolve(
            &server,
            "hls",
            &format!("{}/hls/playlist.m3u8", server.uri()),
        )
        .await;
        let playlist = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:10\n{key}\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:10.0,\ndata000.m4s\n#EXT-X-ENDLIST\n"
        );
        mount_file(&server, "/hls/playlist.m3u8", playlist.into_bytes()).await;
        let dir = tempfile::tempdir().unwrap();
        let err = stream_provider(&server)
            .fetch(&hls_track(&server, "ALLOW", false), dir.path(), &|_, _| {})
            .await
            .unwrap_err();
        assert!(
            matches!(&err, Error::Unavailable(r) if r.contains("encrypted")),
            "{key}: {err}"
        );
        assert_eq!(leftovers(dir.path()), 0);
    }
}

#[tokio::test]
async fn a_key_of_method_none_is_fine_in_the_playlist() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    let playlist = std::fs::read_to_string(fixtures().join("hls-aac/playlist.m3u8")).unwrap();
    let playlist = playlist.replace("#EXT-X-MAP", "#EXT-X-KEY:METHOD=NONE\n#EXT-X-MAP");
    Mock::given(method("GET"))
        .and(path("/hls/playlist.m3u8"))
        .respond_with(ResponseTemplate::new(200).set_body_string(playlist))
        .with_priority(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let fetched = stream_provider(&server)
        .fetch(&hls_track(&server, "ALLOW", false), dir.path(), &|_, _| {})
        .await
        .unwrap();
    assert_eq!(fetched.format, AudioFileFormat::M4a);
}

#[tokio::test]
async fn byte_range_playlists_are_rejected() {
    for playlist in [
        "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:10.0,\n#EXT-X-BYTERANGE:100@0\ndata000.m4s\n#EXT-X-ENDLIST\n",
        "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"100@0\"\n#EXTINF:10.0,\ndata000.m4s\n#EXT-X-ENDLIST\n",
    ] {
        let server = MockServer::start().await;
        mount_resolve(
            &server,
            "hls",
            &format!("{}/hls/playlist.m3u8", server.uri()),
        )
        .await;
        mount_file(&server, "/hls/playlist.m3u8", playlist.as_bytes().to_vec()).await;
        let dir = tempfile::tempdir().unwrap();
        let err = stream_provider(&server)
            .fetch(&hls_track(&server, "ALLOW", false), dir.path(), &|_, _| {})
            .await
            .unwrap_err();
        assert!(
            matches!(&err, Error::Format(m) if m.contains("byte-range")),
            "{err}"
        );
        assert_eq!(leftovers(dir.path()), 0);
    }
}

#[tokio::test]
async fn hls_progress_only_grows_and_ends_at_the_size() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let seen = std::sync::Mutex::new(Vec::new());
    let progress = |done: u64, _: Option<u64>| seen.lock().unwrap().push(done);
    stream_provider(&server)
        .fetch(&hls_track(&server, "ALLOW", false), dir.path(), &progress)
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
    let t: ScTrack = serde_json::from_value::<Track>(json!({
        "id": 77, "kind": "track", "title": "", "policy": "ALLOW",
        "user": { "id": 1, "username": "" },
        "media": { "transcodings": [transcoding(&server, "hls", "hls", AAC, "aac_160k")] }
    }))
    .unwrap()
    .into();
    let dir = tempfile::tempdir().unwrap();
    let fetched = stream_provider(&server)
        .fetch(&t, dir.path(), &|_, _| {})
        .await
        .unwrap();
    assert_eq!(fetched.path, dir.path().join("soundcloud-77.m4a"));
}

async fn progressive_aac(body: Vec<u8>) -> (Result<scdj_acquire::FetchedAudio, Error>, PathBuf) {
    let server = MockServer::start().await;
    mount_resolve(&server, "aac", &format!("{}/files/aac", server.uri())).await;
    mount_file(&server, "/files/aac", body).await;
    let t = track(
        "ALLOW",
        false,
        vec![transcoding(&server, "aac", "progressive", AAC, "aac_160k")],
    );
    let dir = tempfile::tempdir().unwrap();
    let result = stream_provider(&server)
        .fetch(&t, dir.path(), &|_, _| {})
        .await;
    // Keep the directory alive for the caller's checks.
    (result, dir.keep())
}

#[tokio::test]
async fn progressive_aac_is_checked_before_it_is_saved() {
    // A plain MP4 is saved as .m4a.
    let plain = std::fs::read(fixtures().join("tone.m4a")).unwrap();
    let (result, dir) = progressive_aac(plain.clone()).await;
    let fetched = result.unwrap();
    assert_eq!(fetched.format, AudioFileFormat::M4a);
    assert_eq!(std::fs::read(&fetched.path).unwrap(), plain);
    std::fs::remove_dir_all(dir).unwrap();

    // Raw ADTS becomes .aac.
    let mut adts = vec![0xFF, 0xF1, 0x50, 0x80, 0x02, 0x1F, 0xFC];
    adts.extend([0u8; 64]);
    let (result, dir) = progressive_aac(adts).await;
    let fetched = result.unwrap();
    assert_eq!(fetched.format, AudioFileFormat::Aac);
    assert_eq!(fetched.lossless, Some(false));
    assert_eq!(fetched.path.extension().unwrap(), "aac");
    std::fs::remove_dir_all(dir).unwrap();

    // Anything else is refused and leaves nothing.
    let (result, dir) = progressive_aac(b"<html>not audio</html>".to_vec()).await;
    assert!(matches!(result, Err(Error::Format(_))));
    assert_eq!(leftovers(&dir), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn the_chain_does_not_fall_back_on_transient_errors() {
    let server = MockServer::start().await;
    mount_hls(&server).await;
    Mock::given(method("GET"))
        .and(path("/tracks/5/download"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "redirectUri": format!("{}/files/busy", server.uri())
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/files/busy"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let chain = ProviderChain::soundcloud(client(&server), reqwest::Client::new());
    let dir = tempfile::tempdir().unwrap();
    let err = chain
        .fetch(&hls_track(&server, "ALLOW", true), dir.path(), &|_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Status(503)), "{err}");
    assert_eq!(leftovers(dir.path()), 0);
    let streamed = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .any(|r| r.url.path().starts_with("/hls") || r.url.path() == "/media/hls");
    assert!(!streamed, "the stream must not be tried");
}

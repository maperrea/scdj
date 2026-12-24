//! SoundCloudDownloadProvider against a mock SoundCloud API and download server.

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use common::{client, fetch, files, mount, mount_download_link, mount_once, track};
use scdj_acquire::{
    AudioFileFormat, AudioProvider, Availability, Error, SoundCloudDownloadProvider,
};
use scdj_soundcloud::{DownloadUnavailable, ScTrack};
use serde_json::json;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(server: &MockServer, signed_in: bool) -> SoundCloudDownloadProvider {
    SoundCloudDownloadProvider::new(client(server, signed_in), reqwest::Client::new())
}

fn downloadable() -> ScTrack {
    track(json!({ "downloadable": true, "has_downloads_left": true }))
}

#[tokio::test]
async fn downloads_the_original_file() {
    let server = MockServer::start().await;
    let body = b"RIFF....WAVEfmt fake wav data".repeat(1000);
    mount_download_link(&server).await;
    let disposition = r#"attachment; filename="Artist - Tune (Original Mix).wav""#;
    mount(
        &server,
        "/files/original",
        ResponseTemplate::new(200)
            .insert_header("content-disposition", disposition)
            .set_body_bytes(body.clone()),
    )
    .await;
    let provider = provider(&server, true);
    let dir = tempfile::tempdir().unwrap();
    let t = downloadable();
    assert_eq!(provider.availability(&t), Availability::Available);

    let seen = AtomicU64::new(0);
    let progress = |done: u64, _total: Option<u64>| seen.store(done, Ordering::Relaxed);
    let fetched = provider.fetch(&t, dir.path(), &progress).await.unwrap();

    assert_eq!(
        fetched.path,
        dir.path().join("Artist - Tune (Original Mix).wav")
    );
    assert_eq!(fetched.format, AudioFileFormat::Wav);
    assert_eq!(fetched.lossless, Some(true));
    assert_eq!(fetched.provider, "soundcloud-download");
    assert_eq!(fetched.size, body.len() as u64);
    assert_eq!(
        fetched.content_hash,
        blake3::hash(&body).to_hex().to_string()
    );
    assert_eq!(std::fs::read(&fetched.path).unwrap(), body);
    assert_eq!(seen.load(Ordering::Relaxed), body.len() as u64);
    // No leftover temporary file.
    assert_eq!(files(dir.path()), 1);

    // A second download keeps the first file.
    let again = fetch(&provider, &t, dir.path()).await.unwrap();
    assert_eq!(
        again.path,
        dir.path().join("Artist - Tune (Original Mix) (2).wav")
    );
}

#[tokio::test]
async fn names_the_file_after_the_track_without_content_disposition() {
    let server = MockServer::start().await;
    mount_download_link(&server).await;
    let file = ResponseTemplate::new(200).set_body_raw("fLaC fake", "audio/flac");
    mount(&server, "/files/original", file).await;
    let mut nameless = downloadable();
    nameless.artist = String::new();
    // The "/" in the title is replaced so the name is valid everywhere.
    for (t, name) in [
        (downloadable(), "Artist - Tune _ Edit.flac"),
        (nameless, "Tune _ Edit.flac"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let fetched = fetch(&provider(&server, true), &t, dir.path())
            .await
            .unwrap();
        assert_eq!(fetched.path, dir.path().join(name));
        assert_eq!(fetched.format, AudioFileFormat::Flac);
    }
}

#[tokio::test]
async fn failed_downloads_leave_nothing_behind() {
    let server = MockServer::start().await;
    mount_download_link(&server).await;
    mount(&server, "/files/original", ResponseTemplate::new(410)).await;
    let dir = tempfile::tempdir().unwrap();
    let err = fetch(&provider(&server, true), &downloadable(), dir.path())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Status(410)), "{err}");
    assert_eq!(files(dir.path()), 0);
}

#[tokio::test]
async fn waits_out_a_short_rate_limit_but_not_a_long_one() {
    let server = MockServer::start().await;
    mount_download_link(&server).await;
    let limited = |after| ResponseTemplate::new(429).insert_header("retry-after", after);
    mount_once(&server, "/files/original", limited("0")).await;
    let file = ResponseTemplate::new(200).set_body_raw("RIFF....WAVE", "audio/wav");
    mount(&server, "/files/original", file).await;
    let dir = tempfile::tempdir().unwrap();
    let provider = provider(&server, true);
    let fetched = fetch(&provider, &downloadable(), dir.path()).await.unwrap();
    assert_eq!(fetched.size, 12);

    mount_once(&server, "/files/original", limited("120")).await;
    let err = fetch(&provider, &downloadable(), dir.path())
        .await
        .unwrap_err();
    assert!(err.is_rate_limited(), "{err}");
    assert_eq!(err.retry_after(), Some(Duration::from_secs(120)));
}

#[tokio::test]
async fn a_dropped_download_leaves_nothing_behind() {
    // A server that sends half the file, then stalls.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/files/slow.wav", listener.local_addr().unwrap());
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0u8; 1024];
        let _ = socket.read(&mut request).await;
        let head = "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: 2000\r\n\r\n";
        socket.write_all(head.as_bytes()).await.unwrap();
        socket.write_all(&[0u8; 1000]).await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
    });

    let dir = tempfile::tempdir().unwrap();
    let started = tokio::sync::Notify::new();
    let progress = |_: u64, _: Option<u64>| started.notify_one();
    let http = reqwest::Client::new();
    let download =
        scdj_acquire::file::download_to_dir(&http, &url, dir.path(), "Slow", "test", &progress);
    tokio::select! {
        result = download => panic!("the download can't finish: {result:?}"),
        () = started.notified() => {}
    }
    // Dropped (like a cancelled job): the part file is gone.
    assert_eq!(files(dir.path()), 0);
}

#[tokio::test]
async fn reports_why_a_track_is_unavailable() {
    let server = MockServer::start().await;
    let signed_in = provider(&server, true);
    let not_enabled = track(json!({ "downloadable": false }));
    let used_up = track(json!({ "downloadable": true, "has_downloads_left": false }));
    for (provider, t, word) in [
        (&signed_in, &not_enabled, "hasn't enabled"),
        (&signed_in, &used_up, "limit"),
        (&provider(&server, false), &downloadable(), "log in"),
    ] {
        assert!(
            matches!(provider.availability(t), Availability::Unavailable(r) if r.contains(word)),
            "{word}"
        );
    }
}

#[tokio::test]
async fn a_rejected_login_means_log_in_but_a_rotated_client_id_is_replaced() {
    let new_id = "B".repeat(32);
    let server = MockServer::start().await;
    let script = format!("<script src=\"{}/a.js\"></script>", server.uri());
    for (at, body) in [
        ("/", script),
        ("/a.js", format!("client_id:\"{new_id}\"")),
        ("/files/original", "audio".into()),
    ] {
        mount(
            &server,
            at,
            ResponseTemplate::new(200).set_body_string(body),
        )
        .await;
    }
    let dir = tempfile::tempdir().unwrap();
    let not_signed_in = Error::SoundCloud(scdj_soundcloud::Error::NotSignedIn).to_string();
    let attempt =
        async |signed_in| fetch(&provider(&server, signed_in), &downloadable(), dir.path()).await;
    // No session: not even asked.
    assert_eq!(attempt(false).await.unwrap_err().to_string(), not_signed_in);
    assert!(server.received_requests().await.unwrap().is_empty());

    // Every client_id is refused: it's the session.
    Mock::given(path("/tracks/5/download"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(9)
        .mount(&server)
        .await;
    assert_eq!(attempt(true).await.unwrap_err().to_string(), not_signed_in);

    let link = json!({ "redirectUri": format!("{}/files/original", server.uri()) });
    Mock::given(path("/tracks/5/download"))
        .and(query_param("client_id", new_id))
        .respond_with(ResponseTemplate::new(200).set_body_json(link))
        .mount(&server)
        .await;
    assert_eq!(attempt(true).await.unwrap().size, 5);
}

#[tokio::test]
async fn forbidden_means_refused() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    mount(&server, "/tracks/5/download", ResponseTemplate::new(403)).await;
    let err = fetch(&provider(&server, true), &downloadable(), dir.path())
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            Error::SoundCloud(scdj_soundcloud::Error::NotDownloadable {
                reason: DownloadUnavailable::Refused,
                ..
            })
        ),
        "{err}"
    );
}

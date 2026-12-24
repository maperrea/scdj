//! SoundCloudDownloadProvider against a mock SoundCloud API and download server.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use scdj_acquire::{
    AudioFileFormat, AudioProvider, Availability, Error, SoundCloudDownloadProvider,
};
use scdj_soundcloud::models::Track;
use scdj_soundcloud::{Client, Config, DownloadUnavailable, ScTrack};
use serde_json::json;
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CLIENT_ID: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn provider(server: &MockServer, signed_in: bool) -> SoundCloudDownloadProvider {
    let base = Url::parse(&format!("{}/", server.uri())).unwrap();
    let client = Client::new(Config {
        api_base: base.clone(),
        web_base: base,
        client_id: Some(CLIENT_ID.into()),
        oauth_token: signed_in.then(|| "token".into()),
        rate_limit: None,
        retry_base_delay: Duration::from_millis(5),
        ..Config::default()
    })
    .unwrap();
    SoundCloudDownloadProvider::new(Arc::new(client), reqwest::Client::new())
}

fn track(downloadable: bool, downloads_left: bool) -> ScTrack {
    serde_json::from_value::<Track>(json!({
        "id": 5, "kind": "track", "title": "Tune / Edit", "policy": "ALLOW",
        "downloadable": downloadable, "has_downloads_left": downloads_left,
        "user": { "id": 1, "username": "Artist" }
    }))
    .unwrap()
    .into()
}

async fn mount_download(server: &MockServer, file_headers: &[(&str, &str)], body: &[u8]) {
    Mock::given(method("GET"))
        .and(path("/tracks/5/download"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "redirectUri": format!("{}/files/original", server.uri())
        })))
        .mount(server)
        .await;
    let mut response = ResponseTemplate::new(200).set_body_bytes(body.to_vec());
    for (name, value) in file_headers {
        response = response.insert_header(*name, *value);
    }
    Mock::given(method("GET"))
        .and(path("/files/original"))
        .respond_with(response)
        .mount(server)
        .await;
}

#[tokio::test]
async fn downloads_the_original_file() {
    let server = MockServer::start().await;
    let body = b"RIFF....WAVEfmt fake wav data".repeat(1000);
    mount_download(
        &server,
        &[
            (
                "content-disposition",
                r#"attachment; filename="Artist - Tune (Original Mix).wav""#,
            ),
            ("content-type", "audio/wav"),
        ],
        &body,
    )
    .await;
    let provider = provider(&server, true);
    let dir = tempfile::tempdir().unwrap();
    let t = track(true, true);
    assert_eq!(provider.availability(&t), Availability::Available);

    let seen = AtomicU64::new(0);
    let progress = |done: u64, _total: Option<u64>| seen.store(done, Ordering::Relaxed);
    let fetched = provider.fetch(&t, dir.path(), &progress).await.unwrap();

    assert_eq!(
        fetched.path,
        dir.path().join("Artist - Tune (Original Mix).wav")
    );
    assert_eq!(fetched.format, AudioFileFormat::Wav);
    assert_eq!(fetched.format.is_lossless(), Some(true));
    assert_eq!(fetched.size, body.len() as u64);
    assert_eq!(
        fetched.content_hash,
        blake3::hash(&body).to_hex().to_string()
    );
    assert_eq!(std::fs::read(&fetched.path).unwrap(), body);
    assert_eq!(seen.load(Ordering::Relaxed), body.len() as u64);
    // No leftover temporary file.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    // A second download keeps the first file.
    let again = provider.fetch(&t, dir.path(), &|_, _| {}).await.unwrap();
    assert_eq!(
        again.path,
        dir.path().join("Artist - Tune (Original Mix) (2).wav")
    );
}

#[tokio::test]
async fn names_the_file_after_the_track_without_content_disposition() {
    let server = MockServer::start().await;
    mount_download(&server, &[("content-type", "audio/flac")], b"fLaC fake").await;
    let dir = tempfile::tempdir().unwrap();
    let fetched = provider(&server, true)
        .fetch(&track(true, true), dir.path(), &|_, _| {})
        .await
        .unwrap();
    // The "/" in the title is replaced so the name is valid everywhere.
    assert_eq!(fetched.path, dir.path().join("Artist - Tune _ Edit.flac"));
    assert_eq!(fetched.format, AudioFileFormat::Flac);
}

#[tokio::test]
async fn failed_downloads_leave_nothing_behind() {
    let server = MockServer::start().await;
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
    let dir = tempfile::tempdir().unwrap();
    let err = provider(&server, true)
        .fetch(&track(true, true), dir.path(), &|_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Status(410)), "{err}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn retries_a_rate_limited_file_request() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/tracks/5/download"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "redirectUri": format!("{}/files/original", server.uri())
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/files/original"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/files/original"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "audio/wav")
                .set_body_bytes(b"RIFF....WAVE".to_vec()),
        )
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let fetched = provider(&server, true)
        .fetch(&track(true, true), dir.path(), &|_, _| {})
        .await
        .unwrap();
    assert_eq!(fetched.size, 12);
}

#[tokio::test]
async fn gives_up_on_a_long_rate_limit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/tracks/5/download"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "redirectUri": format!("{}/files/original", server.uri())
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/files/original"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "120"))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let err = provider(&server, true)
        .fetch(&track(true, true), dir.path(), &|_, _| {})
        .await
        .unwrap_err();
    assert!(err.is_rate_limited(), "{err}");
    assert_eq!(err.retry_after(), Some(std::time::Duration::from_secs(120)));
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
    let download = scdj_acquire::file::download_to_dir(&http, &url, dir.path(), "Slow", &progress);
    tokio::select! {
        result = download => panic!("the download can't finish: {result:?}"),
        () = started.notified() => {}
    }
    // Dropped (like a cancelled job): the part file is gone.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn reports_why_a_track_is_unavailable() {
    let server = MockServer::start().await;
    let signed_in = provider(&server, true);
    assert!(matches!(
        signed_in.availability(&track(false, true)),
        Availability::Unavailable(reason) if reason.contains("hasn't enabled")
    ));
    assert!(matches!(
        signed_in.availability(&track(true, false)),
        Availability::Unavailable(reason) if reason.contains("limit")
    ));
    assert!(matches!(
        provider(&server, false).availability(&track(true, true)),
        Availability::Unavailable(reason) if reason.contains("log in")
    ));
    // Not even asked: nothing is requested for tracks without downloads.
    let dir = tempfile::tempdir().unwrap();
    let err = signed_in
        .fetch(&track(false, true), dir.path(), &|_, _| {})
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            Error::SoundCloud(scdj_soundcloud::Error::NotDownloadable {
                reason: DownloadUnavailable::NotEnabled,
                ..
            })
        ),
        "{err}"
    );
}

#[tokio::test]
async fn a_rejected_login_means_log_in_but_a_rotated_client_id_is_replaced() {
    const NEW_ID: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
    let server = MockServer::start().await;
    let script = format!("<script src=\"{}/a.js\"></script>", server.uri());
    for (at, body) in [
        ("/", script),
        ("/a.js", format!("client_id:\"{NEW_ID}\"")),
        ("/files/original", "audio".into()),
    ] {
        Mock::given(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
    }
    let dir = tempfile::tempdir().unwrap();
    let fetch = async |signed_in| {
        provider(&server, signed_in)
            .fetch(&track(true, true), dir.path(), &|_, _| {})
            .await
    };
    let not_signed_in = Error::SoundCloud(scdj_soundcloud::Error::NotSignedIn).to_string();
    // No session: not even asked.
    assert_eq!(fetch(false).await.unwrap_err().to_string(), not_signed_in);
    assert!(server.received_requests().await.unwrap().is_empty());

    // Every client_id is refused: it's the session.
    Mock::given(path("/tracks/5/download"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(9)
        .mount(&server)
        .await;
    assert_eq!(fetch(true).await.unwrap_err().to_string(), not_signed_in);

    Mock::given(path("/tracks/5/download"))
        .and(query_param("client_id", NEW_ID))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "redirectUri": format!("{}/files/original", server.uri())
        })))
        .mount(&server)
        .await;
    assert_eq!(fetch(true).await.unwrap().size, 5);
}

#[tokio::test]
async fn forbidden_means_refused() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/tracks/5/download"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let err = provider(&server, true)
        .fetch(&track(true, true), dir.path(), &|_, _| {})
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

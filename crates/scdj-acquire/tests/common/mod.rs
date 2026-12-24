//! What the provider tests share: a mock SoundCloud API and file server in one.

// Every test binary compiles this module and uses only a part of it.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use scdj_acquire::{AudioProvider, FetchedAudio, Result};
use scdj_soundcloud::models::Track;
use scdj_soundcloud::{Client, Config, ScTrack};
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub fn fixture(name: &str) -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/audio");
    std::fs::read(dir.join(name)).unwrap()
}

pub fn client(server: &MockServer, signed_in: bool) -> Arc<Client> {
    let base = Url::parse(&format!("{}/", server.uri())).unwrap();
    let client = Client::new(Config {
        api_base: base.clone(),
        web_base: base,
        client_id: Some("A".repeat(32)),
        oauth_token: signed_in.then(|| "token".into()),
        rate_limit: None,
        retry_base_delay: Duration::from_millis(5),
        ..Config::default()
    });
    Arc::new(client.unwrap())
}

/// "Artist - Tune / Edit", playable and without a download, with `changes` on top.
pub fn track(changes: Value) -> ScTrack {
    let mut track = json!({
        "id": 5, "kind": "track", "title": "Tune / Edit", "policy": "ALLOW",
        "user": { "id": 1, "username": "Artist" }
    });
    track
        .as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    serde_json::from_value::<Track>(track).unwrap().into()
}

pub async fn mount(server: &MockServer, at: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(response)
        .mount(server)
        .await;
}

/// Answers `at` with `response` once, before what is mounted otherwise.
pub async fn mount_once(server: &MockServer, at: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(response)
        .up_to_n_times(1)
        .with_priority(1)
        .mount(server)
        .await;
}

/// soundcloud.com names `client_id` as the current one.
pub async fn mount_client_id(server: &MockServer, client_id: &str) {
    let script = format!("<script src=\"{}/a.js\"></script>", server.uri());
    let js = format!("client_id:\"{client_id}\"");
    for (at, body) in [("/", script), ("/a.js", js)] {
        mount(server, at, ResponseTemplate::new(200).set_body_string(body)).await;
    }
}

/// The API offers `/files/original` as the original of track 5.
pub async fn mount_download_link(server: &MockServer) {
    let link = json!({ "redirectUri": format!("{}/files/original", server.uri()) });
    mount(
        server,
        "/tracks/5/download",
        ResponseTemplate::new(200).set_body_json(link),
    )
    .await;
}

pub async fn fetch(
    provider: &dyn AudioProvider,
    track: &ScTrack,
    dir: &Path,
) -> Result<FetchedAudio> {
    provider.fetch(track, dir, &|_, _| {}).await
}

/// The number of files in `dir`, hidden ones included.
pub fn files(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

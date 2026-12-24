//! The stream of a SoundCloud track, against a mock API.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Fake, finished, fixture};
use scdj_player::{play, stream_source};
use scdj_soundcloud::{Client, Config, SoundCloudSource};
use serde_json::json;
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A mock API whose track streams from `/tone.mp3`, answering with `status`.
async fn api(status: u16) -> (MockServer, Arc<Client>) {
    let server = MockServer::start().await;
    let at = |path: &str| format!("{}{path}", server.uri());
    let base: url::Url = at("/").parse().unwrap();
    let track = json!({
        "id": 5, "kind": "track", "title": "Tune", "policy": "ALLOW", "duration": 2500,
        "media": { "transcodings": [{
            "url": at("/media"), "preset": "mp3_0_1",
            "format": { "protocol": "progressive", "mime_type": "audio/mpeg" }
        }] }
    });
    for (name, response) in [
        ("/tracks/5", ResponseTemplate::new(200).set_body_json(track)),
        (
            "/media",
            ResponseTemplate::new(200).set_body_json(json!({ "url": at("/tone.mp3") })),
        ),
        (
            "/tone.mp3",
            ResponseTemplate::new(status).set_body_bytes(fixture("tone.mp3")),
        ),
    ] {
        Mock::given(path(name))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    let client = Client::new(Config {
        api_base: base.clone(),
        web_base: base,
        client_id: Some("A".repeat(32)),
        rate_limit: None,
        ..Config::default()
    });
    (server, Arc::new(client.unwrap()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_uses_the_client_of_that_moment() {
    let (_old_server, old) = api(403).await;
    let (_new_server, new) = api(200).await;
    let current = Arc::new(Mutex::new(old.clone()));
    let track = old.track(5).await.unwrap();
    let getter = current.clone();
    let source = stream_source(move || getter.lock().unwrap().clone(), &track)
        .await
        .unwrap();
    assert_eq!(source.duration, Some(Duration::from_millis(2500)));

    *current.lock().unwrap() = new;
    let fake = Fake::default();
    let playback = play(reqwest::Client::new(), source, fake.output()).unwrap();
    finished(&playback).await;
    assert_eq!(playback.error(), None);
    fake.assert_tone(3.05, 0.1);
}

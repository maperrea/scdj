//! Client behaviour against a local mock of SoundCloud (no network access needed).

use std::time::Duration;

use scdj_soundcloud::{Client, Config, Error};
use serde_json::json;
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ID_A: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const ID_B: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";

fn config(server: &MockServer, client_id: Option<&str>) -> Config {
    let base = Url::parse(&format!("{}/", server.uri())).unwrap();
    Config {
        api_base: base.clone(),
        web_base: base,
        client_id: client_id.map(str::to_string),
        min_request_interval: Duration::ZERO,
        retry_base_delay: Duration::from_millis(5),
        ..Config::default()
    }
}

/// Serves a home page whose last script contains `client_id`.
async fn mount_web_app(server: &MockServer, client_id: &str) {
    let html = format!(
        r#"<html><script src="{0}/assets/0-a.js" crossorigin></script>
           <script crossorigin src="{0}/assets/55-b.js"></script></html>"#,
        server.uri()
    );
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(html))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/assets/0-a.js"))
        .respond_with(ResponseTemplate::new(200).set_body_string("var nothing=1;"))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/assets/55-b.js"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"x={{client_application_id:1,client_id:"{client_id}",env:"production"}}"#
        )))
        .mount(server)
        .await;
}

fn track(id: u64, title: &str) -> serde_json::Value {
    json!({ "id": id, "kind": "track", "title": title, "policy": "ALLOW", "user": { "id": 9, "username": "artist" } })
}

#[tokio::test]
async fn discovers_client_id_from_web_app() {
    let server = MockServer::start().await;
    mount_web_app(&server, ID_A).await;
    let client = Client::new(config(&server, None)).unwrap();
    assert_eq!(client.client_id().await.unwrap(), ID_A);
    assert_eq!(client.current_client_id().await.as_deref(), Some(ID_A));
}

#[tokio::test]
async fn follows_next_href_and_keeps_client_id() {
    let server = MockServer::start().await;
    let next = format!(
        "{}/users/1/track_likes?offset=cursor-2&limit=2",
        server.uri()
    );
    Mock::given(method("GET"))
        .and(path("/users/1/track_likes"))
        .and(query_param("offset", "cursor-2"))
        .and(query_param("client_id", ID_A))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [{ "created_at": "2024-01-01T00:00:00Z", "track": track(3, "three") }],
            "next_href": null
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/users/1/track_likes"))
        .and(query_param("linked_partitioning", "1"))
        .and(query_param("client_id", ID_A))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [
                { "created_at": "2024-03-01T00:00:00Z", "track": track(1, "one") },
                { "created_at": "2024-02-01T00:00:00Z", "track": track(2, "two") }
            ],
            "next_href": next
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let likes = client.track_likes(1, None).await.unwrap();
    let titles: Vec<_> = likes.iter().map(|l| l.track.title()).collect();
    assert_eq!(titles, ["one", "two", "three"]);
    assert_eq!(likes[0].created_at.as_deref(), Some("2024-03-01T00:00:00Z"));
}

#[tokio::test]
async fn max_stops_pagination_early() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/1/track_likes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [{ "track": track(1, "one") }, { "track": track(2, "two") }],
            "next_href": format!("{}/users/1/track_likes?offset=more", server.uri())
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    assert_eq!(client.track_likes(1, Some(1)).await.unwrap().len(), 1);
}

#[tokio::test]
async fn continues_past_empty_pages() {
    // SoundCloud drops unavailable tracks from a page after paging, so a page can be
    // empty while the cursor continues.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/1/track_likes"))
        .and(query_param("offset", "p3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [{ "track": track(3, "three") }], "next_href": null
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/users/1/track_likes"))
        .and(query_param("offset", "p2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [],
            "next_href": format!("{}/users/1/track_likes?offset=p3", server.uri())
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/users/1/track_likes"))
        .and(query_param("linked_partitioning", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [{ "track": track(1, "one") }],
            "next_href": format!("{}/users/1/track_likes?offset=p2", server.uri())
        })))
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let ids: Vec<u64> = client
        .track_likes(1, None)
        .await
        .unwrap()
        .iter()
        .map(|l| l.track.id)
        .collect();
    assert_eq!(ids, [1, 3]);
}

#[tokio::test]
async fn stops_on_endless_empty_pages() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/1/track_likes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [],
            "next_href": format!("{}/users/1/track_likes?offset=again", server.uri())
        })))
        .expect(10)
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    assert!(client.track_likes(1, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn rediscovers_rotated_client_id() {
    let server = MockServer::start().await;
    mount_web_app(&server, ID_B).await;
    Mock::given(method("GET"))
        .and(path("/resolve"))
        .and(query_param("client_id", ID_A))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/resolve"))
        .and(query_param(
            "url",
            format!("{}/someone", server.uri()).as_str(),
        ))
        .and(query_param("client_id", ID_B))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "kind": "user", "id": 42, "username": "Someone", "permalink": "someone"
        })))
        .mount(&server)
        .await;

    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let user = client.resolve_user("someone").await.unwrap();
    assert_eq!(user.id, 42);
    assert_eq!(user.username(), "Someone");
    assert_eq!(client.current_client_id().await.as_deref(), Some(ID_B));
}

#[tokio::test]
async fn gives_up_after_one_rediscovery() {
    let server = MockServer::start().await;
    mount_web_app(&server, ID_B).await;
    Mock::given(method("GET"))
        .and(path("/playlists/7"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let err = client.playlist(7).await.unwrap_err();
    assert!(
        matches!(err, Error::Status { status, .. } if status.as_u16() == 403),
        "{err}"
    );
}

#[tokio::test]
async fn retries_after_rate_limit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/playlists/7"))
        .respond_with(ResponseTemplate::new(429))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/playlists/7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 7, "title": "Set" })))
        .with_priority(2)
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    assert_eq!(client.playlist(7).await.unwrap().title(), "Set");
}

#[tokio::test]
async fn resolving_a_track_url_as_user_fails_clearly() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/resolve"))
        .respond_with(ResponseTemplate::new(200).set_body_json(track(1, "a track")))
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let err = client.resolve_user("someone").await.unwrap_err();
    assert!(
        matches!(err, Error::UnexpectedKind { ref kind, .. } if kind == "track"),
        "{err}"
    );
}

#[tokio::test]
async fn loads_missing_and_stub_playlist_tracks() {
    let server = MockServer::start().await;
    // Full playlist: first track complete, the rest stubs.
    Mock::given(method("GET"))
        .and(path("/playlists/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 5, "title": "Crate", "track_count": 3,
            "tracks": [track(1, "one"), { "id": 2, "kind": "track", "policy": "ALLOW" }, { "id": 3, "kind": "track" }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    // Track 3 was deleted, so only track 2 comes back.
    Mock::given(method("GET"))
        .and(path("/tracks"))
        .and(query_param("ids", "2,3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([track(2, "two")])))
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    // A compact playlist (as in a like) has no tracks at all.
    let mut playlist: scdj_soundcloud::Playlist =
        serde_json::from_value(json!({ "id": 5, "title": "Crate", "track_count": 3 })).unwrap();
    assert!(playlist.needs_tracks());
    client.load_playlist_tracks(&mut playlist).await.unwrap();
    let titles: Vec<_> = playlist.tracks.iter().map(|t| t.title()).collect();
    assert_eq!(titles, ["one", "two", ""]);
    assert!(playlist.tracks[2].is_stub());
}

#[tokio::test]
async fn me_requires_a_session_token() {
    let server = MockServer::start().await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    assert!(matches!(client.me().await, Err(Error::NotSignedIn)));
}

#[test]
fn config_debug_hides_the_session_token() {
    let cfg = Config {
        oauth_token: Some("secret-token".into()),
        ..Config::default()
    };
    let shown = format!("{cfg:?}");
    assert!(!shown.contains("secret-token"), "{shown}");
    assert!(shown.contains("<redacted>"));
}

#[tokio::test]
async fn session_token_is_sent_as_oauth_header() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/me"))
        .and(wiremock::matchers::header(
            "authorization",
            "OAuth secret-token",
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": 1, "kind": "user", "username": "me" })),
        )
        .expect(1)
        .mount(&server)
        .await;
    let mut cfg = config(&server, Some(ID_A));
    cfg.oauth_token = Some("secret-token".into());
    let client = Client::new(cfg).unwrap();
    assert_eq!(client.me().await.unwrap().username(), "me");
}

#[tokio::test]
async fn saves_raw_responses_when_asked() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/playlists/7"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"id":7}"#))
        .mount(&server)
        .await;
    let dir = std::env::temp_dir().join(format!("scdj-raw-{}", std::process::id()));
    let mut cfg = config(&server, Some(ID_A));
    cfg.raw_dump_dir = Some(dir.clone());
    let client = Client::new(cfg).unwrap();
    client.playlist(7).await.unwrap();
    let saved = std::fs::read_to_string(dir.join("0000-playlists_7.json")).unwrap();
    assert_eq!(saved, r#"{"id":7}"#);
    std::fs::remove_dir_all(dir).unwrap();
}

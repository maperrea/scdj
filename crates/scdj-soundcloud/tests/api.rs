//! Client behaviour against a local mock of SoundCloud (no network access needed).

use std::sync::Arc;
use std::time::Duration;

use scdj_soundcloud::{
    Client, Config, Error, ScFeedEntry, ScPlaylist, ScResolved, ScTrack, SoundCloudSource,
    StreamCodec, StreamProtocol, models,
};
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockBuilder, MockServer, ResponseTemplate};

const ID_A: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const ID_B: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
const AAC: &str = "audio/mp4; codecs=\"mp4a.40.2\"";
const MP3: &str = "audio/mpeg";

fn config(server: &MockServer) -> Config {
    let base = Url::parse(&format!("{}/", server.uri())).unwrap();
    Config {
        api_base: base.clone(),
        web_base: base,
        client_id: Some(ID_A.into()),
        rate_limit: None,
        retry_base_delay: Duration::from_millis(5),
        ..Config::default()
    }
}

/// A client that knows the client_id `ID_A` and has no session.
fn client(server: &MockServer) -> Client {
    Client::new(config(server)).unwrap()
}

fn signed_in(server: &MockServer) -> Client {
    client(server).with_session(Some("secret-token".into()))
}

fn get(at: &str) -> MockBuilder {
    Mock::given(method("GET")).and(path(at))
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn status(status: u16) -> ResponseTemplate {
    ResponseTemplate::new(status)
}

/// Serves a home page whose last script contains `client_id`, fetched `times` times.
async fn mount_web_app(server: &MockServer, client_id: &str, times: u64) {
    let html = format!(
        r#"<html><script src="{0}/assets/0-a.js" crossorigin></script>
           <script crossorigin src="{0}/assets/55-b.js"></script></html>"#,
        server.uri()
    );
    get("/")
        .respond_with(status(200).set_body_string(html))
        .expect(times)
        .mount(server)
        .await;
    get("/assets/0-a.js")
        .respond_with(status(200).set_body_string("var nothing=1;"))
        .mount(server)
        .await;
    let js = format!(r#"x={{client_application_id:1,client_id:"{client_id}",env:"production"}}"#);
    get("/assets/55-b.js")
        .respond_with(status(200).set_body_string(js))
        .mount(server)
        .await;
}

fn track(id: u64, title: &str) -> Value {
    json!({ "id": id, "kind": "track", "title": title, "policy": "ALLOW", "user": { "id": 9, "username": "artist" } })
}

fn sc_track(raw: Value) -> ScTrack {
    serde_json::from_value::<models::Track>(raw).unwrap().into()
}

fn sc_playlist(raw: Value) -> ScPlaylist {
    serde_json::from_value::<models::Playlist>(raw)
        .unwrap()
        .into()
}

fn titles(tracks: &[ScTrack]) -> Vec<&str> {
    tracks.iter().map(|t| t.title.as_str()).collect()
}

#[tokio::test]
async fn discovers_client_id_from_web_app() {
    let server = MockServer::start().await;
    mount_web_app(&server, ID_A, 1).await;
    let client = Client::new(Config {
        client_id: None,
        ..config(&server)
    })
    .unwrap();
    assert_eq!(client.client_id().await.unwrap(), ID_A);
    assert_eq!(client.current_client_id().await.as_deref(), Some(ID_A));
}

/// Three pages of likes, the second one empty: SoundCloud drops unavailable tracks from a
/// page after paging.
#[tokio::test]
async fn follows_next_href_past_empty_pages_and_keeps_the_client_id() {
    let server = MockServer::start().await;
    let next = |cursor: &str| format!("{}/users/1/track_likes?offset={cursor}", server.uri());
    let pages = [
        (
            ("linked_partitioning", "1"),
            json!({
                "collection": [{ "created_at": "2024-03-01T00:00:00Z", "track": track(1, "one") }],
                "next_href": next("p2")
            }),
        ),
        (
            ("offset", "p2"),
            json!({ "collection": [], "next_href": next("p3") }),
        ),
        (
            ("offset", "p3"),
            json!({ "collection": [{ "track": track(3, "three") }], "next_href": null }),
        ),
    ];
    for ((key, value), body) in pages {
        get("/users/1/track_likes")
            .and(query_param(key, value))
            .and(query_param("client_id", ID_A))
            .respond_with(ok(body))
            .expect(1)
            .mount(&server)
            .await;
    }
    let likes = client(&server).track_likes(1, None).await.unwrap();
    let found: Vec<_> = likes.iter().map(|l| l.track.title.as_str()).collect();
    assert_eq!(found, ["one", "three"]);
    assert_eq!(likes[0].liked_at.as_deref(), Some("2024-03-01T00:00:00Z"));
}

#[tokio::test]
async fn max_stops_pagination_early() {
    let server = MockServer::start().await;
    get("/users/1/track_likes")
        .respond_with(ok(json!({
            "collection": [{ "track": track(1, "one") }, { "track": track(2, "two") }],
            "next_href": format!("{}/users/1/track_likes?offset=more", server.uri())
        })))
        .expect(1)
        .mount(&server)
        .await;
    let likes = client(&server).track_likes(1, Some(1)).await.unwrap();
    assert_eq!(likes.len(), 1);
}

#[tokio::test]
async fn endless_empty_pages_are_an_error_only_when_everything_was_wanted() {
    let server = MockServer::start().await;
    get("/users/1/track_likes")
        .respond_with(ok(json!({
            "collection": [],
            "next_href": format!("{}/users/1/track_likes?offset=again", server.uri())
        })))
        .expect(20)
        .mount(&server)
        .await;
    let client = client(&server);
    // An import would take the missing likes for removed ones.
    let err = client.track_likes(1, None).await.unwrap_err();
    assert!(matches!(err, Error::EndlessPages { .. }), "{err}");
    assert!(client.track_likes(1, Some(5)).await.unwrap().is_empty());
}

#[tokio::test]
async fn concurrent_requests_rediscover_a_rotated_client_id_once() {
    let server = MockServer::start().await;
    mount_web_app(&server, ID_B, 1).await;
    get("/tracks/1")
        .and(query_param("client_id", ID_A))
        .respond_with(status(401))
        .mount(&server)
        .await;
    get("/tracks/1")
        .and(query_param("client_id", ID_B))
        .respond_with(ok(track(1, "one")))
        .expect(5)
        .mount(&server)
        .await;
    let client = Arc::new(client(&server));
    let requests: Vec<_> = (0..5)
        .map(|_| {
            let client = client.clone();
            tokio::spawn(async move { client.track(1).await.unwrap() })
        })
        .collect();
    for request in requests {
        assert_eq!(request.await.unwrap().title, "one");
    }
    assert_eq!(client.current_client_id().await.as_deref(), Some(ID_B));
}

#[tokio::test]
async fn gives_up_after_one_rediscovery() {
    let server = MockServer::start().await;
    mount_web_app(&server, ID_B, 1).await;
    get("/playlists/7")
        .respond_with(status(403))
        .expect(2)
        .mount(&server)
        .await;
    let err = client(&server).playlist(7).await.unwrap_err();
    assert!(
        matches!(err, Error::Status { status, .. } if status.as_u16() == 403),
        "{err}"
    );
}

#[tokio::test]
async fn retries_after_rate_limit() {
    let server = MockServer::start().await;
    get("/playlists/7")
        .respond_with(status(429))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&server)
        .await;
    get("/playlists/7")
        .respond_with(ok(json!({ "id": 7, "title": "Set" })))
        .mount(&server)
        .await;
    assert_eq!(client(&server).playlist(7).await.unwrap().title, "Set");
}

#[tokio::test]
async fn retries_when_the_connection_breaks_inside_a_response() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    tokio::spawn(async move {
        for body in ["{\"id\":7", "{\"id\":7,\"title\":\"Set\"}"] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0; 4096]).await.unwrap();
            let response =
                format!("HTTP/1.1 200 OK\r\ncontent-length: 22\r\nconnection: close\r\n\r\n{body}");
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let client = Client::new(Config {
        api_base: base,
        client_id: Some(ID_A.into()),
        rate_limit: None,
        retry_base_delay: Duration::from_millis(5),
        ..Config::default()
    })
    .unwrap();
    assert_eq!(client.playlist(7).await.unwrap().title, "Set");
}

#[tokio::test]
async fn loads_missing_and_stub_playlist_tracks() {
    let server = MockServer::start().await;
    // Full playlist: first track complete, the rest stubs.
    get("/playlists/5")
        .respond_with(ok(json!({
            "id": 5, "title": "Crate", "track_count": 3,
            "tracks": [track(1, "one"), { "id": 2, "kind": "track", "policy": "ALLOW" }, { "id": 3, "kind": "track" }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    // Track 3 was deleted, so only track 2 comes back.
    get("/tracks")
        .and(query_param("ids", "2,3"))
        .respond_with(ok(json!([track(2, "two")])))
        .expect(1)
        .mount(&server)
        .await;
    // A compact playlist (as in a like) has no tracks at all.
    let playlist = sc_playlist(json!({ "id": 5, "title": "Crate", "track_count": 3 }));
    let tracks = client(&server).playlist_tracks(&playlist).await.unwrap();
    assert_eq!(titles(&tracks), ["one", "two", ""]);
    assert!(tracks[2].stub);
}

#[tokio::test]
async fn own_data_requires_a_session_token() {
    let server = MockServer::start().await;
    let client = client(&server);
    assert!(matches!(client.me().await, Err(Error::NotSignedIn)));
    assert!(matches!(
        client.feed(None, 10).await,
        Err(Error::NotSignedIn)
    ));
}

#[tokio::test]
async fn session_token_is_sent_to_the_api_only() {
    let server = MockServer::start().await;
    let elsewhere = MockServer::start().await;
    get("/users/1/followings")
        .respond_with(ok(json!({
            "collection": [], "next_href": format!("{}/more", elsewhere.uri())
        })))
        .mount(&server)
        .await;
    get("/more")
        .respond_with(ok(json!({ "collection": [] })))
        .mount(&elsewhere)
        .await;
    signed_in(&server).followings(1).await.unwrap();

    let sent = &server.received_requests().await.unwrap()[0].headers;
    assert_eq!(sent["authorization"], "OAuth secret-token");
    let sent = &elsewhere.received_requests().await.unwrap()[0].headers;
    assert!(!sent.contains_key("authorization"));
}

#[tokio::test]
async fn only_a_rejected_login_counts_as_not_working() {
    let server = MockServer::start().await;
    mount_web_app(&server, ID_A, 1).await;
    for (response, times) in [
        (status(401), 1),
        (status(403).insert_header("x-datadome", "protected"), 1),
        (ok(json!({ "id": 1, "username": "me" })), 1),
    ] {
        get("/me")
            .respond_with(response)
            .up_to_n_times(times)
            .mount(&server)
            .await;
    }
    let client = client(&server);
    assert!(client.account_of("token").await.unwrap().is_none());
    let err = client.account_of("token").await.unwrap_err();
    assert!(err.is_rate_limited() && !err.is_auth(), "{err}");
    let user = client.account_of("token").await.unwrap().unwrap();
    assert_eq!(user.username, "me");
}

#[tokio::test]
async fn saves_raw_responses_when_asked() {
    let server = MockServer::start().await;
    get("/playlists/7")
        .respond_with(status(200).set_body_string(r#"{"id":7}"#))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let client = Client::new(Config {
        raw_dump_dir: Some(dir.path().join("raw")),
        ..config(&server)
    })
    .unwrap();
    client.playlist(7).await.unwrap();
    let saved = std::fs::read_to_string(dir.path().join("raw/0000-playlists_7.json")).unwrap();
    assert_eq!(saved, r#"{"id":7}"#);
}

/// A track with these transcodings (preset, protocol, MIME type).
fn streamable(server: &MockServer, transcodings: &[(&str, &str, &str)]) -> Value {
    let transcodings: Vec<Value> = transcodings
        .iter()
        .map(|(preset, protocol, mime)| {
            json!({
                "url": format!("{}/media/77/{preset}/stream/{protocol}", server.uri()),
                "preset": preset, "snipped": false,
                "format": { "protocol": protocol, "mime_type": mime }
            })
        })
        .collect();
    json!({
        "id": 77, "kind": "track", "title": "Tune", "policy": "ALLOW",
        "track_authorization": "auth-token",
        "media": { "transcodings": transcodings }
    })
}

#[tokio::test]
async fn resolves_the_best_stream_url() {
    let server = MockServer::start().await;
    get("/media/77/aac_160k/stream/hls")
        .and(query_param("track_authorization", "auth-token"))
        .and(query_param("client_id", ID_A))
        .respond_with(ok(json!({
            "url": "https://cdn.example/aac_160k/playlist.m3u8?expires=1791568178&Signature=x"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let track = sc_track(streamable(
        &server,
        &[
            ("mp3_0_1", "progressive", MP3),
            ("aac_160k", "ctr-encrypted-hls", AAC),
            ("aac_160k", "hls", AAC),
        ],
    ));
    let stream = client(&server).stream(&track).await.unwrap();
    assert_eq!(stream.preset, "aac_160k");
    assert_eq!(stream.protocol, StreamProtocol::Hls);
    assert_eq!(stream.codec, StreamCodec::Aac);
    assert_eq!(stream.bitrate, Some(160));
    assert_eq!(stream.expires_at, Some(1_791_568_178));
}

#[tokio::test]
async fn falls_back_to_the_next_stream() {
    let server = MockServer::start().await;
    get("/media/77/aac_96k/stream/hls")
        .respond_with(status(404))
        .mount(&server)
        .await;
    get("/media/77/mp3_0_1/stream/progressive")
        .respond_with(ok(json!({ "url": "https://cdn.example/x.128.mp3" })))
        .mount(&server)
        .await;
    // A track known without its formats is loaded first.
    let full = streamable(
        &server,
        &[("aac_96k", "hls", AAC), ("mp3_0_1", "progressive", MP3)],
    );
    get("/tracks/77")
        .respond_with(ok(full))
        .expect(1)
        .mount(&server)
        .await;
    let track = sc_track(json!({ "id": 77 }));
    let stream = client(&server).stream(&track).await.unwrap();
    assert_eq!(stream.codec, StreamCodec::Mp3);
    assert_eq!(stream.url, "https://cdn.example/x.128.mp3");
    assert_eq!(stream.expires_at, None);
}

#[tokio::test]
async fn drm_only_tracks_have_no_playable_stream() {
    let server = MockServer::start().await;
    let drm = ("aac_160k", "cbc-encrypted-hls", AAC);
    for transcodings in [
        vec![drm],
        // Seen on label content: plain MP3 transcodings are listed but answer 404 (as the
        // mock server does).
        vec![
            drm,
            ("mp3_1_0", "hls", MP3),
            ("mp3_1_0", "progressive", MP3),
        ],
    ] {
        let track = sc_track(streamable(&server, &transcodings));
        let err = client(&server).stream(&track).await.unwrap_err();
        assert!(
            matches!(
                err,
                Error::NoPlayableStream {
                    encrypted_only: true,
                    ..
                }
            ),
            "{err}"
        );
    }
}

#[tokio::test]
async fn bot_protection_is_reported_without_rotating_the_client_id() {
    let server = MockServer::start().await;
    get("/users/1/track_likes")
        .respond_with(status(403).insert_header("x-datadome", "protected"))
        .expect(1)
        .mount(&server)
        .await;
    // The web app must not be fetched: this is not a client_id problem.
    mount_web_app(&server, ID_B, 0).await;
    let err = client(&server).track_likes(1, None).await.unwrap_err();
    assert!(matches!(err, Error::BotProtection { .. }), "{err}");
}

#[tokio::test]
async fn private_items_send_their_secret_tokens() {
    let server = MockServer::start().await;
    // Private playlist shared by link: the full playlist and its stub tracks need the token.
    get("/playlists/9")
        .and(query_param("secret_token", "s-PLAYLIST"))
        .respond_with(ok(json!({
            "id": 9, "title": "Private", "track_count": 2, "secret_token": "s-PLAYLIST",
            "tracks": [track(1, "one"), { "id": 2, "kind": "track" }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    get("/tracks")
        .and(query_param("ids", "2"))
        .and(query_param("playlistId", "9"))
        .and(query_param("playlistSecretToken", "s-PLAYLIST"))
        .respond_with(ok(json!([track(2, "two")])))
        .expect(1)
        .mount(&server)
        .await;
    // Private track: the stream request needs the track's token.
    get("/media/77/aac_160k/stream/hls")
        .and(query_param("secret_token", "s-TRACK"))
        .respond_with(ok(json!({ "url": "https://cdn.example/p.m3u8" })))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let playlist = sc_playlist(
        json!({ "id": 9, "title": "Private", "track_count": 2, "secret_token": "s-PLAYLIST" }),
    );
    let tracks = client.playlist_tracks(&playlist).await.unwrap();
    assert_eq!(titles(&tracks), ["one", "two"]);

    let mut private_track = streamable(&server, &[("aac_160k", "hls", AAC)]);
    private_track["secret_token"] = json!("s-TRACK");
    let stream = client.stream(&sc_track(private_track)).await.unwrap();
    assert_eq!(stream.url, "https://cdn.example/p.m3u8");
}

fn feed_item(kind: &str, at: &str, id: u64) -> Value {
    json!({ "type": kind, "created_at": at, "user": { "id": 5, "username": "Friend" }, "track": track(id, "t") })
}

#[tokio::test]
async fn feed_stops_at_known_items() {
    let server = MockServer::start().await;
    get("/stream")
        .respond_with(ok(json!({
            "collection": [
                feed_item("track", "2026-03-03T00:00:00Z", 3),
                feed_item("track-repost", "2026-03-02T00:00:00Z", 2),
                feed_item("track", "2026-03-01T00:00:00Z", 1),
                { "type": "something-new", "created_at": "2026-02-01T00:00:00Z" }
            ],
            "next_href": format!("{}/stream?offset=more", server.uri())
        })))
        .expect(2)
        .mount(&server)
        .await;
    let client = signed_in(&server);

    // Stops at the first item at or before `since`, without loading the next page.
    let items = client
        .feed(Some("2026-03-01T00:00:00Z"), 100)
        .await
        .unwrap();
    let ids: Vec<_> = items
        .iter()
        .map(|i| match &i.entry {
            ScFeedEntry::Track(t) => (t.id, i.repost),
            ScFeedEntry::Playlist(_) => unreachable!(),
        })
        .collect();
    assert_eq!(ids, [(3, false), (2, true)]);
    assert_eq!(items[1].by.as_ref().unwrap().username, "Friend");

    // `max` stops too; kinds ScDJ doesn't know are left out.
    let items = client.feed(None, 4).await.unwrap();
    assert_eq!(items.len(), 3);
}

#[tokio::test]
async fn lists_followings_and_uploads() {
    let server = MockServer::start().await;
    get("/users/1/followings")
        .respond_with(ok(json!({
            "collection": [{ "id": 5, "username": "Friend" }, { "id": 6, "username": "Label" }],
            "next_href": null
        })))
        .mount(&server)
        .await;
    get("/users/5/tracks")
        .and(query_param("limit", "2"))
        .respond_with(ok(json!({
            "collection": [track(8, "eight"), track(7, "seven")],
            "next_href": format!("{}/users/5/tracks?offset=more", server.uri())
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = client(&server);
    assert_eq!(client.followings(1).await.unwrap().len(), 2);
    let uploads = client.user_tracks(5, Some(2)).await.unwrap();
    assert_eq!(titles(&uploads), ["eight", "seven"]);
}

#[tokio::test]
async fn uploads_read_only_the_first_pages() {
    let server = MockServer::start().await;
    // Hidden uploads filtered out: empty page after empty page.
    get("/users/5/tracks")
        .respond_with(ok(json!({
            "collection": [],
            "next_href": format!("{}/users/5/tracks?offset=more", server.uri())
        })))
        .expect(3)
        .mount(&server)
        .await;
    let uploads = client(&server).user_tracks(5, Some(10)).await.unwrap();
    assert!(uploads.is_empty());
}

#[tokio::test]
async fn searches_tracks_people_and_playlists() {
    let server = MockServer::start().await;
    get("/search/tracks")
        .and(query_param("q", "hard techno"))
        .and(query_param("offset", "50"))
        .and(query_param("limit", "50"))
        .respond_with(ok(json!({
            "collection": [track(1, "One"), track(2, "Two")],
            "next_href": format!("{}/search/tracks?offset=100", server.uri()),
        })))
        .expect(1)
        .mount(&server)
        .await;
    get("/search/users")
        .respond_with(ok(json!({
            "collection": [{ "id": 7, "kind": "user", "username": "DJ", "followers_count": 12 }],
            "next_href": null,
        })))
        .mount(&server)
        .await;
    get("/search/playlists")
        .respond_with(ok(json!({
            "collection": [{ "id": 9, "kind": "playlist", "title": "Set", "track_count": 3 }],
        })))
        .mount(&server)
        .await;

    let client = client(&server);
    let page = client.search_tracks("hard techno", 50, 50).await.unwrap();
    assert_eq!(titles(&page.items), ["One", "Two"]);
    assert!(page.more);
    let users = client.search_users("dj", 20).await.unwrap();
    assert_eq!(
        (users[0].username.as_str(), users[0].followers_count),
        ("DJ", Some(12))
    );
    let playlists = client.search_playlists("set", 20).await.unwrap();
    assert_eq!(
        (playlists[0].title.as_str(), playlists[0].track_count),
        ("Set", 3)
    );
}

#[tokio::test]
async fn resolves_links_to_their_kind() {
    let server = MockServer::start().await;
    let profile = format!("{}/someone", server.uri());
    for (url, body) in [
        ("https://soundcloud.com/a/b", track(5, "Tune")),
        (
            profile.as_str(),
            json!({ "id": 6, "kind": "user", "username": "A" }),
        ),
        (
            "https://soundcloud.com/a/sets/s",
            json!({ "id": 8, "kind": "playlist", "title": "S" }),
        ),
        (
            "https://soundcloud.com/a/likes",
            json!({ "kind": "something-else" }),
        ),
    ] {
        get("/resolve")
            .and(query_param("url", url))
            .respond_with(ok(body))
            .mount(&server)
            .await;
    }
    let client = client(&server);
    let track = client.resolve_track("https://soundcloud.com/a/b").await;
    assert_eq!(track.unwrap().title, "Tune");
    assert_eq!(client.resolve_user("someone").await.unwrap().username, "A");
    assert!(matches!(
        client.resolve_url(" https://soundcloud.com/a/sets/s ").await.unwrap(),
        ScResolved::Playlist(p) if p.title == "S"
    ));
    let err = client.resolve_track(&profile).await.unwrap_err();
    assert!(
        matches!(err, Error::UnexpectedKind { ref kind, expected: "track", .. } if kind == "user"),
        "{err}"
    );
    assert!(matches!(
        client.resolve_url("https://soundcloud.com/a/likes").await,
        Err(Error::UnexpectedKind { .. })
    ));
}

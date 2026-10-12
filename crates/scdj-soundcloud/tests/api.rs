//! Client behaviour against a local mock of SoundCloud (no network access needed).

use std::time::Duration;

use scdj_soundcloud::{
    Client, Config, Error, ScFeedEntry, ScPlaylist, ScResolved, ScTrack, SoundCloudSource,
};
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
        rate_limit: None,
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
    let likes = client.track_likes_raw(1, None).await.unwrap();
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
    assert_eq!(client.track_likes_raw(1, Some(1)).await.unwrap().len(), 1);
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
        .track_likes_raw(1, None)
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
    assert!(client.track_likes_raw(1, None).await.unwrap().is_empty());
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
    let user = client.resolve_user_raw("someone").await.unwrap();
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
    let err = client.playlist_raw(7).await.unwrap_err();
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
    assert_eq!(client.playlist_raw(7).await.unwrap().title(), "Set");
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
    let err = client.resolve_user_raw("someone").await.unwrap_err();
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
    let mut playlist: scdj_soundcloud::models::Playlist =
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
    assert!(matches!(client.me_raw().await, Err(Error::NotSignedIn)));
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
    assert_eq!(client.me_raw().await.unwrap().username(), "me");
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
    client.playlist_raw(7).await.unwrap();
    let saved = std::fs::read_to_string(dir.join("0000-playlists_7.json")).unwrap();
    assert_eq!(saved, r#"{"id":7}"#);
    std::fs::remove_dir_all(dir).unwrap();
}

fn streamable_track(
    server: &MockServer,
    transcodings: serde_json::Value,
) -> scdj_soundcloud::models::Track {
    let _ = server;
    serde_json::from_value(json!({
        "id": 77, "kind": "track", "title": "Tune", "policy": "ALLOW",
        "track_authorization": "auth-token",
        "media": { "transcodings": transcodings }
    }))
    .unwrap()
}

fn transcoding(server: &MockServer, preset: &str, protocol: &str, mime: &str) -> serde_json::Value {
    json!({
        "url": format!("{}/media/77/{preset}/stream/{protocol}", server.uri()),
        "preset": preset, "snipped": false,
        "format": { "protocol": protocol, "mime_type": mime }
    })
}

#[tokio::test]
async fn resolves_the_best_stream_url() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/media/77/aac_160k/stream/hls"))
        .and(query_param("track_authorization", "auth-token"))
        .and(query_param("client_id", ID_A))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "url": "https://cdn.example/aac_160k/playlist.m3u8?expires=1791568178&Signature=x"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let track = streamable_track(
        &server,
        json!([
            transcoding(&server, "mp3_0_1", "progressive", "audio/mpeg"),
            transcoding(
                &server,
                "aac_160k",
                "ctr-encrypted-hls",
                "audio/mp4; codecs=\"mp4a.40.2\""
            ),
            transcoding(
                &server,
                "aac_160k",
                "hls",
                "audio/mp4; codecs=\"mp4a.40.2\""
            ),
        ]),
    );
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let stream = client.stream_raw(&track).await.unwrap();
    assert_eq!(stream.preset, "aac_160k");
    assert_eq!(stream.protocol, scdj_soundcloud::StreamProtocol::Hls);
    assert_eq!(stream.codec, scdj_soundcloud::StreamCodec::Aac);
    assert_eq!(stream.bitrate, Some(160));
    assert_eq!(stream.expires_at, Some(1_791_568_178));
}

#[tokio::test]
async fn falls_back_to_the_next_stream() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/media/77/aac_96k/stream/hls"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/media/77/mp3_0_1/stream/progressive"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "url": "https://cdn.example/x.128.mp3" })),
        )
        .mount(&server)
        .await;
    let track = streamable_track(
        &server,
        json!([
            transcoding(&server, "aac_96k", "hls", "audio/mp4; codecs=\"mp4a.40.2\""),
            transcoding(&server, "mp3_0_1", "progressive", "audio/mpeg"),
        ]),
    );
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let stream = client.stream_raw(&track).await.unwrap();
    assert_eq!(stream.codec, scdj_soundcloud::StreamCodec::Mp3);
    assert_eq!(stream.url, "https://cdn.example/x.128.mp3");
    assert_eq!(stream.expires_at, None);
}

#[tokio::test]
async fn drm_only_tracks_have_no_playable_stream() {
    let server = MockServer::start().await;
    let track = streamable_track(
        &server,
        json!([transcoding(
            &server,
            "aac_160k",
            "cbc-encrypted-hls",
            "audio/mp4; codecs=\"mp4a.40.2\""
        )]),
    );
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let err = client.stream_raw(&track).await.unwrap_err();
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
    assert!(err.to_string().contains("DRM"));
}

#[tokio::test]
async fn listed_mp3_that_404s_next_to_drm_means_drm_only() {
    // Seen on label content: plain MP3 transcodings are listed but answer 404.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/media/77/mp3_1_0/stream/progressive"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/media/77/mp3_1_0/stream/hls"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let track = streamable_track(
        &server,
        json!([
            transcoding(
                &server,
                "aac_160k",
                "cbc-encrypted-hls",
                "audio/mp4; codecs=\"mp4a.40.2\""
            ),
            transcoding(&server, "mp3_1_0", "hls", "audio/mpeg"),
            transcoding(&server, "mp3_1_0", "progressive", "audio/mpeg"),
        ]),
    );
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let err = client.stream_raw(&track).await.unwrap_err();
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

#[tokio::test]
async fn bot_protection_is_reported_without_rotating_the_client_id() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/1/track_likes"))
        .respond_with(ResponseTemplate::new(403).insert_header("x-datadome", "protected"))
        .expect(1)
        .mount(&server)
        .await;
    // The web app must not be fetched: this is not a client_id problem.
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let err = client.track_likes_raw(1, None).await.unwrap_err();
    assert!(matches!(err, Error::BotProtection { .. }), "{err}");
}

#[tokio::test]
async fn private_items_send_their_secret_tokens() {
    let server = MockServer::start().await;
    // Private playlist shared by link: the full playlist and its stub tracks need the token.
    Mock::given(method("GET"))
        .and(path("/playlists/9"))
        .and(query_param("secret_token", "s-PLAYLIST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 9, "title": "Private", "track_count": 2, "secret_token": "s-PLAYLIST",
            "tracks": [track(1, "one"), { "id": 2, "kind": "track" }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/tracks"))
        .and(query_param("ids", "2"))
        .and(query_param("playlistId", "9"))
        .and(query_param("playlistSecretToken", "s-PLAYLIST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([track(2, "two")])))
        .expect(1)
        .mount(&server)
        .await;
    // Private track: the stream request needs the track's token.
    Mock::given(method("GET"))
        .and(path("/media/77/aac_160k/stream/hls"))
        .and(query_param("secret_token", "s-TRACK"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "url": "https://cdn.example/p.m3u8" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    // Through the `SoundCloudSource` trait: the secret tokens survive the conversion
    // to the domain types.
    let raw: scdj_soundcloud::models::Playlist = serde_json::from_value(
        json!({ "id": 9, "title": "Private", "track_count": 2, "secret_token": "s-PLAYLIST" }),
    )
    .unwrap();
    let playlist = ScPlaylist::from(raw);
    let tracks = client.playlist_tracks(&playlist).await.unwrap();
    let titles: Vec<_> = tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["one", "two"]);

    let mut private_track = streamable_track(
        &server,
        json!([transcoding(
            &server,
            "aac_160k",
            "hls",
            "audio/mp4; codecs=\"mp4a.40.2\""
        )]),
    );
    private_track.secret_token = Some("s-TRACK".into());
    assert_eq!(
        client
            .stream(&ScTrack::from(private_track))
            .await
            .unwrap()
            .url,
        "https://cdn.example/p.m3u8"
    );
}

fn feed_item(kind: &str, at: &str, id: u64) -> serde_json::Value {
    json!({ "type": kind, "created_at": at, "user": { "id": 5, "username": "Friend" }, "track": track(id, "t") })
}

#[tokio::test]
async fn feed_stops_at_known_items() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/stream"))
        .and(wiremock::matchers::header(
            "authorization",
            "OAuth secret-token",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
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
    let mut cfg = config(&server, Some(ID_A));
    cfg.oauth_token = Some("secret-token".into());
    let client = Client::new(cfg).unwrap();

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
async fn feed_requires_a_session_token() {
    let server = MockServer::start().await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    assert!(matches!(
        client.feed(None, 10).await,
        Err(Error::NotSignedIn)
    ));
}

#[tokio::test]
async fn lists_followings_and_uploads() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/1/followings"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [{ "id": 5, "username": "Friend" }, { "id": 6, "username": "Label" }],
            "next_href": null
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/users/5/tracks"))
        .and(query_param("limit", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [track(8, "eight"), track(7, "seven")],
            "next_href": format!("{}/users/5/tracks?offset=more", server.uri())
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let followings = client.followings(1).await.unwrap();
    assert_eq!(followings.len(), 2);
    let uploads = client.user_tracks(5, Some(2)).await.unwrap();
    let titles: Vec<_> = uploads.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["eight", "seven"]);
}

#[tokio::test]
async fn uploads_read_only_the_first_pages() {
    let server = MockServer::start().await;
    // Hidden uploads filtered out: empty page after empty page.
    Mock::given(method("GET"))
        .and(path("/users/5/tracks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [],
            "next_href": format!("{}/users/5/tracks?offset=more", server.uri())
        })))
        .expect(3)
        .mount(&server)
        .await;
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    assert!(client.user_tracks(5, Some(10)).await.unwrap().is_empty());
}

#[tokio::test]
async fn searches_tracks_people_and_playlists() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search/tracks"))
        .and(query_param("q", "hard techno"))
        .and(query_param("offset", "50"))
        .and(query_param("limit", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [track(1, "One"), track(2, "Two")],
            "next_href": format!("{}/search/tracks?offset=100", server.uri()),
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/search/users"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [{ "id": 7, "kind": "user", "username": "DJ", "followers_count": 12 }],
            "next_href": null,
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/search/playlists"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "collection": [{ "id": 9, "kind": "playlist", "title": "Set", "track_count": 3 }],
        })))
        .mount(&server)
        .await;

    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    let page = client.search_tracks("hard techno", 50, 50).await.unwrap();
    let titles: Vec<_> = page.items.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["One", "Two"]);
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
async fn resolves_pasted_links_to_their_kind() {
    let server = MockServer::start().await;
    for (url, body) in [
        ("https://soundcloud.com/a/b", track(5, "Tune")),
        (
            "https://soundcloud.com/a",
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
        Mock::given(method("GET"))
            .and(path("/resolve"))
            .and(query_param("url", url))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    let client = Client::new(config(&server, Some(ID_A))).unwrap();
    assert!(matches!(
        client.resolve_url("https://soundcloud.com/a/b").await.unwrap(),
        ScResolved::Track(t) if t.title == "Tune"
    ));
    assert!(matches!(
        client.resolve_url("https://soundcloud.com/a").await.unwrap(),
        ScResolved::User(u) if u.username == "A"
    ));
    assert!(matches!(
        client.resolve_url(" https://soundcloud.com/a/sets/s ").await.unwrap(),
        ScResolved::Playlist(p) if p.title == "S"
    ));
    assert!(matches!(
        client.resolve_url("https://soundcloud.com/a/likes").await,
        Err(Error::UnexpectedKind { .. })
    ));
}

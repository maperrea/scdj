//! Searching, with results recorded from youtube.com (`fixtures/youtube/`, trimmed).

use scdj_youtube::{Client, Error};
use url::Url;
use wiremock::matchers::{header, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A client whose results page has the recorded data of `name` for the filter `sp`.
async fn client(server: &MockServer, sp: &str, name: &str) -> Client {
    let file = format!(
        "{}/../../fixtures/youtube/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let data = std::fs::read_to_string(file).unwrap();
    let page = format!("<html><script>var ytInitialData = {data};</script></html>");
    Mock::given(path("/results"))
        .and(query_param("search_query", "justice & co"))
        .and(query_param("sp", sp))
        .and(header("cookie", "SOCS=CAI"))
        .respond_with(ResponseTemplate::new(200).set_body_string(page))
        .mount(server)
        .await;
    client_of(server)
}

fn client_of(server: &MockServer) -> Client {
    let url = Url::parse(&format!("{}/results", server.uri())).unwrap();
    Client::with_results_url(reqwest::Client::new(), url)
}

#[tokio::test]
async fn finds_videos() {
    let server = MockServer::start().await;
    let client = client(&server, "EgIQAQ==", "videos").await;
    let videos = client.search_videos("justice & co").await.unwrap();
    assert_eq!(videos.len(), 3);
    let first = &videos[0];
    assert_eq!(first.url(), "https://www.youtube.com/watch?v=5dPwBWvmcbQ");
    assert!(first.title.starts_with("Justice - Flower In A Hurricane"));
    assert_eq!(first.channel, "Justice");
    assert_eq!(first.duration_ms, Some(225_000));
    let thumbnail = first.thumbnail_url.as_deref().unwrap();
    assert!(thumbnail.starts_with("https://i.ytimg.com/"));
}

#[tokio::test]
async fn finds_channels() {
    let server = MockServer::start().await;
    let client = client(&server, "EgIQAg==", "channels").await;
    let channels = client.search_channels("justice & co").await.unwrap();
    assert_eq!(channels.len(), 3);
    assert_eq!(channels[0].url, "https://www.youtube.com/@Justice");
    assert_eq!(channels[0].subscribers, Some(655_000));
    // A channel without a handle or a subscriber count.
    assert!(
        channels[1]
            .url
            .starts_with("https://www.youtube.com/channel/UC")
    );
    assert_eq!(channels[1].subscribers, None);
    for channel in &channels {
        assert!(
            channel
                .avatar_url
                .as_deref()
                .unwrap()
                .starts_with("https://")
        );
    }
}

#[tokio::test]
async fn finds_playlists() {
    let server = MockServer::start().await;
    let client = client(&server, "EgIQAw==", "playlists").await;
    let playlists = client.search_playlists("justice & co").await.unwrap();
    assert_eq!(playlists.len(), 3);
    assert_eq!(playlists[0].channel.as_deref(), Some("Justice"));
    assert_eq!(playlists[0].video_count, 54);
    assert!(playlists[0].url().contains("playlist?list=PL"));
    assert!(playlists[0].thumbnail_url.is_some());
}

#[tokio::test]
async fn an_unknown_page_and_a_refusal_are_errors() {
    let server = MockServer::start().await;
    Mock::given(query_param("search_query", "changed"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
        .mount(&server)
        .await;
    Mock::given(query_param("search_query", "refused"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    let client = client_of(&server);
    let changed = client.search_videos("changed").await.unwrap_err();
    assert!(matches!(changed, Error::Layout));
    let refused = client.search_videos("refused").await.unwrap_err();
    assert!(matches!(refused, Error::Status(status) if status == 429));
}

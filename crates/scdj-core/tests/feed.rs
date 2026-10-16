//! The feed: fetching new tracks through a `SoundCloudSource` (a fake one here), in
//! both modes, and saving them with their "seen" state.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use scdj_core::feed::{
    ACCOUNTS_PER_FETCH, FeedMode, FeedSnapshot, FeedState, FollowingsPoll, fetch_feed,
};
use scdj_core::import::AccountSnapshot;
use scdj_core::{Library, TrackScope, setting_keys};
use scdj_soundcloud::models;
use scdj_soundcloud::{
    Result as ScResult, ScFeedEntry, ScFeedItem, ScPlaylist, ScPlaylistLike, ScResolved,
    ScSearchPage, ScTrack, ScTrackLike, ScUser, SoundCloudSource, StreamInfo,
};
use serde_json::json;

/// 2026-10-11T13:05:09Z; the feed looks back 90 days, to 2026-07-13T13:05:09Z.
const NOW: i64 = 1_791_723_909_000;
const HOUR: i64 = 60 * 60 * 1000;

fn user(id: u64, name: &str) -> ScUser {
    ScUser {
        id,
        username: name.into(),
        ..Default::default()
    }
}

fn track(id: u64, title: &str) -> ScTrack {
    uploaded(id, title, "2026-10-01T00:00:00Z")
}

/// A track published at `date`.
fn uploaded(id: u64, title: &str, date: &str) -> ScTrack {
    serde_json::from_value::<models::Track>(json!({
        "id": id, "title": title, "policy": "ALLOW", "duration": 300_000,
        "created_at": "2026-01-01T00:00:00Z", "display_date": date,
        "user": { "id": 1, "username": "Uploader" }
    }))
    .unwrap()
    .into()
}

fn stub(id: u64) -> ScTrack {
    serde_json::from_value::<models::Track>(json!({ "id": id, "kind": "track" }))
        .unwrap()
        .into()
}

fn playlist(id: u64, track_count: u64, tracks: Vec<ScTrack>) -> ScPlaylist {
    let raw = json!({ "id": id, "title": "Release", "track_count": track_count });
    let mut playlist = ScPlaylist::from(serde_json::from_value::<models::Playlist>(raw).unwrap());
    playlist.tracks = tracks;
    playlist
}

fn post(at: &str, by: &str, track: ScTrack) -> ScFeedItem {
    ScFeedItem {
        created_at: Some(at.into()),
        repost: false,
        by: Some(user(5, by)),
        entry: ScFeedEntry::Track(track),
    }
}

fn repost(at: &str, by: &str, track: ScTrack) -> ScFeedItem {
    ScFeedItem {
        repost: true,
        ..post(at, by, track)
    }
}

/// A `SoundCloudSource` with a canned feed and followed accounts.
#[derive(Default)]
struct FakeSource {
    /// Newest first.
    feed: Vec<ScFeedItem>,
    feed_requests: Mutex<Vec<(Option<String>, usize)>>,
    full_playlists: HashMap<u64, Vec<ScTrack>>,
    playlist_requests: Mutex<Vec<u64>>,
    followings: Vec<u64>,
    followings_requests: Mutex<usize>,
    uploads: HashMap<u64, Vec<ScTrack>>,
    upload_requests: Mutex<Vec<u64>>,
}

#[async_trait]
impl SoundCloudSource for FakeSource {
    fn is_signed_in(&self) -> bool {
        true
    }
    async fn me(&self) -> ScResult<ScUser> {
        Ok(user(42, "Suske"))
    }
    async fn resolve_user(&self, _: &str) -> ScResult<ScUser> {
        unimplemented!()
    }
    async fn resolve_track(&self, _: &str) -> ScResult<ScTrack> {
        unimplemented!()
    }
    async fn track(&self, _: u64) -> ScResult<ScTrack> {
        unimplemented!()
    }
    async fn tracks(&self, _: &[u64]) -> ScResult<Vec<ScTrack>> {
        unimplemented!()
    }
    async fn track_likes(&self, _: u64, _: Option<usize>) -> ScResult<Vec<ScTrackLike>> {
        unimplemented!()
    }
    async fn playlist_likes(&self, _: u64) -> ScResult<Vec<ScPlaylistLike>> {
        unimplemented!()
    }
    async fn playlist(&self, _: u64) -> ScResult<ScPlaylist> {
        unimplemented!()
    }
    async fn user_playlists(&self, _: u64) -> ScResult<Vec<ScPlaylist>> {
        unimplemented!()
    }
    async fn playlist_tracks(&self, playlist: &ScPlaylist) -> ScResult<Vec<ScTrack>> {
        self.playlist_requests.lock().unwrap().push(playlist.id);
        Ok(self.full_playlists[&playlist.id].clone())
    }
    async fn feed(&self, since: Option<&str>, max: usize) -> ScResult<Vec<ScFeedItem>> {
        self.feed_requests
            .lock()
            .unwrap()
            .push((since.map(str::to_string), max));
        Ok(self
            .feed
            .iter()
            .take_while(|i| since.is_none_or(|s| i.created_at.as_deref().unwrap() > s))
            .take(max)
            .cloned()
            .collect())
    }
    async fn followings(&self, user_id: u64) -> ScResult<Vec<ScUser>> {
        assert_eq!(user_id, 42);
        *self.followings_requests.lock().unwrap() += 1;
        Ok(self.followings.iter().map(|&id| user(id, "x")).collect())
    }
    async fn user_tracks(&self, user_id: u64, max: Option<usize>) -> ScResult<Vec<ScTrack>> {
        self.upload_requests.lock().unwrap().push(user_id);
        let uploads = self.uploads.get(&user_id).cloned().unwrap_or_default();
        Ok(uploads
            .into_iter()
            .take(max.unwrap_or(usize::MAX))
            .collect())
    }
    async fn search_tracks(&self, _: &str, _: usize, _: usize) -> ScResult<ScSearchPage<ScTrack>> {
        unimplemented!()
    }
    async fn search_users(&self, _: &str, _: usize) -> ScResult<Vec<ScUser>> {
        unimplemented!()
    }
    async fn search_playlists(&self, _: &str, _: usize) -> ScResult<Vec<ScPlaylist>> {
        unimplemented!()
    }
    async fn resolve_url(&self, _: &str) -> ScResult<ScResolved> {
        unimplemented!()
    }
    async fn stream(&self, _: &ScTrack) -> ScResult<StreamInfo> {
        unimplemented!()
    }
    async fn download_url(&self, _: &ScTrack) -> ScResult<String> {
        unimplemented!()
    }
}

async fn fetch(source: &FakeSource, mode: FeedMode, known: &FeedState, now: i64) -> FeedSnapshot {
    fetch_feed(source, &user(42, "Suske"), mode, known, now, &|_| {})
        .await
        .unwrap()
}

fn titles(lib: &Library, unseen_only: bool) -> Vec<String> {
    lib.feed(unseen_only, 100)
        .unwrap()
        .iter()
        .map(|(t, _)| t.title().to_string())
        .collect()
}

#[tokio::test]
async fn fills_from_the_signed_in_feed() {
    let source = FakeSource {
        feed: vec![
            repost(
                "2026-10-10T00:00:00Z",
                "Friend",
                track(1, "Posted and reposted"),
            ),
            post("2026-10-09T00:00:00Z", "Label", track(2, "Only posted")),
            repost("2026-10-08T00:00:00Z", "Friend", track(3, "Only reposted")),
            post(
                "2026-10-07T00:00:00Z",
                "Artist",
                track(1, "Posted and reposted"),
            ),
            // An EP listed with a stub: its tracks are loaded.
            ScFeedItem {
                entry: ScFeedEntry::Playlist(playlist(70, 2, vec![track(4, "EP 1"), stub(5)])),
                ..post("2026-10-06T00:00:00Z", "Label", track(0, ""))
            },
            // A long playlist: left out.
            ScFeedItem {
                entry: ScFeedEntry::Playlist(playlist(71, 120, vec![track(6, "Old")])),
                ..repost("2026-10-05T00:00:00Z", "Friend", track(0, ""))
            },
            post("2026-10-04T00:00:00Z", "Artist", stub(7)),
        ],
        full_playlists: HashMap::from([(70, vec![track(4, "EP 1"), track(5, "EP 2")])]),
        ..Default::default()
    };
    let mut lib = Library::open_in_memory().unwrap();
    let known = lib.feed_state().unwrap();
    let snap = fetch(&source, FeedMode::SignedIn, &known, NOW).await;
    // The first time: the last 90 days, at most 200 items.
    assert_eq!(
        *source.feed_requests.lock().unwrap(),
        [(Some("2026-07-13T13:05:09Z".to_string()), 200)]
    );
    assert_eq!(*source.playlist_requests.lock().unwrap(), [70]);

    let summary = lib.import_feed(&snap).unwrap();
    assert_eq!((summary.new_items, summary.unseen), (5, 5));
    assert_eq!(summary.added_to_library, 0);
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        0,
        "feed tracks stay out of the library"
    );
    assert_eq!(
        titles(&lib, true),
        [
            "Posted and reposted",
            "Only posted",
            "Only reposted",
            "EP 2",
            "EP 1"
        ]
    );
    let feed = lib.feed(true, 100).unwrap();
    let entry = |title: &str| {
        feed.iter()
            .find(|(t, _)| t.title() == title)
            .map(|(_, e)| e.clone())
            .unwrap()
    };
    assert_eq!(
        entry("Posted and reposted").reposted_by,
        None,
        "posted by someone followed"
    );
    assert_eq!(
        entry("Posted and reposted").posted_at.as_deref(),
        Some("2026-10-10T00:00:00Z")
    );
    assert_eq!(
        entry("Only reposted").reposted_by.as_deref(),
        Some("Friend")
    );
    assert!(!entry("EP 1").seen);

    // The same items again: nothing is written.
    let logged = lib.changes_since(0, 1000).unwrap().len();
    let again = lib.import_feed(&snap).unwrap();
    assert_eq!(again.new_items, 0);
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), logged);

    // Next time, only what's newer than the newest item.
    let known = lib.feed_state().unwrap();
    assert_eq!(known.newest.as_deref(), Some("2026-10-10T00:00:00Z"));
    fetch(&source, FeedMode::SignedIn, &known, NOW).await;
    assert_eq!(
        source.feed_requests.lock().unwrap()[1],
        (Some("2026-10-10T00:00:00Z".to_string()), 500)
    );
}

#[tokio::test]
async fn remembers_what_was_seen() {
    let mut lib = Library::open_in_memory().unwrap();
    let source = FakeSource {
        feed: vec![
            post("2026-10-09T00:00:00Z", "Label", track(2, "Two")),
            post("2026-10-08T00:00:00Z", "Label", track(1, "One")),
        ],
        ..Default::default()
    };
    let snap = fetch(&source, FeedMode::SignedIn, &FeedState::default(), NOW).await;
    lib.import_feed(&snap).unwrap();

    lib.mark_feed_seen(&[1], true).unwrap();
    assert_eq!(titles(&lib, true), ["Two"]);
    assert_eq!(titles(&lib, false), ["Two", "One"]);
    assert_eq!(lib.feed_unseen_count().unwrap(), 1);
    assert!(lib.feed(false, 10).unwrap()[1].1.seen);

    // No change, or not in the feed: nothing is written.
    let logged = lib.changes_since(0, 1000).unwrap().len();
    lib.mark_feed_seen(&[1, 999], true).unwrap();
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), logged);

    // A repost of a track already seen doesn't bring it back.
    let later = FakeSource {
        feed: vec![repost("2026-10-10T00:00:00Z", "Friend", track(1, "One"))],
        ..Default::default()
    };
    let snap = fetch(&later, FeedMode::SignedIn, &lib.feed_state().unwrap(), NOW).await;
    let summary = lib.import_feed(&snap).unwrap();
    assert_eq!((summary.new_items, summary.unseen), (0, 1));
    assert_eq!(titles(&lib, true), ["Two"]);

    // New again.
    lib.mark_feed_seen(&[1], false).unwrap();
    assert_eq!(titles(&lib, true), ["One", "Two"]);
}

#[tokio::test]
async fn checks_followed_accounts_in_rotation() {
    let followings: Vec<u64> = (100..112).collect();
    let mut uploads = HashMap::new();
    uploads.insert(
        100,
        vec![
            uploaded(1, "New", "2026-10-01T00:00:00Z"),
            uploaded(2, "Too old", "2026-01-01T00:00:00Z"),
        ],
    );
    uploads.insert(
        111,
        vec![uploaded(3, "Last account", "2026-09-01T00:00:00Z")],
    );
    let source = FakeSource {
        followings,
        uploads,
        ..Default::default()
    };
    let mut lib = Library::open_in_memory().unwrap();

    // First: the followed accounts are listed, then the first 10 are checked.
    let snap = fetch(&source, FeedMode::Profile, &lib.feed_state().unwrap(), NOW).await;
    assert_eq!(*source.followings_requests.lock().unwrap(), 1);
    assert_eq!(
        *source.upload_requests.lock().unwrap(),
        (100..100 + ACCOUNTS_PER_FETCH as u64).collect::<Vec<_>>()
    );
    lib.import_feed(&snap).unwrap();
    assert_eq!(
        titles(&lib, true),
        ["New"],
        "uploads older than 90 days are left out"
    );
    let poll = lib
        .setting(&setting_keys::FEED_FOLLOWINGS_POLL)
        .unwrap()
        .unwrap();
    assert_eq!((poll.next, poll.listed_at), (10, NOW));

    // Then the rest; nothing is listed again.
    source.upload_requests.lock().unwrap().clear();
    let snap = fetch(&source, FeedMode::Profile, &lib.feed_state().unwrap(), NOW).await;
    assert_eq!(*source.upload_requests.lock().unwrap(), [110, 111]);
    lib.import_feed(&snap).unwrap();
    assert_eq!(titles(&lib, true), ["New", "Last account"]);

    // A new round starts from the top, with the same list while it's fresh…
    source.upload_requests.lock().unwrap().clear();
    let snap = fetch(
        &source,
        FeedMode::Profile,
        &lib.feed_state().unwrap(),
        NOW + HOUR,
    )
    .await;
    assert_eq!(*source.followings_requests.lock().unwrap(), 1);
    assert_eq!(source.upload_requests.lock().unwrap()[0], 100);
    let summary = lib.import_feed(&snap).unwrap();
    assert_eq!(summary.new_items, 0, "already in the feed");

    // …and a fresh list later.
    let known = FeedState {
        poll: FollowingsPoll {
            next: 12,
            ..lib.feed_state().unwrap().poll
        },
        ..lib.feed_state().unwrap()
    };
    fetch(&source, FeedMode::Profile, &known, NOW + 7 * HOUR).await;
    assert_eq!(*source.followings_requests.lock().unwrap(), 2);
}

#[tokio::test]
async fn feed_tracks_join_the_library_when_added_or_liked() {
    let mut lib = Library::open_in_memory().unwrap();
    let source = FakeSource {
        feed: vec![
            post("2026-10-09T00:00:00Z", "Label", track(3, "Three")),
            post("2026-10-08T00:00:00Z", "Label", track(2, "Two")),
            post("2026-10-07T00:00:00Z", "Label", track(1, "One")),
        ],
        ..Default::default()
    };
    let snap = fetch(&source, FeedMode::SignedIn, &FeedState::default(), NOW).await;
    lib.import_feed(&snap).unwrap();
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        0
    );
    assert!(
        lib.feed(false, 10)
            .unwrap()
            .iter()
            .all(|(t, _)| !t.in_library)
    );

    // Added from the feed.
    assert_eq!(lib.add_to_library(&[1]).unwrap(), 1);
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        1
    );
    let logged = lib.changes_since(0, 1000).unwrap().len();
    assert_eq!(
        lib.add_to_library(&[1, 999]).unwrap(),
        0,
        "already in, or unknown"
    );
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), logged);

    // Liked on SoundCloud: in the library with the next import.
    lib.import(&AccountSnapshot {
        account: user(42, "Suske"),
        likes: vec![ScTrackLike {
            liked_at: Some("2026-10-10T00:00:00Z".into()),
            track: track(2, "Two"),
        }],
        likes_complete: true,
        own_playlists: Vec::new(),
        liked_playlists: Vec::new(),
        unchanged_playlists: HashSet::new(),
    })
    .unwrap();
    let library: Vec<_> = lib
        .tracks(None, TrackScope::All, &Default::default(), None, 0, 10)
        .unwrap()
        .iter()
        .map(|t| t.title().to_string())
        .collect();
    assert_eq!(library, ["Two", "One"]);

    // With the setting on, new feed tracks go in by themselves.
    lib.set_setting(&setting_keys::FEED_ADDS_TO_LIBRARY, Some(&true))
        .unwrap();
    let later = FakeSource {
        feed: vec![post("2026-10-10T00:00:00Z", "Label", track(4, "Four"))],
        ..Default::default()
    };
    let snap = fetch(&later, FeedMode::SignedIn, &lib.feed_state().unwrap(), NOW).await;
    let summary = lib.import_feed(&snap).unwrap();
    assert_eq!(summary.added_to_library, 1);
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        3,
        "not Three: it came before"
    );
}

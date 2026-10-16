//! Importing a SoundCloud account: fetching through a `SoundCloudSource` (a fake one
//! here) and saving into the library.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use scdj_core::import::{AccountSnapshot, ImportProgress, fetch_account, fetch_changes};
use scdj_core::{Command, Error, Library, TrackScope};
use scdj_soundcloud::models;
use scdj_soundcloud::{
    Result as ScResult, ScFeedItem, ScPlaylist, ScPlaylistLike, ScResolved, ScSearchPage, ScTrack,
    ScTrackLike, ScUser, SoundCloudSource, StreamInfo,
};
use serde_json::json;

fn user(id: u64, name: &str) -> ScUser {
    ScUser {
        id,
        username: name.into(),
        ..Default::default()
    }
}

fn track(id: u64, title: &str) -> ScTrack {
    serde_json::from_value::<models::Track>(json!({
        "id": id, "title": title, "policy": "ALLOW", "duration": 300_000,
        "user": { "id": 1, "username": "Uploader" }
    }))
    .unwrap()
    .into()
}

fn drm_track(id: u64, title: &str) -> ScTrack {
    serde_json::from_value::<models::Track>(json!({
        "id": id, "title": title, "policy": "MONETIZE",
        "user": { "id": 1, "username": "Label" },
        "media": { "transcodings": [{
            "url": "https://api/x/stream/ctr-encrypted-hls", "preset": "aac_160k", "quality": "sq",
            "format": { "protocol": "ctr-encrypted-hls", "mime_type": "audio/mp4; codecs=\"mp4a.40.2\"" }
        }] }
    }))
    .unwrap()
    .into()
}

fn stub(id: u64) -> ScTrack {
    serde_json::from_value::<models::Track>(json!({ "id": id, "kind": "track" }))
        .unwrap()
        .into()
}

fn like(track: ScTrack, at: &str) -> ScTrackLike {
    ScTrackLike {
        liked_at: Some(at.into()),
        track,
    }
}

fn playlist(id: u64, title: &str, tracks: Vec<ScTrack>) -> ScPlaylist {
    modified_playlist(id, title, tracks, "2026-01-01T00:00:00Z")
}

fn modified_playlist(id: u64, title: &str, tracks: Vec<ScTrack>, modified: &str) -> ScPlaylist {
    let raw = json!({ "id": id, "title": title, "track_count": tracks.len(),
                      "last_modified": modified, "user": { "id": 9, "username": "Owner" } });
    let mut playlist = ScPlaylist::from(serde_json::from_value::<models::Playlist>(raw).unwrap());
    playlist.tracks = tracks;
    playlist
}

/// The account as SoundCloud would return it, newest likes first.
fn snapshot(account: ScUser, likes: Vec<ScTrackLike>, own: Vec<ScPlaylist>) -> AccountSnapshot {
    AccountSnapshot {
        account,
        likes,
        likes_complete: true,
        unchanged_playlists: HashSet::new(),
        own_playlists: own,
        liked_playlists: vec![ScPlaylistLike {
            liked_at: Some("2026-01-01T00:00:00Z".into()),
            playlist: playlist(500, "Liked set", vec![track(50, "From a liked set")]),
        }],
    }
}

#[test]
fn imports_likes_and_playlists() {
    let mut lib = Library::open_in_memory().unwrap();
    let snap = snapshot(
        user(42, "Suske"),
        vec![
            like(track(3, "Newest"), "2026-03-01T00:00:00Z"),
            like(drm_track(2, "Label track"), "2026-02-01T00:00:00Z"),
            like(track(1, "Oldest"), "2026-01-01T00:00:00Z"),
        ],
        vec![playlist(
            400,
            "My set",
            vec![track(1, "Oldest"), track(10, "Only in a set"), stub(11)],
        )],
    );
    let summary = lib.import(&snap).unwrap();
    assert_eq!(summary.account, "Suske");
    assert_eq!(
        (summary.likes, summary.new_likes, summary.unliked),
        (3, 3, 0)
    );
    assert_eq!(summary.playlists, 2);
    assert_eq!((summary.tracks, summary.new_tracks), (6, 6));
    assert_eq!(lib.linked_account().unwrap().unwrap().sc_user_id, 42);

    // Newest like on top; playlist-only tracks below the likes.
    let titles: Vec<String> = lib
        .tracks(None, TrackScope::All, &Default::default(), None, 0, 10)
        .unwrap()
        .iter()
        .map(|t| t.title().to_string())
        .collect();
    assert_eq!(&titles[..3], ["Newest", "Label track", "Oldest"]);

    let tracks = lib
        .tracks(None, TrackScope::All, &Default::default(), None, 0, 10)
        .unwrap();
    let by_sc_id: HashMap<u64, _> = tracks.iter().map(|t| (t.sc_track_id.unwrap(), t)).collect();
    assert_eq!(by_sc_id[&2].sc_playability.as_deref(), Some("drm"));
    assert_eq!(by_sc_id[&3].sc_playability.as_deref(), Some("full"));
    assert!(
        !by_sc_id[&11].sc_available,
        "stubs are stored as unavailable"
    );

    let playlists = lib.sc_playlists().unwrap();
    let names: Vec<_> = playlists
        .iter()
        .map(|p| (p.title.as_str(), p.is_own, p.is_liked))
        .collect();
    assert_eq!(names, [("My set", true, false), ("Liked set", false, true)]);
    assert_eq!(
        lib.sc_playlist_track_ids(&playlists[0].id).unwrap(),
        [1, 10, 11]
    );
    let in_set: Vec<_> = lib
        .sc_playlist_tracks(400)
        .unwrap()
        .iter()
        .map(|t| t.sc_track_id.unwrap())
        .collect();
    assert_eq!(in_set, [1, 10, 11]);
    assert!(lib.sc_playlist_tracks(12345).unwrap().is_empty());

    // Likes, newest first, with their dates.
    let liked: Vec<_> = lib
        .liked_tracks()
        .unwrap()
        .into_iter()
        .map(|(t, at)| (t.title().to_string(), at.unwrap()))
        .collect();
    assert_eq!(
        liked,
        [
            ("Newest".to_string(), "2026-03-01T00:00:00Z".to_string()),
            (
                "Label track".to_string(),
                "2026-02-01T00:00:00Z".to_string()
            ),
            ("Oldest".to_string(), "2026-01-01T00:00:00Z".to_string()),
        ]
    );
}

#[test]
fn reimports_record_unlikes_and_removed_playlists() {
    let mut lib = Library::open_in_memory().unwrap();
    let first = snapshot(
        user(42, "Suske"),
        vec![
            like(track(2, "B"), "2026-02-01T00:00:00Z"),
            like(track(1, "A"), "2026-01-01T00:00:00Z"),
        ],
        vec![playlist(400, "Old set", vec![track(1, "A")])],
    );
    lib.import(&first).unwrap();

    let mut second = snapshot(
        user(42, "Suske"),
        vec![
            like(track(3, "C"), "2026-03-01T00:00:00Z"),
            like(track(1, "A"), "2026-01-01T00:00:00Z"),
        ],
        vec![],
    );
    second.liked_playlists.clear();
    let summary = lib.import(&second).unwrap();
    assert_eq!(
        (summary.likes, summary.new_likes, summary.unliked),
        (2, 1, 1)
    );
    assert_eq!(summary.new_tracks, 1);
    assert!(
        lib.sc_playlists().unwrap().is_empty(),
        "gone playlists are removed"
    );
    let liked: Vec<_> = lib
        .liked_tracks()
        .unwrap()
        .into_iter()
        .map(|(t, _)| t.sc_track_id.unwrap())
        .collect();
    assert_eq!(liked, [3, 1], "unliked tracks drop out");
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        4,
        "tracks stay in the library"
    );

    // Importing the same thing again changes nothing.
    let again = lib.import(&second).unwrap();
    assert_eq!(
        (again.new_likes, again.unliked, again.new_tracks),
        (0, 0, 0)
    );
}

#[test]
fn refuses_another_account() {
    let mut lib = Library::open_in_memory().unwrap();
    lib.import(&snapshot(user(42, "Suske"), vec![], vec![]))
        .unwrap();
    let err = lib
        .import(&snapshot(user(7, "Someone else"), vec![], vec![]))
        .unwrap_err();
    assert!(matches!(err, Error::OtherAccount { .. }), "{err}");
    assert!(err.to_string().contains("Suske"));
}

#[test]
fn play_results_survive_reimports() {
    let mut lib = Library::open_in_memory().unwrap();
    let snap = snapshot(
        user(42, "Suske"),
        vec![like(drm_track(2, "Label track"), "2026-02-01T00:00:00Z")],
        vec![],
    );
    lib.import(&snap).unwrap();
    lib.execute(Command::SetDrmOnly {
        sc_track_id: 2,
        drm_only: false,
    })
    .unwrap();
    lib.import(&snap).unwrap();
    let track = &lib
        .tracks(None, TrackScope::All, &Default::default(), None, 0, 10)
        .unwrap()[0];
    assert_eq!(track.sc_playability.as_deref(), Some("drm"), "the guess");
    assert_eq!(track.sc_drm_only, Some(false), "what playing showed");

    let err = lib
        .execute(Command::SetDrmOnly {
            sc_track_id: 999,
            drm_only: true,
        })
        .unwrap_err();
    assert!(err.to_string().contains("not in the library"));
}

/// A `SoundCloudSource` with canned data.
struct FakeSource {
    likes: Vec<ScTrackLike>,
    own: Vec<ScPlaylist>,
    full_tracks: HashMap<u64, Vec<ScTrack>>,
    playlist_requests: Mutex<Vec<u64>>,
    like_requests: Mutex<Vec<Option<usize>>>,
}

#[async_trait]
impl SoundCloudSource for FakeSource {
    fn is_signed_in(&self) -> bool {
        false
    }
    async fn me(&self) -> ScResult<ScUser> {
        Err(scdj_soundcloud::Error::NotSignedIn)
    }
    async fn resolve_user(&self, _: &str) -> ScResult<ScUser> {
        Ok(user(42, "Suske"))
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
    async fn track_likes(&self, user_id: u64, max: Option<usize>) -> ScResult<Vec<ScTrackLike>> {
        assert_eq!(user_id, 42);
        self.like_requests.lock().unwrap().push(max);
        Ok(self
            .likes
            .iter()
            .take(max.unwrap_or(usize::MAX))
            .cloned()
            .collect())
    }
    async fn playlist_likes(&self, _: u64) -> ScResult<Vec<ScPlaylistLike>> {
        Ok(Vec::new())
    }
    async fn playlist(&self, _: u64) -> ScResult<ScPlaylist> {
        unimplemented!()
    }
    async fn user_playlists(&self, _: u64) -> ScResult<Vec<ScPlaylist>> {
        Ok(self.own.clone())
    }
    async fn playlist_tracks(&self, playlist: &ScPlaylist) -> ScResult<Vec<ScTrack>> {
        self.playlist_requests.lock().unwrap().push(playlist.id);
        Ok(self.full_tracks[&playlist.id].clone())
    }
    async fn feed(&self, _: Option<&str>, _: usize) -> ScResult<Vec<ScFeedItem>> {
        unimplemented!()
    }
    async fn followings(&self, _: u64) -> ScResult<Vec<ScUser>> {
        unimplemented!()
    }
    async fn user_tracks(&self, _: u64, _: Option<usize>) -> ScResult<Vec<ScTrack>> {
        unimplemented!()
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

#[tokio::test]
async fn fetches_every_playlists_tracks() {
    let source = FakeSource {
        likes: vec![like(track(1, "A"), "2026-01-01T00:00:00Z")],
        // Listed with a stub, as SoundCloud does for long playlists.
        own: vec![playlist(400, "Set", vec![track(1, "A"), stub(2)])],
        full_tracks: HashMap::from([(400, vec![track(1, "A"), track(2, "B")])]),
        playlist_requests: Mutex::new(Vec::new()),
        like_requests: Mutex::new(Vec::new()),
    };
    let steps = Mutex::new(Vec::new());
    let snap = fetch_account(&source, user(42, "Suske"), &|p| {
        steps.lock().unwrap().push(p)
    })
    .await
    .unwrap();
    assert_eq!(*source.playlist_requests.lock().unwrap(), [400]);
    let titles: Vec<_> = snap.own_playlists[0]
        .tracks
        .iter()
        .map(|t| t.title.as_str())
        .collect();
    assert_eq!(titles, ["A", "B"]);
    assert_eq!(
        *steps.lock().unwrap(),
        [
            ImportProgress::Likes,
            ImportProgress::Playlists,
            ImportProgress::PlaylistTracks {
                done: 0,
                total: 1,
                title: "Set".into()
            },
        ]
    );

    let mut lib = Library::open_in_memory().unwrap();
    let summary = lib.import(&snap).unwrap();
    assert_eq!((summary.likes, summary.tracks), (1, 2));
}

#[test]
fn imports_without_changes_write_nothing() {
    let mut lib = Library::open_in_memory().unwrap();
    let snap = snapshot(
        user(42, "Suske"),
        vec![like(track(1, "A"), "2026-01-01T00:00:00Z")],
        vec![playlist(400, "Set", vec![track(1, "A"), track(2, "B")])],
    );
    lib.import(&snap).unwrap();
    let logged = lib.changes_since(0, 1000).unwrap().len();

    let again = lib.import(&snap).unwrap();
    assert!(!again.changed(), "{again:?}");
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), logged);

    // One track's title changes on SoundCloud: only that track is written.
    let mut renamed = snap.clone();
    renamed.own_playlists[0].tracks[1] = track(2, "B (Remastered)");
    let summary = lib.import(&renamed).unwrap();
    assert_eq!((summary.updated_tracks, summary.new_tracks), (1, 0));
    assert_eq!(summary.updated_playlists, 0, "same track list");
    let changes = lib.changes_since(logged as i64, 1000).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].op, "upsertScTracks");
    assert!(changes[0].data_json.contains("Remastered") && !changes[0].data_json.contains("\"A\""));
}

#[tokio::test]
async fn quick_syncs_skip_unchanged_playlists() {
    let mut lib = Library::open_in_memory().unwrap();
    lib.import(&snapshot(
        user(42, "Suske"),
        vec![like(track(1, "A"), "2026-01-01T00:00:00Z")],
        vec![modified_playlist(
            400,
            "Old set",
            vec![track(1, "A"), track(2, "B")],
            "2026-01-01T00:00:00Z",
        )],
    ))
    .unwrap();
    let known = lib.sync_state().unwrap();

    let source = FakeSource {
        likes: vec![
            like(track(3, "New like"), "2026-03-01T00:00:00Z"),
            like(track(1, "A"), "2026-01-01T00:00:00Z"),
        ],
        own: vec![
            // Unchanged: listed with a stub only, as SoundCloud does.
            modified_playlist(
                400,
                "Old set",
                vec![stub(1), stub(2)],
                "2026-01-01T00:00:00Z",
            ),
            modified_playlist(401, "New set", vec![], "2026-03-01T00:00:00Z"),
        ],
        full_tracks: HashMap::from([(401, vec![track(4, "D")])]),
        playlist_requests: Mutex::new(Vec::new()),
        like_requests: Mutex::new(Vec::new()),
    };
    let snap = fetch_changes(&source, user(42, "Suske"), &known, &|_| {})
        .await
        .unwrap();
    assert_eq!(
        *source.playlist_requests.lock().unwrap(),
        [401],
        "only the new playlist"
    );
    assert_eq!(
        *source.like_requests.lock().unwrap(),
        [Some(200)],
        "only the newest likes"
    );
    assert!(snap.likes_complete, "fewer than a page: that's all of them");

    let summary = lib.import(&snap).unwrap();
    assert_eq!((summary.new_likes, summary.unliked), (1, 0));
    assert_eq!((summary.new_playlists, summary.updated_playlists), (1, 0));
    assert_eq!(
        lib.sc_playlist_tracks(400).unwrap().len(),
        2,
        "kept the stored track list"
    );
    assert_eq!(lib.sc_playlist_tracks(401).unwrap()[0].title(), "D");
    assert_eq!(lib.like_count().unwrap(), 2);
}

#[test]
fn track_extras_show_like_and_playlists() {
    let mut lib = Library::open_in_memory().unwrap();
    lib.import(&snapshot(
        user(42, "Suske"),
        vec![like(track(1, "A"), "2026-01-01T00:00:00Z")],
        vec![playlist(
            400,
            "My set",
            vec![track(1, "A"), track(10, "Only in a set")],
        )],
    ))
    .unwrap();
    let liked = lib.track_extras(1).unwrap().unwrap();
    assert_eq!(liked.liked_at.as_deref(), Some("2026-01-01T00:00:00Z"));
    assert_eq!(liked.playlists, [(400, "My set".to_string())]);
    let in_set = lib.track_extras(10).unwrap().unwrap();
    assert_eq!(in_set.liked_at, None);
    assert_eq!(in_set.playlists.len(), 1);
    // In the liked playlist only.
    assert_eq!(
        lib.track_extras(50).unwrap().unwrap().playlists,
        [(500, "Liked set".to_string())]
    );
    assert!(lib.track_extras(999).unwrap().is_none());
}

#[test]
fn adds_found_tracks_to_the_library() {
    let mut lib = Library::open_in_memory().unwrap();
    let found = [
        track(1, "Found"),
        track(2, "Also found"),
        stub(3),
        track(1, "Found"),
    ];
    assert_eq!(lib.add_sc_tracks_to_library(&found).unwrap(), 2);
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        2
    );
    let logged = lib.changes_since(0, 100).unwrap().len();
    assert_eq!(
        lib.add_sc_tracks_to_library(&found).unwrap(),
        0,
        "already there"
    );
    assert_eq!(
        lib.changes_since(0, 100).unwrap().len(),
        logged,
        "nothing written"
    );
}

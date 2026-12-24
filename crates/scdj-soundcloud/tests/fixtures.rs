//! Parsing of real api-v2 responses recorded in `fixtures/soundcloud/`
//! (public data of the `forss` profile).

use scdj_soundcloud::models::{LikeItem, Page, Playlist, StreamItem, Track, TrackLike, User};
use scdj_soundcloud::{Playability, ScPlaylist, ScTrack, ScTrackLike, ScUser};
use serde::de::DeserializeOwned;

fn fixture<T: DeserializeOwned>(name: &str) -> T {
    let path = format!(
        "{}/../../fixtures/soundcloud/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let json = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&json).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn user_and_tracks() {
    let user = ScUser::from(fixture::<User>("resolve_user.json"));
    assert_eq!((user.id, user.username.is_empty()), (183, false));
    assert!(user.likes_count.unwrap() > 0);
    let tracks: Vec<Track> = fixture("tracks_by_ids.json");
    assert_eq!(tracks.len(), 2);
    assert!(tracks.into_iter().all(|t| !ScTrack::from(t).stub));
}

#[test]
fn likes() {
    let page: Page<TrackLike> = fixture("track_likes.json");
    assert_eq!(page.collection.len(), 5);
    assert!(page.next_href.is_some());
    for like in page.collection {
        let like = ScTrackLike::from(like);
        assert!(like.liked_at.is_some());
        let t = &like.track;
        assert!(!t.stub && !t.title.is_empty() && !t.artist.is_empty());
        assert!(t.duration_ms > 0);
        assert!(t.uploader.is_some());
        assert_ne!(t.playability, Playability::Unknown);
    }
    let mixed: Page<LikeItem> = fixture("likes_mixed.json");
    let playlists = mixed.collection.iter().filter(|i| i.playlist.is_some());
    assert_eq!((mixed.collection.len(), playlists.count()), (4, 2));
}

#[test]
fn user_playlists_with_stubs() {
    let page: Page<Playlist> = fixture("user_playlists.json");
    assert_eq!(page.collection.len(), 2);
    let playlists: Vec<ScPlaylist> = page.collection.into_iter().map(Into::into).collect();
    assert!(playlists.iter().all(|p| !p.title.is_empty()));
    let with_stubs = playlists
        .iter()
        .find(|p| p.tracks.iter().any(|t| t.stub))
        .expect("one playlist has stub tracks");
    assert_eq!(with_stubs.track_count, with_stubs.tracks.len() as u64);
}

#[test]
fn drm_only_track_is_recognized_from_its_metadata() {
    // stereoclip "How To Listen To This Album": AAC only encrypted; the listed MP3
    // streams answered 404 when recorded (Oct 2026).
    let track = ScTrack::from(fixture::<Track>("track_drm_only.json"));
    assert_eq!(track.playability, Playability::Drm);
}

#[test]
fn feed_page() {
    // The signed-in user's feed (`/stream`): public tracks of followed accounts.
    let page: Page<StreamItem> = fixture("stream.json");
    let kinds: Vec<_> = page
        .collection
        .iter()
        .map(|i| (i.kind.as_deref().unwrap(), i.is_repost()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("track-repost", true),
            ("playlist", false),
            ("track", false),
            ("track-repost", true)
        ]
    );
    assert!(page.next_href.is_some());
    for item in &page.collection {
        assert!(item.created_at.is_some() && item.user.is_some());
    }
    let playlist = ScPlaylist::from(page.collection[1].playlist.clone().unwrap());
    assert!(
        playlist.tracks.len() as u64 == playlist.track_count
            && playlist.tracks.iter().all(|t| !t.stub),
        "short playlists come with full tracks"
    );
}

#[test]
fn user_uploads_page() {
    let page: Page<Track> = fixture("user_tracks.json");
    assert_eq!(page.collection.len(), 3);
    for track in &page.collection {
        // Published later than uploaded (a scheduled release).
        assert!(track.display_date > track.created_at, "{track:?}");
    }
}

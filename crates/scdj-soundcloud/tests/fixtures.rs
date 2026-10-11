//! Parsing of real api-v2 responses recorded in `fixtures/soundcloud/`
//! (public data of the `forss` profile).

use scdj_soundcloud::models::{
    Availability, LikeItem, Page, Playlist, StreamItem, Track, TrackLike, User,
};

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../fixtures/soundcloud/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn resolved_user() {
    let user: User = serde_json::from_str(&fixture("resolve_user.json")).unwrap();
    assert_eq!(user.kind.as_deref(), Some("user"));
    assert_eq!(user.id, 183);
    assert_eq!(user.permalink.as_deref(), Some("forss"));
    assert!(user.likes_count.unwrap() > 0);
}

#[test]
fn track_likes_page() {
    let page: Page<TrackLike> = serde_json::from_str(&fixture("track_likes.json")).unwrap();
    assert_eq!(page.collection.len(), 5);
    assert!(page.next_href.is_some());
    for like in &page.collection {
        let t = &like.track;
        assert!(like.created_at.is_some());
        assert!(!t.is_stub());
        assert!(!t.title().is_empty());
        assert!(!t.artist().is_empty());
        assert!(t.duration_ms() > 0);
        assert_ne!(t.availability(), Availability::Unknown);
        let media = t.media.as_ref().unwrap();
        assert!(
            media.transcodings.iter().any(|tc| {
                tc.format.as_ref().and_then(|f| f.protocol.as_deref()) == Some("hls")
            })
        );
    }
}

#[test]
fn mixed_likes_page() {
    let page: Page<LikeItem> = serde_json::from_str(&fixture("likes_mixed.json")).unwrap();
    let tracks = page.collection.iter().filter(|i| i.track.is_some()).count();
    let playlists = page
        .collection
        .iter()
        .filter(|i| i.playlist.is_some())
        .count();
    assert_eq!((tracks, playlists), (2, 2));
}

#[test]
fn user_playlists_with_stubs() {
    let page: Page<Playlist> = serde_json::from_str(&fixture("user_playlists.json")).unwrap();
    assert_eq!(page.collection.len(), 2);
    let with_stubs = page
        .collection
        .iter()
        .find(|p| p.tracks.iter().any(Track::is_stub))
        .expect("one playlist has stub tracks");
    assert!(with_stubs.needs_tracks());
    assert_eq!(with_stubs.track_count(), with_stubs.tracks.len() as u64);
}

#[test]
fn tracks_by_ids() {
    let tracks: Vec<Track> = serde_json::from_str(&fixture("tracks_by_ids.json")).unwrap();
    assert_eq!(tracks.len(), 2);
    assert!(tracks.iter().all(|t| !t.is_stub()));
}

#[test]
fn drm_only_track_is_recognized_from_its_metadata() {
    // stereoclip "How To Listen To This Album": AAC only encrypted; the listed MP3
    // streams answered 404 when recorded (Oct 2026).
    let track: Track = serde_json::from_str(&fixture("track_drm_only.json")).unwrap();
    assert!(scdj_soundcloud::stream::likely_drm_only(&track));
    assert!(
        scdj_soundcloud::stream::playable_transcodings(&track)
            .iter()
            .all(|c| c.codec == scdj_soundcloud::StreamCodec::Mp3)
    );
}

#[test]
fn recorded_likes_convert_to_domain_types() {
    let page: Page<TrackLike> = serde_json::from_str(&fixture("track_likes.json")).unwrap();
    for like in page.collection {
        let like = scdj_soundcloud::ScTrackLike::from(like);
        assert!(like.liked_at.is_some());
        let t = &like.track;
        assert!(!t.stub && !t.title.is_empty() && !t.artist.is_empty());
        assert!(t.duration_ms > 0);
        assert!(t.uploader.is_some());
        assert_ne!(t.playability, scdj_soundcloud::Playability::Unknown);
    }
    let playlists: Page<Playlist> = serde_json::from_str(&fixture("user_playlists.json")).unwrap();
    for p in playlists.collection {
        let p = scdj_soundcloud::ScPlaylist::from(p);
        assert!(!p.title.is_empty());
        assert!(p.track_count as usize >= p.tracks.len());
    }
}

#[test]
fn feed_page() {
    // The signed-in user's feed (`/stream`): public tracks of followed accounts.
    let page: Page<StreamItem> = serde_json::from_str(&fixture("stream.json")).unwrap();
    let kinds: Vec<_> = page
        .collection
        .iter()
        .map(|i| i.kind.as_deref().unwrap())
        .collect();
    assert_eq!(kinds, ["track-repost", "playlist", "track", "track-repost"]);
    assert!(page.next_href.is_some());
    for item in &page.collection {
        assert!(item.created_at.is_some() && item.user.is_some());
        assert_eq!(
            item.is_repost(),
            item.kind.as_deref().unwrap().ends_with("-repost")
        );
    }
    let playlist = page.collection[1].playlist.as_ref().unwrap();
    assert!(
        !playlist.needs_tracks(),
        "short playlists come with full tracks"
    );
}

#[test]
fn user_uploads_page() {
    let page: Page<Track> = serde_json::from_str(&fixture("user_tracks.json")).unwrap();
    assert_eq!(page.collection.len(), 3);
    for track in &page.collection {
        // Published later than uploaded (a scheduled release).
        assert!(track.display_date > track.created_at, "{track:?}");
    }
}

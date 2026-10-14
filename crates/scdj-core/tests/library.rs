//! The library through its public API: commands, the change log, and paging.

use std::time::Instant;

use scdj_core::dev::fake_sc_tracks;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{Command, Error, Library, ScTrackData};

fn sc_track(id: u64, title: &str) -> ScTrackData {
    ScTrackData {
        sc_track_id: id,
        available: true,
        title: Some(title.into()),
        user_name: Some("uploader".into()),
        artist: Some("Artist".into()),
        artwork_url: Some("https://i1.sndcdn.com/art-large.jpg".into()),
        ..ScTrackData::default()
    }
}

#[test]
fn commands_are_applied_and_logged_together() {
    let mut lib = Library::open_in_memory().unwrap();
    let outcome = lib
        .execute(Command::UpsertScTracks {
            tracks: vec![sc_track(11, "Eleven"), sc_track(12, "Twelve")],
        })
        .unwrap();
    assert_eq!(
        outcome.ids,
        [track_id_for_soundcloud(11), track_id_for_soundcloud(12)]
    );

    let track = lib.track(&track_id_for_soundcloud(11)).unwrap().unwrap();
    assert_eq!((track.title(), track.artist()), ("Eleven", "Artist"));
    assert!(track.sc_available);

    let changes = lib.changes_since(0, 10).unwrap();
    assert_eq!(changes.len(), 1);
    let change = &changes[0];
    assert_eq!(change.seq, outcome.seq);
    assert_eq!(
        (change.op.as_str(), change.entity.as_str()),
        ("upsertScTracks", "track")
    );
    assert_eq!(change.entity_id, None, "several tracks changed");
    assert_eq!(change.device_id, lib.device_id());
    // The log holds the command itself, so it can be replayed elsewhere.
    let logged: Command = serde_json::from_str(&change.data_json).unwrap();
    assert_eq!(
        logged,
        Command::UpsertScTracks {
            tracks: vec![sc_track(11, "Eleven"), sc_track(12, "Twelve")]
        }
    );
}

#[test]
fn stubs_mark_tracks_unavailable_but_keep_their_data() {
    let mut lib = Library::open_in_memory().unwrap();
    lib.execute(Command::UpsertScTracks {
        tracks: vec![sc_track(5, "Gone soon")],
    })
    .unwrap();
    lib.execute(Command::UpsertScTracks {
        tracks: vec![
            ScTrackData {
                sc_track_id: 5,
                available: false,
                ..ScTrackData::default()
            },
            // A stub for a track never seen in full.
            ScTrackData {
                sc_track_id: 6,
                available: false,
                ..ScTrackData::default()
            },
        ],
    })
    .unwrap();
    let five = lib.track(&track_id_for_soundcloud(5)).unwrap().unwrap();
    assert!(!five.sc_available);
    assert_eq!(five.title(), "Gone soon");
    let six = lib.track(&track_id_for_soundcloud(6)).unwrap().unwrap();
    assert!(!six.sc_available);
    assert_eq!(six.title(), "");
}

#[test]
fn invalid_commands_are_rejected_before_writing() {
    let mut lib = Library::open_in_memory().unwrap();
    assert!(matches!(
        lib.execute(Command::UpsertScTracks { tracks: vec![] }),
        Err(Error::Invalid(_))
    ));
    assert!(lib.changes_since(0, 10).unwrap().is_empty());
}

#[test]
fn device_id_and_clock_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/library.db");
    let (device, first_hlc) = {
        let mut lib = Library::open(&path).unwrap();
        lib.execute(Command::UpsertScTracks {
            tracks: vec![sc_track(1, "one")],
        })
        .unwrap();
        let hlc = lib.changes_since(0, 1).unwrap()[0].hlc.clone();
        (lib.device_id().to_string(), hlc)
    };
    let mut lib = Library::open(&path).unwrap();
    assert_eq!(lib.device_id(), device);
    lib.execute(Command::UpsertScTracks {
        tracks: vec![sc_track(2, "two")],
    })
    .unwrap();
    let changes = lib.changes_since(0, 10).unwrap();
    assert_eq!(changes.len(), 2);
    assert!(changes[1].hlc > first_hlc);
    assert!(changes[1].hlc.ends_with(&device));
    // Paging through the log.
    assert_eq!(lib.changes_since(changes[0].seq, 10).unwrap().len(), 1);
}

/// PLAN.md Phase 1: the library table must handle 50k tracks.
#[test]
fn lists_library_artwork_newest_first_without_duplicates() {
    let mut lib = Library::open_in_memory().unwrap();
    let mut no_artwork = sc_track(3, "Three");
    no_artwork.artwork_url = None;
    let mut other = sc_track(4, "Four");
    other.artwork_url = Some("https://i1.sndcdn.com/other-large.jpg".into());
    lib.execute(Command::UpsertScTracks {
        tracks: vec![sc_track(1, "One"), sc_track(2, "Two"), no_artwork, other],
    })
    .unwrap();
    assert_eq!(
        lib.artwork_urls().unwrap(),
        [
            "https://i1.sndcdn.com/other-large.jpg",
            "https://i1.sndcdn.com/art-large.jpg"
        ]
    );
}

#[test]
fn fifty_thousand_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(&dir.path().join("library.db")).unwrap();
    let tracks = fake_sc_tracks(50_000, 1);

    let started = Instant::now();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    let inserted = started.elapsed();

    let started = Instant::now();
    assert_eq!(lib.track_count(None).unwrap(), 50_000);
    let first = lib.tracks(None, 0, 100).unwrap();
    let last = lib.tracks(None, 49_950, 100).unwrap();
    let paged = started.elapsed();
    eprintln!("50k tracks: insert {inserted:?}, count + 2 pages {paged:?}");

    assert_eq!(first.len(), 100);
    assert_eq!(last.len(), 50, "the last page is partial");
    // Newest first; within one import, the last inserted comes first.
    assert_eq!(
        first[0].sc_track_id,
        Some(fake_sc_tracks(50_000, 1)[49_999].sc_track_id)
    );
}

#[test]
fn filters_by_words_in_title_artist_uploader_and_genre() {
    let mut lib = Library::open_in_memory().unwrap();
    let track = |id, title: &str, artist: &str, genre: &str| ScTrackData {
        sc_track_id: id,
        available: true,
        title: Some(title.into()),
        artist: Some(artist.into()),
        user_name: Some("label_uploads".into()),
        genre: Some(genre.into()),
        ..ScTrackData::default()
    };
    lib.execute(Command::UpsertScTracks {
        tracks: vec![
            track(1, "Warehouse Ritual", "Halbton", "Techno"),
            track(2, "Acid Rain", "Halbton", "Acid House"),
            track(3, "100% Rave", "Pale Signal", "Hard Techno"),
        ],
    })
    .unwrap();
    let titles = |q: &str| -> Vec<String> {
        lib.tracks(Some(q), 0, 10)
            .unwrap()
            .iter()
            .map(|t| t.title().to_string())
            .collect()
    };
    assert_eq!(lib.track_count(Some("techno")).unwrap(), 2);
    assert_eq!(titles("halbton acid"), ["Acid Rain"]);
    assert_eq!(titles("HARD"), ["100% Rave"]);
    // LIKE wildcards in the query are taken literally.
    assert_eq!(titles("100%"), ["100% Rave"]);
    assert!(titles("%").len() == 1);
    assert_eq!(titles("label_up").len(), 3, "matches the uploader name");
    assert_eq!(
        lib.track_count(Some("  ")).unwrap(),
        3,
        "blank query = everything"
    );
    assert_eq!(
        lib.tracks(Some("halbton"), 1, 10).unwrap().len(),
        1,
        "paging applies after filtering"
    );
}

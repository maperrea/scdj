//! The library through its public API: commands, the change log, and paging.

use std::time::Instant;

use scdj_core::dev::fake_sc_tracks;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{Command, Error, HEARD_MIN_MS, Library, ScTrackData, TrackScope};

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

#[test]
fn commands_wait_for_another_process_and_keep_the_log_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut lib = Library::open(&path).unwrap();
    let tag = lib.create_tag(None, "Dark", None).unwrap();

    let other = rusqlite::Connection::open(&path).unwrap();
    // A later timestamp than this process would give out, as if written meanwhile.
    let last = "900000000000000-00007-other";
    other
        .execute_batch(&format!(
            "BEGIN IMMEDIATE;
             INSERT INTO change_log (hlc, device_id, op, entity, data_json)
             VALUES ('{last}', 'other', 'x', 'x', '{{}}');"
        ))
        .unwrap();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        other.execute_batch("COMMIT").unwrap();
    });
    // Reads before it writes.
    lib.rename_tag(&tag, "Darker").unwrap();
    writer.join().unwrap();

    let changes = lib.changes_since(0, 10).unwrap();
    assert_eq!(changes.last().unwrap().op, "renameTag");
    assert!(changes.last().unwrap().hlc.as_str() > last);
}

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

/// PLAN.md Phase 1: the library table must handle 50k tracks.
#[test]
fn fifty_thousand_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(&dir.path().join("library.db")).unwrap();
    let tracks = fake_sc_tracks(50_000, 1);

    let started = Instant::now();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    let inserted = started.elapsed();

    let started = Instant::now();
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        50_000
    );
    let first = lib
        .tracks(None, TrackScope::All, &Default::default(), None, 0, 100)
        .unwrap();
    let last = lib
        .tracks(
            None,
            TrackScope::All,
            &Default::default(),
            None,
            49_950,
            100,
        )
        .unwrap();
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
        lib.tracks(Some(q), TrackScope::All, &Default::default(), None, 0, 10)
            .unwrap()
            .iter()
            .map(|t| t.title().to_string())
            .collect()
    };
    assert_eq!(
        lib.track_count(Some("techno"), TrackScope::All, &Default::default())
            .unwrap(),
        2
    );
    assert_eq!(titles("halbton acid"), ["Acid Rain"]);
    assert_eq!(titles("HARD"), ["100% Rave"]);
    assert_eq!(titles("100%"), ["100% Rave"]);
    assert_eq!(
        titles("%").len(),
        3,
        "a word without letters or digits is ignored"
    );
    assert_eq!(titles("label_up").len(), 3, "matches the uploader name");
    assert_eq!(
        lib.track_count(Some("  "), TrackScope::All, &Default::default())
            .unwrap(),
        3,
        "blank query = everything"
    );
    assert_eq!(
        lib.tracks(
            Some("halbton"),
            TrackScope::All,
            &Default::default(),
            None,
            1,
            10
        )
        .unwrap()
        .len(),
        1,
        "paging applies after filtering"
    );
}

/// A library in a temporary file, so tests can look at the tables directly.
fn temp_library(titles: &[(u64, &str)]) -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(&dir.path().join("library.db")).unwrap();
    let tracks = titles.iter().map(|(id, t)| sc_track(*id, t)).collect();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    (dir, lib)
}

fn play_history_rows(dir: &tempfile::TempDir) -> i64 {
    rusqlite::Connection::open(dir.path().join("library.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM play_history", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn short_listens_and_unknown_tracks_are_not_recorded() {
    let (dir, mut lib) = temp_library(&[(1, "One")]);
    assert_eq!(lib.record_play(1, 1_000, HEARD_MIN_MS - 1).unwrap(), None);
    assert_eq!(lib.record_play(404, 1_000, HEARD_MIN_MS).unwrap(), None);
    assert_eq!(play_history_rows(&dir), 0);
    let track = lib.track(&track_id_for_soundcloud(1)).unwrap().unwrap();
    assert_eq!((track.play_count, track.last_played_at), (0, None));
    assert!(
        lib.changes_since(0, 10).unwrap().len() == 1,
        "only the upsert"
    );
}

#[test]
fn plays_are_counted_and_logged() {
    let (dir, mut lib) = temp_library(&[(1, "One")]);
    let first = lib.record_play(1, 5_000, HEARD_MIN_MS).unwrap().unwrap();
    assert_eq!((first.play_count, first.last_played_at), (1, 5_000));
    // An older start time doesn't move last_played_at back.
    let second = lib.record_play(1, 2_000, 60_000).unwrap().unwrap();
    assert_eq!((second.play_count, second.last_played_at), (2, 5_000));
    assert_eq!(play_history_rows(&dir), 2);

    let track = lib.track(&track_id_for_soundcloud(1)).unwrap().unwrap();
    assert_eq!((track.play_count, track.last_played_at), (2, Some(5_000)));

    let changes = lib.changes_since(0, 10).unwrap();
    let last = changes.last().unwrap();
    assert_eq!(
        (last.op.as_str(), last.entity.as_str()),
        ("recordPlay", "play_history")
    );
}

#[test]
fn recording_the_same_play_twice_counts_once() {
    let (dir, mut lib) = temp_library(&[(1, "One")]);
    let command = Command::RecordPlay {
        id: "play-1".into(),
        sc_track_id: 1,
        started_at: 9_000,
        listened_ms: 10_000,
    };
    lib.execute(command.clone()).unwrap();
    lib.execute(command).unwrap();
    let track = lib.track(&track_id_for_soundcloud(1)).unwrap().unwrap();
    assert_eq!(track.play_count, 1);
    assert_eq!(play_history_rows(&dir), 1);
}

#[test]
fn invalid_play_records_are_rejected() {
    let (_dir, mut lib) = temp_library(&[(1, "One")]);
    for (started_at, listened_ms) in [(0, 10_000), (1_000, -1)] {
        let result = lib.execute(Command::RecordPlay {
            id: "x".into(),
            sc_track_id: 1,
            started_at,
            listened_ms,
        });
        assert!(matches!(result, Err(Error::Invalid(_))));
    }
}

#[test]
fn not_heard_lists_unplayed_library_tracks() {
    let (_dir, mut lib) = temp_library(&[(1, "Alpha song"), (2, "Beta song"), (3, "Gamma tune")]);
    // A feed-only track (not in the library) never shows up.
    lib.execute(Command::UpsertFeedTracks {
        tracks: vec![sc_track(4, "Delta song")],
    })
    .unwrap();
    lib.record_play(2, 1_000, 10_000).unwrap();

    let ids = |query: Option<&str>| -> Vec<String> {
        lib.tracks(
            query,
            TrackScope::NotHeard { as_of: None },
            &Default::default(),
            None,
            0,
            10,
        )
        .unwrap()
        .iter()
        .map(|t| t.title().to_string())
        .collect()
    };
    assert_eq!(ids(None), ["Gamma tune", "Alpha song"]);
    assert_eq!(ids(Some("song")), ["Alpha song"]);
    assert_eq!(
        lib.track_count(
            None,
            TrackScope::NotHeard { as_of: None },
            &Default::default()
        )
        .unwrap(),
        2
    );
    assert_eq!(
        lib.track_count(
            Some("song"),
            TrackScope::NotHeard { as_of: None },
            &Default::default()
        )
        .unwrap(),
        1
    );
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        3
    );
}

#[test]
fn not_heard_as_of_a_mark_keeps_tracks_played_since() {
    let (_dir, mut lib) = temp_library(&[(1, "One"), (2, "Two"), (3, "Three")]);
    lib.record_play(1, 10_000, 10_000).unwrap();
    let mark = lib.play_history_mark().unwrap();
    // Played after the mark, though it started earlier than the first play.
    lib.record_play(2, 1_000, 10_000).unwrap();
    lib.record_play(3, 20_000, 10_000).unwrap();

    let at_mark = TrackScope::NotHeard { as_of: Some(mark) };
    assert_eq!(
        lib.track_count(None, at_mark.clone(), &Default::default())
            .unwrap(),
        2
    );
    let titles: Vec<_> = lib
        .tracks(None, at_mark, &Default::default(), None, 0, 10)
        .unwrap()
        .iter()
        .map(|t| t.title().to_string())
        .collect();
    assert_eq!(titles, ["Three", "Two"]);
    let live = TrackScope::NotHeard { as_of: None };
    assert_eq!(lib.track_count(None, live, &Default::default()).unwrap(), 0);
    assert_eq!(lib.play_history_mark().unwrap(), mark + 2);
}

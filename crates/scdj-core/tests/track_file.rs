//! Linking local audio files to tracks.

use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{Command, Library, ScTrackData, TrackFileInfo};

fn file(path: &str, source: &str) -> TrackFileInfo {
    TrackFileInfo {
        path: path.into(),
        format: "m4a".into(),
        lossless: Some(false),
        size: 7_300_000,
        content_hash: "ab".repeat(32),
        source: source.into(),
        bitrate_kbps: Some(160),
    }
}

fn library_with_feed_track() -> Library {
    let mut lib = Library::open_in_memory().unwrap();
    // Stored for the feed only, so not in the library.
    lib.execute(Command::UpsertFeedTracks {
        tracks: vec![ScTrackData {
            sc_track_id: 7,
            available: true,
            title: Some("Seven".into()),
            ..ScTrackData::default()
        }],
    })
    .unwrap();
    lib
}

#[test]
fn links_a_file_and_adds_the_track_to_the_library() {
    let mut lib = library_with_feed_track();
    let id = track_id_for_soundcloud(7);
    assert!(!lib.track(&id).unwrap().unwrap().in_library);
    assert_eq!(lib.track_file(7).unwrap(), None);

    let outcome = lib
        .execute(Command::SetTrackFile {
            sc_track_id: 7,
            file: file("/music/Seven.m4a", "soundcloud-stream"),
        })
        .unwrap();
    assert_eq!(outcome.ids, std::slice::from_ref(&id));

    let track = lib.track(&id).unwrap().unwrap();
    assert!(track.in_library);
    let local = track.local_file.unwrap();
    assert_eq!(
        (local.format.as_str(), local.lossless),
        ("m4a", Some(false))
    );
    assert_eq!(local.source, "soundcloud-stream");
    let stored = lib.track_file(7).unwrap().unwrap();
    assert_eq!(stored.path, "/music/Seven.m4a");
    assert_eq!(stored.source, "soundcloud-stream");
    assert_eq!(stored.bitrate_kbps, Some(160));
    assert_eq!(stored.size, 7_300_000);
    assert!(stored.added_at > 0);

    // A new file replaces the old link.
    let mut flac = file("/music/Seven.flac", "soundcloud-download");
    flac.format = "flac".into();
    flac.lossless = Some(true);
    flac.bitrate_kbps = None;
    lib.execute(Command::SetTrackFile {
        sc_track_id: 7,
        file: flac,
    })
    .unwrap();
    let stored = lib.track_file(7).unwrap().unwrap();
    assert_eq!(
        (stored.path.as_str(), stored.lossless),
        ("/music/Seven.flac", Some(true))
    );
    let local = lib.track(&id).unwrap().unwrap().local_file.unwrap();
    assert_eq!(
        (local.format.as_str(), local.lossless),
        ("flac", Some(true))
    );
    assert_eq!(local.source, "soundcloud-download");
}

#[test]
fn unknown_tracks_and_bad_data_are_refused() {
    let mut lib = library_with_feed_track();
    assert!(
        lib.execute(Command::SetTrackFile {
            sc_track_id: 99,
            file: file("/x.m4a", "s"),
        })
        .is_err()
    );
    assert!(
        lib.execute(Command::SetTrackFile {
            sc_track_id: 7,
            file: file("", "s"),
        })
        .is_err()
    );
    assert!(
        lib.execute(Command::SetTrackFile {
            sc_track_id: 0,
            file: file("/x.m4a", "s"),
        })
        .is_err()
    );
    assert_eq!(lib.track_file(7).unwrap(), None);
    // Refused commands leave no change-log entry.
    assert!(
        lib.changes_since(0, 100)
            .unwrap()
            .iter()
            .all(|c| c.op != "setTrackFile")
    );
}

#[test]
fn the_log_replays_the_command() {
    let mut lib = library_with_feed_track();
    let command = Command::SetTrackFile {
        sc_track_id: 7,
        file: file("/music/Seven.m4a", "soundcloud-stream"),
    };
    lib.execute(command.clone()).unwrap();
    let changes = lib.changes_since(0, 100).unwrap();
    let logged = changes.iter().find(|c| c.op == "setTrackFile").unwrap();
    assert_eq!(logged.entity, "track");
    assert_eq!(
        logged.entity_id.as_deref(),
        Some(track_id_for_soundcloud(7).as_str())
    );
    let replayed: Command = serde_json::from_str(&logged.data_json).unwrap();
    assert_eq!(replayed, command);

    // Replaying it into a fresh library with the track stored gives the same link.
    let mut other = library_with_feed_track();
    other.execute(replayed).unwrap();
    assert_eq!(
        other.track_file(7).unwrap().unwrap().path,
        "/music/Seven.m4a"
    );
}

#[test]
fn files_are_not_exported() {
    let mut lib = library_with_feed_track();
    lib.execute(Command::SetTrackFile {
        sc_track_id: 7,
        file: file("/music/Seven.m4a", "soundcloud-stream"),
    })
    .unwrap();
    let json = serde_json::to_string(&lib.export_data().unwrap()).unwrap();
    assert!(!json.contains("Seven.m4a"));
}

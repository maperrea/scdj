//! JSON export and import (P4.8): round trip, merge rules, idempotence.

use scdj_core::dev::fake_sc_tracks;
use scdj_core::export::{EXPORT_VERSION, read_export};
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{
    Command, CrateKind, Error, Library, LibraryExport, LibraryQuery, ScLikeData, TrackField,
    setting_keys,
};

const T: i64 = 1_700_000_000_000;

/// A library with tracks 1..=count (ids from the fake generator) stored in the library, plus
/// the sc ids in order.
fn library_with_tracks(path: &std::path::Path, count: usize) -> (Library, Vec<u64>) {
    let mut lib = Library::open(path).unwrap();
    let tracks = fake_sc_tracks(count, 1);
    let ids = tracks.iter().map(|t| t.sc_track_id).collect();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    (lib, ids)
}

fn tid(sc: u64) -> String {
    track_id_for_soundcloud(sc)
}

fn without_time(mut export: LibraryExport) -> LibraryExport {
    export.exported_at = 0;
    export
}

/// A library with a bit of everything; returns it and the sc ids.
fn full_library(path: &std::path::Path) -> (Library, Vec<u64>) {
    let (mut lib, ids) = library_with_tracks(path, 6);
    // A feed-only track the user played.
    let feed = fake_sc_tracks(1, 99).remove(0);
    let feed_id = feed.sc_track_id;
    lib.execute(Command::UpsertFeedTracks { tracks: vec![feed] })
        .unwrap();
    lib.record_play(feed_id, T, 12_000).unwrap().unwrap();

    // Tags: an exclusive parent with hotkeys, and another tree.
    let set = lib
        .create_tag(None, "Set position", Some("#112233"))
        .unwrap();
    lib.set_tag_children_exclusive(&set, true).unwrap();
    let opener = lib
        .create_tag(Some(&set), "Opener", Some("#aa0000"))
        .unwrap();
    let closer = lib.create_tag(Some(&set), "Closer", None).unwrap();
    let genre = lib.create_tag(None, "Genre", None).unwrap();
    let techno = lib.create_tag(Some(&genre), "Techno", None).unwrap();
    lib.tag_tracks(&opener, &[tid(ids[0]), tid(ids[1])])
        .unwrap();
    lib.tag_tracks(&closer, &[tid(ids[2])]).unwrap();
    lib.tag_tracks(&techno, &[tid(ids[0]), tid(ids[2])])
        .unwrap();

    // Crates.
    let folder = lib.create_crate(None, "Sets", CrateKind::Folder).unwrap();
    let friday = lib
        .create_crate(Some(&folder), "Friday", CrateKind::Crate)
        .unwrap();
    let warm = lib.create_crate(None, "Warm-up", CrateKind::Crate).unwrap();
    let three: Vec<String> = ids[..3].iter().map(|i| tid(*i)).collect();
    lib.add_to_crate(&friday, &three).unwrap();
    lib.move_in_crate(&friday, &[tid(ids[2])], Some(&tid(ids[0])))
        .unwrap();
    lib.add_to_crate(&warm, &[tid(ids[4])]).unwrap();

    // The user's fields.
    let one = [tid(ids[0])];
    lib.set_track_field(&one, TrackField::Bpm(Some(126.5)))
        .unwrap();
    lib.set_track_field(&one, TrackField::Key(Some("8A".into())))
        .unwrap();
    lib.set_track_field(&one, TrackField::Rating(Some(4)))
        .unwrap();
    lib.set_track_field(&one, TrackField::Energy(Some(7)))
        .unwrap();
    lib.set_track_field(&one, TrackField::Color(Some("#ff8800".into())))
        .unwrap();
    lib.set_track_field(&one, TrackField::Comment(Some("big one".into())))
        .unwrap();
    lib.set_track_field(&one, TrackField::TitleOverride(Some("My title".into())))
        .unwrap();

    // Plays and likes.
    lib.record_play(ids[0], T + 1_000, 30_000).unwrap().unwrap();
    lib.record_play(ids[0], T + 2_000, 60_000).unwrap().unwrap();
    lib.execute(Command::SetScLikes {
        likes: vec![
            ScLikeData {
                sc_track_id: ids[0],
                liked_at: Some("2024-01-02T03:04:05Z".into()),
            },
            ScLikeData {
                sc_track_id: ids[1],
                liked_at: Some("2024-02-02T03:04:05Z".into()),
            },
        ],
        unliked: vec![],
        complete: false,
    })
    .unwrap();
    lib.execute(Command::SetScLikes {
        likes: vec![],
        unliked: vec![ids[1]],
        complete: false,
    })
    .unwrap();

    for (sc, drm) in [(ids[0], true), (ids[1], true)] {
        lib.execute(Command::SetDrmOnly {
            sc_track_id: sc,
            drm_only: drm,
        })
        .unwrap();
    }
    lib.set_setting(&setting_keys::FEED_ADDS_TO_LIBRARY, Some(&true))
        .unwrap();
    (lib, ids)
}

#[test]
fn a_round_trip_gives_the_same_export() {
    let dir = tempfile::tempdir().unwrap();
    let (source, ids) = full_library(&dir.path().join("a.db"));
    let file = dir.path().join("export.json");
    let counts = source.write_export(&file).unwrap();
    assert_eq!(counts.tracks, 7);
    assert_eq!(counts.tags, 5);
    assert_eq!(counts.crates, 3);
    assert_eq!(counts.crate_tracks, 4);
    assert_eq!(counts.plays, 3);
    assert!(!dir.path().join("export.json.tmp").exists());

    let export = read_export(&file).unwrap();
    // Parents come before their children.
    let pos = |id: &str| export.tags.iter().position(|t| t.id == id).unwrap();
    for tag in &export.tags {
        if let Some(parent) = &tag.parent_id {
            assert!(pos(parent) < pos(&tag.id));
        }
    }

    let mut target = Library::open(&dir.path().join("b.db")).unwrap();
    let summary = target.import_data(export.clone()).unwrap();
    assert_eq!(summary.tracks_created, 7);
    assert_eq!(summary.tags_created, 5);
    assert_eq!(summary.crates_created, 3);
    assert_eq!(summary.crate_tracks_added, 4);
    assert_eq!(summary.plays_added, 3);
    assert_eq!(summary.likes_set, 2);
    assert_eq!(summary.settings_set, 1);
    assert!(summary.skipped.is_empty(), "{:?}", summary.skipped);

    assert_eq!(
        without_time(source.export_data().unwrap()),
        without_time(target.export_data().unwrap())
    );
    // The derived numbers match too, and the search index sees tags.
    let track = target.track(&tid(ids[0])).unwrap().unwrap();
    assert_eq!(track.play_count, 2);
    assert_eq!(track.last_played_at, Some(T + 2_000));
    assert_eq!(track.tag_ids.len(), 2);
    let found = target
        .tracks(
            &LibraryQuery {
                text: Some("opener".into()),
                ..Default::default()
            },
            0,
            10,
        )
        .unwrap();
    assert_eq!(found.len(), 2);
    // One change-log row for the import.
    let changes = target.changes_since(0, 100).unwrap();
    assert_eq!(
        changes
            .iter()
            .filter(|c| c.op == "importLibraryData")
            .count(),
        1
    );
}

/// A version 1 export as released: it must stay importable.
const VERSION_1: &str = r##"{
    "format": "scdj-library-export", "version": 1, "exportedAt": 1700000000000,
    "appVersion": "0.1.0",
    "tracks": [
        {
            "scTrackId": 11,
            "soundcloud": {
                "scTrackId": 11, "available": true, "permalinkUrl": "https://soundcloud.com/a/one",
                "userId": 5, "userName": "a", "title": "One", "artist": null, "artworkUrl": null,
                "waveformUrl": null, "genre": "Techno", "tagList": null, "bpm": null,
                "labelName": null, "releaseYear": 2024, "durationMs": 300000, "policy": "ALLOW",
                "streamable": true, "downloadable": false, "purchaseUrl": null,
                "purchaseTitle": null, "playability": "full"
            },
            "inLibrary": true, "createdAt": 1600000000000, "drmOnly": false,
            "titleOverride": "My title", "artistOverride": "My artist", "remixer": "Rmx",
            "bpm": 126.5, "key": "8A", "energy": 7, "rating": 4, "color": "#e5484d",
            "comment": "note",
            "like": {"likedAt": "2024-01-02T03:04:05Z"},
            "tags": ["child"],
            "plays": [{"startedAt": 1650000000000, "listenedMs": 12000}]
        },
        {
            "scTrackId": 12,
            "soundcloud": {
                "scTrackId": 12, "available": true, "permalinkUrl": null, "userId": null,
                "userName": null, "title": "Two", "artist": null, "artworkUrl": null,
                "waveformUrl": null, "genre": null, "tagList": null, "bpm": null,
                "labelName": null, "releaseYear": null, "durationMs": null, "policy": null,
                "streamable": null, "downloadable": null, "purchaseUrl": null,
                "purchaseTitle": null
            },
            "inLibrary": true, "createdAt": 1600000000001
        }
    ],
    "tags": [
        {"id": "parent", "name": "Set", "color": "#112233", "childrenExclusive": true, "sort": "a0"},
        {"id": "child", "parentId": "parent", "name": "Opener", "hotkey": "1", "sort": "a0"}
    ],
    "crates": [
        {"id": "folder", "name": "Sets", "kind": "folder", "sort": "a0"},
        {"id": "crate", "parentId": "folder", "name": "Friday", "kind": "crate", "sort": "a0",
         "tracks": [
             {"scTrackId": 12, "position": "a0", "addedAt": 1},
             {"scTrackId": 11, "position": "a1", "addedAt": 2}
         ]}
    ],
    "librarySettings": {"feed_adds_to_library": true}
}"##;

#[test]
fn a_released_version_1_export_still_imports() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("v1.json");
    std::fs::write(&file, VERSION_1).unwrap();
    let mut lib = Library::open_in_memory().unwrap();
    let summary = lib.import_data(read_export(&file).unwrap()).unwrap();
    assert_eq!(summary.skipped, Vec::<String>::new());
    assert_eq!(summary.settings_set, 1);

    let one = lib.track(&tid(11)).unwrap().unwrap();
    assert_eq!(one.title(), "My title");
    assert_eq!(one.artist_override.as_deref(), Some("My artist"));
    assert_eq!(one.bpm, Some(126.5));
    assert_eq!(one.musical_key.as_deref(), Some("8A"));
    assert_eq!((one.rating, one.play_count), (Some(4), 1));
    assert_eq!(one.sc_drm_only, Some(false));
    assert_eq!(one.tag_ids, ["child"]);
    let liked = lib.liked_tracks().unwrap();
    assert_eq!(liked.len(), 1);
    assert_eq!(liked[0].liked_at.as_deref(), Some("2024-01-02T03:04:05Z"));

    let tags = lib.tags().unwrap();
    let child = tags.iter().find(|t| t.id == "child").unwrap();
    assert_eq!(child.parent_id.as_deref(), Some("parent"));
    assert_eq!(child.hotkey.as_deref(), Some("1"));
    assert_eq!(lib.crates().unwrap().len(), 2);
    let ids: Vec<String> = lib
        .crate_tracks("crate")
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, [tid(12), tid(11)]);
}

#[test]
fn a_track_with_too_large_numbers_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let (source, _) = library_with_tracks(&dir.path().join("a.db"), 4);
    let mut export = source.export_data().unwrap();
    let too_large = u64::MAX;
    export.tracks[0].sc_track_id = too_large;
    export.tracks[1].soundcloud.user_id = Some(too_large);
    export.tracks[2].soundcloud.duration_ms = Some(too_large);

    let mut target = Library::open_in_memory().unwrap();
    let summary = target.import_data(export).unwrap();
    assert_eq!(summary.skipped.len(), 3, "{:?}", summary.skipped);
    assert_eq!(summary.tracks_created, 1);
}

#[test]
fn newer_versions_and_foreign_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (source, _) = library_with_tracks(&dir.path().join("a.db"), 1);
    let mut export = source.export_data().unwrap();
    export.version = EXPORT_VERSION + 1;
    let file = dir.path().join("new.json");
    std::fs::write(&file, serde_json::to_string(&export).unwrap()).unwrap();
    let err = read_export(&file).unwrap_err();
    assert!(matches!(err, Error::Export(_)));
    assert!(err.to_string().contains("version"), "{err}");

    let mut target = Library::open_in_memory().unwrap();
    assert!(target.import_data(export).is_err());

    std::fs::write(&file, r#"{"format":"other","version":1}"#).unwrap();
    assert!(
        read_export(&file)
            .unwrap_err()
            .to_string()
            .contains("not a ScDJ")
    );
    std::fs::write(&file, "nope").unwrap();
    assert!(read_export(&file).is_err());
}

#[test]
fn importing_merges_without_deleting_and_twice_adds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (source, ids) = full_library(&dir.path().join("a.db"));
    let export = source.export_data().unwrap();

    // A library that has the same tracks, a tag with another id but the same name, a crate
    // with the same name, and values of its own.
    let (mut lib, _) = library_with_tracks(&dir.path().join("b.db"), 6);
    let local_set = lib
        .create_tag(None, "SET POSITION", Some("#000000"))
        .unwrap();
    let local_closer = lib.create_tag(Some(&local_set), "closer", None).unwrap();
    let local_only = lib.create_tag(None, "Only here", None).unwrap();
    lib.tag_tracks(&local_closer, &[tid(ids[0])]).unwrap();
    lib.tag_tracks(&local_only, &[tid(ids[3])]).unwrap();
    lib.set_tag_children_exclusive(&local_set, true).unwrap();
    let local_crate = lib.create_crate(None, "warm-up", CrateKind::Crate).unwrap();
    lib.add_to_crate(&local_crate, &[tid(ids[5])]).unwrap();
    let one = [tid(ids[0])];
    lib.set_track_field(&one, TrackField::Bpm(Some(100.0)))
        .unwrap();
    lib.set_track_field(&one, TrackField::Rating(Some(2)))
        .unwrap();
    lib.set_track_field(&[tid(ids[1])], TrackField::Comment(Some("mine".into())))
        .unwrap();
    // A local like for track 1 that the export disagrees with.
    lib.execute(Command::SetScLikes {
        likes: vec![ScLikeData {
            sc_track_id: ids[1],
            liked_at: Some("2025-05-05T00:00:00Z".into()),
        }],
        unliked: vec![],
        complete: false,
    })
    .unwrap();
    // What playing showed here for track 0 wins over the export's value.
    lib.execute(Command::SetDrmOnly {
        sc_track_id: ids[0],
        drm_only: false,
    })
    .unwrap();
    // A library setting that already differs.
    lib.set_setting(&setting_keys::FEED_ADDS_TO_LIBRARY, Some(&false))
        .unwrap();

    let summary = lib.import_data(export.clone()).unwrap();
    assert_eq!(summary.tracks_created, 1, "only the feed-only track is new");
    assert_eq!(summary.settings_set, 0, "the local setting wins");

    // Tags: matched by name (case-insensitive) under the matched parent; Opener is new
    // (without a hotkey, as 1 is taken); Closer stayed the local one.
    let tags = lib.tags().unwrap();
    let find = |name: &str| tags.iter().find(|t| t.name.eq_ignore_ascii_case(name));
    assert_eq!(tags.len(), 6, "{tags:?}");
    assert_eq!(find("set position").unwrap().id, local_set);
    assert_eq!(
        find("set position").unwrap().color.as_deref(),
        Some("#000000")
    );
    assert_eq!(find("closer").unwrap().id, local_closer);
    assert_eq!(find("closer").unwrap().name, "closer");
    let opener = find("Opener").unwrap();
    assert_eq!(opener.parent_id.as_deref(), Some(local_set.as_str()));
    // The local Closer already has key 1.
    assert_eq!(opener.hotkey, None);
    assert_eq!(opener.color.as_deref(), Some("#aa0000"));
    // The export tags track 0 with Opener, but locally it has Closer under the same
    // exclusive parent: the local one stays.
    let t0 = lib.track(&tid(ids[0])).unwrap().unwrap();
    assert!(t0.tag_ids.contains(&local_closer));
    assert!(!t0.tag_ids.contains(&opener.id));
    assert!(
        summary
            .skipped
            .iter()
            .any(|s| s.contains("only one of them")),
        "{:?}",
        summary.skipped
    );
    // Track 1 (Opener in the export, nothing local) got it.
    assert!(
        lib.track(&tid(ids[1]))
            .unwrap()
            .unwrap()
            .tag_ids
            .contains(&opener.id)
    );
    // Local-only things stayed.
    assert!(
        lib.track(&tid(ids[3]))
            .unwrap()
            .unwrap()
            .tag_ids
            .contains(&local_only)
    );

    // Fields: the export wins where it has a value; the local value stays otherwise.
    assert_eq!(t0.bpm, Some(126.5));
    assert_eq!(t0.rating, Some(4));
    assert_eq!(t0.title_override.as_deref(), Some("My title"));
    let t1 = lib.track(&tid(ids[1])).unwrap().unwrap();
    assert_eq!(t1.comment.as_deref(), Some("mine"));

    // Likes: the local row is kept; the track without one got the export's.
    let liked = lib.liked_tracks().unwrap();
    let like_of = |sc: u64| {
        liked
            .iter()
            .find(|t| t.id == tid(sc))
            .and_then(|t| t.liked_at.clone())
    };
    assert_eq!(like_of(ids[1]).as_deref(), Some("2025-05-05T00:00:00Z"));
    assert_eq!(like_of(ids[0]).as_deref(), Some("2024-01-02T03:04:05Z"));

    // Crates: "Warm-up" matched the local "warm-up" by name; its track was added.
    let crates = lib.crates().unwrap();
    assert_eq!(crates.len(), 3);
    let warm: Vec<String> = lib
        .crate_tracks(&local_crate)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(warm.len(), 2);
    assert_eq!(warm[0], tid(ids[5]));
    assert_eq!(warm[1], tid(ids[4]));

    // DRM result: kept where known here, filled in where not.
    assert_eq!(t0.sc_drm_only, Some(false));
    assert_eq!(t1.sc_drm_only, Some(true));

    // Plays came in, once.
    let t0 = lib.track(&tid(ids[0])).unwrap().unwrap();
    assert_eq!(t0.play_count, 2);

    // Importing again changes nothing.
    let before = without_time(lib.export_data().unwrap());
    let again = lib.import_data(export).unwrap();
    assert_eq!(again.tracks_created, 0);
    assert_eq!(again.tracks_updated, 0, "{again:?}");
    assert_eq!(again.tags_created, 0);
    assert_eq!(again.crates_created, 0);
    assert_eq!(again.crate_tracks_added, 0);
    assert_eq!(again.plays_added, 0);
    assert_eq!(again.likes_set, 0);
    assert_eq!(again.track_tags_added, 0);
    assert_eq!(before, without_time(lib.export_data().unwrap()));
    // ... and the no-op import left no change-log entry: only the first one is there.
    let imports = lib
        .changes_since(0, 1000)
        .unwrap()
        .iter()
        .filter(|c| c.op == "importLibraryData")
        .count();
    assert_eq!(imports, 1);
}

#[test]
fn invalid_values_are_skipped_and_the_rest_imported() {
    let dir = tempfile::tempdir().unwrap();
    let (source, ids) = full_library(&dir.path().join("a.db"));
    let mut export = source.export_data().unwrap();
    let track = export
        .tracks
        .iter_mut()
        .find(|t| t.sc_track_id == ids[0])
        .unwrap();
    track.key = Some("13Z".into());
    track.energy = Some(11);
    export
        .library_settings
        .insert("soundcloud_account".into(), serde_json::json!({"nope": 1}));
    export
        .library_settings
        .insert("mystery".into(), true.into());

    let mut target = Library::open_in_memory().unwrap();
    let summary = target.import_data(export).unwrap();
    assert_eq!(summary.skipped.len(), 4, "{:?}", summary.skipped);
    let t = target.track(&tid(ids[0])).unwrap().unwrap();
    assert_eq!(t.musical_key, None);
    assert_eq!(t.bpm, Some(126.5));
}

#[test]
fn another_accounts_likes_and_link_are_not_imported() {
    use scdj_core::model::LinkedAccount;
    let account = |id: u64, name: &str| LinkedAccount {
        sc_user_id: id,
        username: name.into(),
        permalink_url: Some(format!("https://soundcloud.com/{name}")),
    };
    let dir = tempfile::tempdir().unwrap();
    let (mut source, _) = full_library(&dir.path().join("a.db"));
    source
        .set_setting(&setting_keys::SOUNDCLOUD_ACCOUNT, Some(&account(1, "me")))
        .unwrap();
    let export = source.export_data().unwrap();
    let import_into = |local: Option<LinkedAccount>| {
        let mut target = Library::open_in_memory().unwrap();
        if local.is_some() {
            target
                .set_setting(&setting_keys::SOUNDCLOUD_ACCOUNT, local.as_ref())
                .unwrap();
        }
        let summary = target.import_data(export.clone()).unwrap();
        // Everything else comes in either way.
        assert_eq!(summary.tracks_created, 7);
        let linked = target.setting(&setting_keys::SOUNDCLOUD_ACCOUNT).unwrap();
        (summary, linked.unwrap())
    };

    let (summary, linked) = import_into(Some(account(2, "other")));
    assert_eq!(summary.likes_set, 0);
    assert_eq!(summary.skipped.len(), 2, "{:?}", summary.skipped);
    assert!(summary.skipped[0].contains("likes"));
    assert!(summary.skipped[1].contains("soundcloud_account"));
    assert_eq!(linked, account(2, "other"));

    // The same account under a new name.
    let (summary, linked) = import_into(Some(account(1, "renamed")));
    assert_eq!((summary.likes_set, summary.skipped.len()), (2, 0));
    assert_eq!(linked, account(1, "renamed"));

    let (summary, linked) = import_into(None);
    assert_eq!((summary.likes_set, summary.skipped.len()), (2, 0));
    assert_eq!(linked, account(1, "me"));
}

#[test]
fn the_librarys_order_survives_a_restore() {
    let ids = |lib: &Library| -> Vec<String> {
        let all = lib.tracks(&Default::default(), 0, 10);
        all.unwrap().into_iter().map(|t| t.id).collect()
    };
    let mut source = Library::open_in_memory().unwrap();
    // Stored at the same time, in the order of the likes rather than of their ids.
    let mut tracks = fake_sc_tracks(4, 1);
    tracks.swap(0, 3);
    source.execute(Command::UpsertScTracks { tracks }).unwrap();
    let mut target = Library::open_in_memory().unwrap();
    target.import_data(source.export_data().unwrap()).unwrap();
    assert_eq!(ids(&target), ids(&source));
}

#[test]
fn a_merged_crate_gets_new_tracks_at_the_end_in_the_exports_order() {
    let dir = tempfile::tempdir().unwrap();
    let crate_with = |file: &str, range: std::ops::Range<usize>| {
        let (mut lib, ids) = library_with_tracks(&dir.path().join(file), 8);
        let tracks: Vec<String> = ids[range].iter().map(|i| tid(*i)).collect();
        let id = lib.create_crate(None, "Set", CrateKind::Crate).unwrap();
        lib.add_to_crate(&id, &tracks).unwrap();
        (lib, id, tracks)
    };
    let (source, _, theirs) = crate_with("a.db", 3..7);
    let (mut lib, id, ours) = crate_with("b.db", 0..3);
    // Leaves a gap that one of the export's positions would fit into.
    lib.remove_from_crate(&id, &ours[1..2]).unwrap();

    lib.import_data(source.export_data().unwrap()).unwrap();
    let merged: Vec<String> = lib
        .crate_tracks(&id)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    let expected = [&ours[..1], &ours[2..], &theirs[..]].concat();
    assert_eq!(merged, expected);
}

#[test]
fn a_stub_gets_the_exports_soundcloud_data_but_stays_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let (source, ids) = library_with_tracks(&dir.path().join("a.db"), 2);
    let mut export = source.export_data().unwrap();
    for t in &mut export.tracks {
        t.soundcloud.title = Some(format!("Zebrafinch {}", t.sc_track_id));
    }

    let mut target = Library::open_in_memory().unwrap();
    // Track 0 is a stub here (SoundCloud no longer had it); track 1 is complete.
    target
        .execute(Command::UpsertScTracks {
            tracks: vec![scdj_core::ScTrackData {
                sc_track_id: ids[0],
                available: false,
                ..Default::default()
            }],
        })
        .unwrap();
    let mut full = fake_sc_tracks(2, 1).remove(1);
    full.title = Some("Local title".into());
    target
        .execute(Command::UpsertScTracks { tracks: vec![full] })
        .unwrap();

    let summary = target.import_data(export).unwrap();
    assert_eq!(summary.tracks_created, 0);
    assert_eq!(summary.tracks_updated, 1, "{summary:?}");
    let stub = target.track(&tid(ids[0])).unwrap().unwrap();
    assert_eq!(
        stub.sc_title.as_deref(),
        Some(format!("Zebrafinch {}", ids[0]).as_str())
    );
    assert!(!stub.sc_available);
    // The search index followed.
    let found = target
        .tracks(
            &LibraryQuery {
                text: Some("zebrafinch".into()),
                ..Default::default()
            },
            0,
            10,
        )
        .unwrap();
    assert_eq!(found.len(), 1);
    // A complete track is left alone.
    let kept = target.track(&tid(ids[1])).unwrap().unwrap();
    assert_eq!(kept.sc_title.as_deref(), Some("Local title"));
}

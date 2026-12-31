//! Saved exports: which lists were copied where, and the files that made.

use scdj_core::dev::fake_sc_tracks;
use scdj_core::ids::track_ids_for_soundcloud;
use scdj_core::{
    Command, CrateKind, DeviceKind, ExportSource, Library, NewSavedExport, ScLikeData,
    ScPlaylistData, Track,
};

fn export(source: ExportSource, device: &str, folder: &str) -> NewSavedExport {
    NewSavedExport {
        source,
        name: "Likes".into(),
        device_key: format!("uuid:{device}"),
        device_name: device.into(),
        device_kind: DeviceKind::Removable,
        folder: folder.into(),
        mount_point: "/media/stick".into(),
        mount_root: "/".into(),
    }
}

/// The current name and the track ids of a source.
fn listed(lib: &Library, source: &ExportSource) -> Option<(String, Vec<String>)> {
    let ids = |tracks: Vec<Track>| tracks.into_iter().map(|t| t.id).collect();
    lib.export_source_tracks(source)
        .unwrap()
        .map(|(name, tracks)| (name, ids(tracks)))
}

#[test]
fn saving_the_same_export_again_keeps_it_and_refreshes_its_names() {
    let lib = Library::open_in_memory().unwrap();
    let first = export(ExportSource::Tag { id: "t".into() }, "A", "Music");
    let id = lib.save_export(&first).unwrap();
    lib.record_exported_file(&id, "k1", "a.mp3").unwrap();
    lib.mark_export_synced(&id).unwrap();

    let renamed = NewSavedExport {
        name: "New name".into(),
        device_name: "New label".into(),
        mount_point: "/mnt".into(),
        ..first.clone()
    };
    assert_eq!(lib.save_export(&renamed).unwrap(), id);
    let saved = lib.saved_export(&id).unwrap().unwrap();
    assert_eq!(saved.name, "New name");
    assert_eq!(saved.device_name, "New label");
    assert_eq!(saved.mount_point, "/mnt");
    lib.set_export_mount(&id, "/other", "/sub").unwrap();
    let moved = lib.saved_export(&id).unwrap().unwrap();
    assert_eq!(
        (&*moved.mount_point, &*moved.mount_root),
        ("/other", "/sub")
    );
    assert_eq!(saved.source, first.source);
    assert_eq!(saved.device_kind, DeviceKind::Removable);
    assert!(saved.last_synced_at.is_some());
    assert_eq!(lib.exported_files(&id).unwrap().len(), 1);

    // Another list, device or folder is another export.
    for other in [
        export(ExportSource::Tag { id: "u".into() }, "A", "Music"),
        export(first.source.clone(), "B", "Music"),
        export(first.source.clone(), "A", "Music/2"),
    ] {
        assert_ne!(lib.save_export(&other).unwrap(), id);
    }
    assert_eq!(lib.saved_exports().unwrap().len(), 4);
}

#[test]
fn exports_are_listed_by_device_then_name() {
    let lib = Library::open_in_memory().unwrap();
    for (device, name) in [("b", "x"), ("A", "z"), ("A", "Y")] {
        let export = NewSavedExport {
            name: name.into(),
            ..export(ExportSource::Likes, device, name)
        };
        lib.save_export(&export).unwrap();
    }
    let exports = lib.saved_exports().unwrap();
    let names: Vec<_> = exports.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Y", "z", "x"]);
}

#[test]
fn deleting_an_export_forgets_its_files_and_later_records_do_nothing() {
    let lib = Library::open_in_memory().unwrap();
    let new = export(ExportSource::Likes, "A", "");
    let id = lib.save_export(&new).unwrap();
    lib.record_exported_file(&id, "k1", "a.mp3").unwrap();
    // A newer copy takes the place of the older one.
    lib.record_exported_file(&id, "k1", "a (2).mp3").unwrap();
    let files = lib.exported_files(&id).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files["k1"], "a (2).mp3");

    lib.delete_saved_export(&id).unwrap();
    assert_eq!(lib.saved_export(&id).unwrap(), None);
    assert!(lib.exported_files(&id).unwrap().is_empty());
    // The export may still be running.
    lib.record_exported_file(&id, "k2", "b.mp3").unwrap();
    lib.mark_export_synced(&id).unwrap();
    assert!(lib.exported_files(&id).unwrap().is_empty());
}

#[test]
fn a_skipped_track_is_remembered_until_it_is_copied() {
    let lib = Library::open_in_memory().unwrap();
    let id = lib
        .save_export(&export(ExportSource::Likes, "A", ""))
        .unwrap();
    for track in ["k1", "k1", "k2"] {
        lib.record_skipped_track(&id, track).unwrap();
    }
    assert_eq!(lib.skipped_tracks(&id).unwrap().len(), 2);
    lib.record_exported_file(&id, "k1", "a.mp3").unwrap();
    let skipped = lib.skipped_tracks(&id).unwrap();
    assert_eq!(skipped.into_iter().collect::<Vec<_>>(), ["k2"]);

    lib.delete_saved_export(&id).unwrap();
    lib.record_skipped_track(&id, "k3").unwrap();
    assert!(lib.skipped_tracks(&id).unwrap().is_empty());
}

#[test]
fn saved_exports_stay_on_this_device() {
    let lib = Library::open_in_memory().unwrap();
    lib.save_export(&export(ExportSource::Likes, "STICK", "Set folder"))
        .unwrap();
    assert!(lib.changes_since(0, 10).unwrap().is_empty());
    let json = serde_json::to_string(&lib.export_data().unwrap()).unwrap();
    assert!(!json.contains("Set folder"));
}

#[test]
fn sources_have_a_fixed_json_form() {
    for (source, json) in [
        (ExportSource::Library, r#"{"kind":"library"}"#),
        (ExportSource::Likes, r#"{"kind":"likes"}"#),
        (ExportSource::NotHeard, r#"{"kind":"notHeard"}"#),
        (ExportSource::Untagged, r#"{"kind":"untagged"}"#),
        (
            ExportSource::Tag { id: "t".into() },
            r#"{"kind":"tag","id":"t"}"#,
        ),
        (
            ExportSource::Crate { id: "c".into() },
            r#"{"kind":"crate","id":"c"}"#,
        ),
        (
            ExportSource::Playlist { id: 5 },
            r#"{"kind":"playlist","id":5}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&source).unwrap(), json);
        let read: ExportSource = serde_json::from_str(json).unwrap();
        assert_eq!(read, source);
    }
}

#[test]
fn a_source_lists_what_its_view_shows() {
    let mut lib = Library::open_in_memory().unwrap();
    let tracks = fake_sc_tracks(4, 1);
    let sc_ids: Vec<u64> = tracks.iter().map(|t| t.sc_track_id).collect();
    let ids = track_ids_for_soundcloud(&sc_ids);
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    let some = |name: &str, tracks: &[usize]| {
        let tracks = tracks.iter().map(|&i| ids[i].clone()).collect();
        Some((name.to_string(), tracks))
    };

    let techno = lib.create_tag(None, "Techno", None).unwrap();
    let hard = lib.create_tag(Some(&techno), "Hard", None).unwrap();
    lib.tag_tracks(&hard, &ids[1..2]).unwrap();
    let source = ExportSource::Tag { id: techno.clone() };
    assert_eq!(listed(&lib, &source), some("Techno", &[1]));
    let source = ExportSource::Tag { id: hard.clone() };
    assert_eq!(listed(&lib, &source), some("Techno › Hard", &[1]));

    let folder = lib.create_crate(None, "Gigs", CrateKind::Folder).unwrap();
    let set = lib
        .create_crate(Some(&folder), "Friday", CrateKind::Crate)
        .unwrap();
    lib.add_to_crate(&set, &[ids[3].clone(), ids[0].clone()])
        .unwrap();
    let set = ExportSource::Crate { id: set };
    assert_eq!(listed(&lib, &set), some("Gigs › Friday", &[3, 0]));
    assert_eq!(
        listed(&lib, &ExportSource::Crate { id: folder.clone() }),
        None
    );

    lib.execute(Command::SetScLikes {
        likes: vec![ScLikeData {
            sc_track_id: sc_ids[2],
            liked_at: None,
        }],
        unliked: vec![],
        complete: true,
    })
    .unwrap();
    assert_eq!(listed(&lib, &ExportSource::Likes), some("Likes", &[2]));

    let playlist = |sc_track_ids| Command::SetScPlaylists {
        playlists: vec![ScPlaylistData {
            sc_playlist_id: 5,
            title: "Mine".into(),
            sc_track_ids,
            ..ScPlaylistData::default()
        }],
        removed: vec![],
        complete: true,
    };
    let source = ExportSource::Playlist { id: 5 };
    assert_eq!(listed(&lib, &source), None);
    lib.execute(playlist(vec![sc_ids[1], sc_ids[0]])).unwrap();
    assert_eq!(listed(&lib, &source), some("Mine", &[1, 0]));

    // As they are now, not as they were.
    lib.record_play(sc_ids[0], 1, 60_000).unwrap();
    for (source, name, missing) in [
        (ExportSource::Library, "All tracks", None),
        (ExportSource::NotHeard, "Not heard yet", Some(0)),
        (ExportSource::Untagged, "Untagged", Some(1)),
    ] {
        let (found, tracks) = listed(&lib, &source).unwrap();
        assert_eq!(found, name);
        let expected = (0..4).filter(|i| Some(*i) != missing).count();
        assert_eq!(tracks.len(), expected);
        assert!(missing.is_none_or(|i| !tracks.contains(&ids[i])));
    }

    // Gone with what they were in.
    lib.delete_tag(&techno).unwrap();
    lib.delete_crate(&folder).unwrap();
    assert_eq!(listed(&lib, &ExportSource::Tag { id: hard }), None);
    assert_eq!(listed(&lib, &set), None);
}

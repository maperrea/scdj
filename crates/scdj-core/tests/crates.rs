//! Crates: folders and crates, tracks in them and their order (P4.7).

use scdj_core::dev::fake_sc_tracks;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{Command, CrateEntry, CrateKind, Error, Library, TrackScope};

/// A library with `count` fake tracks; returns their internal ids.
fn library_with_tracks(count: usize) -> (Library, Vec<String>) {
    let mut lib = Library::open_in_memory().unwrap();
    let tracks = fake_sc_tracks(count, 1);
    let ids = tracks
        .iter()
        .map(|t| track_id_for_soundcloud(t.sc_track_id))
        .collect();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    (lib, ids)
}

fn invalid(result: scdj_core::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Invalid(message)) => message,
        other => panic!("expected an invalid command, got {other:?}"),
    }
}

fn order(lib: &Library, crate_id: &str) -> Vec<String> {
    lib.crate_tracks(crate_id)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect()
}

fn new_crate(lib: &mut Library, name: &str) -> String {
    lib.create_crate(None, name, CrateKind::Crate).unwrap()
}

fn s(ids: &[&String]) -> Vec<String> {
    ids.iter().map(|i| (*i).clone()).collect()
}

#[test]
fn creating_renaming_and_nesting() {
    let mut lib = Library::open_in_memory().unwrap();
    let folder = lib
        .create_crate(None, "  Sets ", CrateKind::Folder)
        .unwrap();
    let inner = lib
        .create_crate(Some(&folder), "Friday", CrateKind::Crate)
        .unwrap();
    let crates = lib.crates().unwrap();
    assert_eq!(crates.len(), 2);
    let f = crates.iter().find(|c| c.id == folder).unwrap();
    assert_eq!(
        (f.name.as_str(), f.kind, f.parent_id.clone()),
        ("Sets", CrateKind::Folder, None)
    );
    let c = crates.iter().find(|c| c.id == inner).unwrap();
    assert_eq!(c.parent_id.as_deref(), Some(folder.as_str()));

    lib.rename_crate(&inner, "Saturday").unwrap();
    assert!(lib.crates().unwrap().iter().any(|c| c.name == "Saturday"));
    // Renaming to its own name in another case is fine.
    lib.rename_crate(&inner, "SATURDAY").unwrap();
}

#[test]
fn names_and_parents_are_checked() {
    let mut lib = Library::open_in_memory().unwrap();
    let folder = lib.create_crate(None, "Sets", CrateKind::Folder).unwrap();
    let a = new_crate(&mut lib, "A");
    assert!(invalid(lib.create_crate(None, "  ", CrateKind::Crate)).contains("empty"));
    assert!(invalid(lib.create_crate(None, &"x".repeat(65), CrateKind::Crate)).contains("longer"));
    // Unique per parent, case-insensitive, folders and crates share names.
    assert!(invalid(lib.create_crate(None, "a", CrateKind::Crate)).contains("already"));
    assert!(invalid(lib.create_crate(None, "SETS", CrateKind::Folder)).contains("already"));
    lib.create_crate(Some(&folder), "A", CrateKind::Crate)
        .unwrap();
    assert!(invalid(lib.rename_crate(&a, "sets")).contains("already"));
    // Parents must be live folders.
    assert!(invalid(lib.create_crate(Some(&a), "B", CrateKind::Crate)).contains("not a folder"));
    assert!(invalid(lib.create_crate(Some("nope"), "B", CrateKind::Crate)).contains("unknown"));
    assert!(invalid(lib.rename_crate("nope", "B")).contains("unknown"));
}

#[test]
fn moving_checks_cycles_and_names() {
    let mut lib = Library::open_in_memory().unwrap();
    let top = lib.create_crate(None, "Top", CrateKind::Folder).unwrap();
    let mid = lib
        .create_crate(Some(&top), "Mid", CrateKind::Folder)
        .unwrap();
    let leaf = lib
        .create_crate(Some(&mid), "Leaf", CrateKind::Crate)
        .unwrap();
    assert!(invalid(lib.move_crate(&top, Some(&top))).contains("into itself"));
    assert!(invalid(lib.move_crate(&top, Some(&mid))).contains("into itself"));
    assert!(invalid(lib.move_crate(&mid, Some(&leaf))).contains("not a folder"));
    assert!(invalid(lib.move_crate(&mid, Some("nope"))).contains("unknown"));

    lib.move_crate(&leaf, None).unwrap();
    assert_eq!(
        lib.crates()
            .unwrap()
            .iter()
            .find(|c| c.id == leaf)
            .unwrap()
            .parent_id,
        None
    );
    // A name clash at the target refuses the move.
    let other = lib
        .create_crate(Some(&top), "Leaf", CrateKind::Crate)
        .unwrap();
    assert!(invalid(lib.move_crate(&other, None)).contains("already"));
    lib.move_crate(&mid, None).unwrap();
}

#[test]
fn deleting_removes_the_subtree_but_keeps_tracks() {
    let (mut lib, ids) = library_with_tracks(3);
    let top = lib.create_crate(None, "Top", CrateKind::Folder).unwrap();
    let a = lib.create_crate(Some(&top), "A", CrateKind::Crate).unwrap();
    let sub = lib
        .create_crate(Some(&top), "Sub", CrateKind::Folder)
        .unwrap();
    let b = lib.create_crate(Some(&sub), "B", CrateKind::Crate).unwrap();
    let keep = new_crate(&mut lib, "Keep");
    lib.add_to_crate(&a, &ids).unwrap();
    lib.add_to_crate(&b, &ids[..1]).unwrap();
    lib.add_to_crate(&keep, &ids).unwrap();

    let mut gone = lib.delete_crate(&top).unwrap();
    gone.sort();
    let mut expected = vec![top.clone(), a.clone(), sub, b];
    expected.sort();
    assert_eq!(gone, expected);

    let left = lib.crates().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, keep);
    assert_eq!(left[0].track_count, 3);
    assert_eq!(
        lib.crate_ids_for_track(&ids[0]).unwrap(),
        vec![keep.clone()]
    );
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        3
    );
    assert!(invalid(lib.delete_crate(&top)).contains("unknown"));
    assert!(invalid(lib.add_to_crate(&a, &ids)).contains("unknown"));
}

#[test]
fn adding_appends_in_order_and_is_idempotent() {
    let (mut lib, ids) = library_with_tracks(5);
    let c = new_crate(&mut lib, "C");
    let added = lib
        .add_to_crate(&c, &[ids[3].clone(), ids[1].clone()])
        .unwrap();
    assert_eq!(added, s(&[&ids[3], &ids[1]]));
    // Already-present and repeated tracks are skipped; the rest append after the last.
    let added = lib
        .add_to_crate(
            &c,
            &[
                ids[1].clone(),
                ids[0].clone(),
                ids[0].clone(),
                ids[4].clone(),
            ],
        )
        .unwrap();
    assert_eq!(added, s(&[&ids[0], &ids[4]]));
    assert_eq!(order(&lib, &c), s(&[&ids[3], &ids[1], &ids[0], &ids[4]]));

    let seq = lib.changes_since(0, 1000).unwrap().len();
    assert!(lib.add_to_crate(&c, &ids[..2]).unwrap().is_empty());
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), seq);

    // Unknown tracks, folders, bad counts.
    assert!(invalid(lib.add_to_crate(&c, &["nope".to_string()])).contains("unknown track"));
    let folder = lib.create_crate(None, "F", CrateKind::Folder).unwrap();
    assert!(invalid(lib.add_to_crate(&folder, &ids)).contains("not a crate"));
    assert!(invalid(lib.add_to_crate(&c, &[])).contains("between 1 and"));
}

#[test]
fn adding_puts_feed_tracks_into_the_library() {
    let mut lib = Library::open_in_memory().unwrap();
    let tracks = fake_sc_tracks(1, 2);
    let id = track_id_for_soundcloud(tracks[0].sc_track_id);
    lib.execute(Command::UpsertFeedTracks { tracks }).unwrap();
    assert!(!lib.track(&id).unwrap().unwrap().in_library);
    let c = new_crate(&mut lib, "C");
    lib.add_to_crate(&c, std::slice::from_ref(&id)).unwrap();
    assert!(lib.track(&id).unwrap().unwrap().in_library);
    // Removing keeps it there.
    lib.remove_from_crate(&c, std::slice::from_ref(&id))
        .unwrap();
    assert!(lib.track(&id).unwrap().unwrap().in_library);
}

#[test]
fn a_track_can_be_in_several_crates() {
    let (mut lib, ids) = library_with_tracks(2);
    let a = new_crate(&mut lib, "B crate");
    let b = new_crate(&mut lib, "A crate");
    lib.add_to_crate(&a, &ids).unwrap();
    lib.add_to_crate(&b, &ids[..1]).unwrap();
    assert_eq!(
        lib.crate_ids_for_track(&ids[0]).unwrap(),
        vec![b.clone(), a.clone()]
    );
    assert_eq!(lib.crate_ids_for_track(&ids[1]).unwrap(), vec![a.clone()]);
    let counts: Vec<(String, u64)> = lib
        .crates()
        .unwrap()
        .into_iter()
        .map(|c| (c.id, c.track_count))
        .collect();
    assert!(counts.contains(&(a, 2)));
    assert!(counts.contains(&(b, 1)));
    // The tracks carry their tags etc. like any listing.
    let c = lib.crate_tracks(&counts[0].0).unwrap();
    assert!(!c.is_empty());
}

#[test]
fn removing_is_idempotent() {
    let (mut lib, ids) = library_with_tracks(3);
    let c = new_crate(&mut lib, "C");
    lib.add_to_crate(&c, &ids).unwrap();
    let removed = lib
        .remove_from_crate(&c, &[ids[1].clone(), "nope".to_string()])
        .unwrap();
    assert_eq!(removed, s(&[&ids[1]]));
    assert_eq!(order(&lib, &c), s(&[&ids[0], &ids[2]]));
    let seq = lib.changes_since(0, 1000).unwrap().len();
    assert!(lib.remove_from_crate(&c, &ids[1..2]).unwrap().is_empty());
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), seq);
    assert_eq!(lib.crates().unwrap()[0].track_count, 2);
}

#[test]
fn moving_tracks_within_a_crate() {
    let (mut lib, ids) = library_with_tracks(6);
    let c = new_crate(&mut lib, "C");
    lib.add_to_crate(&c, &ids).unwrap();
    let t = |i: usize| ids[i].clone();

    // Before another track.
    lib.move_in_crate(&c, &[t(4)], Some(&ids[1])).unwrap();
    assert_eq!(
        order(&lib, &c),
        s(&[&ids[0], &ids[4], &ids[1], &ids[2], &ids[3], &ids[5]])
    );
    // To the end.
    lib.move_in_crate(&c, &[t(0)], None).unwrap();
    assert_eq!(
        order(&lib, &c),
        s(&[&ids[4], &ids[1], &ids[2], &ids[3], &ids[5], &ids[0]])
    );
    // To the very start (before the first).
    lib.move_in_crate(&c, &[t(0)], Some(&ids[4])).unwrap();
    assert_eq!(
        order(&lib, &c),
        s(&[&ids[0], &ids[4], &ids[1], &ids[2], &ids[3], &ids[5]])
    );
    // A block keeps the given order.
    lib.move_in_crate(&c, &[t(5), t(2)], Some(&ids[4])).unwrap();
    assert_eq!(
        order(&lib, &c),
        s(&[&ids[0], &ids[5], &ids[2], &ids[4], &ids[1], &ids[3]])
    );
    // Block to the end.
    lib.move_in_crate(&c, &[t(0), t(5)], None).unwrap();
    assert_eq!(
        order(&lib, &c),
        s(&[&ids[2], &ids[4], &ids[1], &ids[3], &ids[0], &ids[5]])
    );
    // Repeated moves between the same two neighbours.
    for _ in 0..50 {
        lib.move_in_crate(&c, &[t(0)], Some(&ids[3])).unwrap();
        lib.move_in_crate(&c, &[t(1)], Some(&ids[0])).unwrap();
    }
    assert_eq!(order(&lib, &c)[..6].len(), 6);
    let o = order(&lib, &c);
    let pos = |i: usize| o.iter().position(|x| *x == ids[i]).unwrap();
    assert_eq!(pos(1) + 1, pos(0));
    assert_eq!(pos(0) + 1, pos(3));
}

#[test]
fn moving_in_a_crate_is_checked_and_skips_no_ops() {
    let (mut lib, ids) = library_with_tracks(3);
    let c = new_crate(&mut lib, "C");
    lib.add_to_crate(&c, &ids).unwrap();
    assert!(
        invalid(lib.move_in_crate(&c, &[ids[0].clone()], Some(&ids[0]))).contains("themselves")
    );
    assert!(
        invalid(lib.move_in_crate(&c, &[ids[0].clone()], Some("nope")))
            .contains("not in this crate")
    );
    assert!(
        invalid(lib.move_in_crate(&c, &["nope".to_string()], None)).contains("not in this crate")
    );
    let seq = lib.changes_since(0, 1000).unwrap().len();
    // Already last / already right before.
    lib.move_in_crate(&c, &[ids[2].clone()], None).unwrap();
    lib.move_in_crate(&c, &[ids[0].clone()], Some(&ids[1]))
        .unwrap();
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), seq);
}

#[test]
fn changes_are_logged_and_round_trip() {
    let (mut lib, ids) = library_with_tracks(2);
    let c = new_crate(&mut lib, "C");
    lib.add_to_crate(&c, &ids).unwrap();
    lib.move_in_crate(&c, &ids[1..], Some(&ids[0])).unwrap();
    lib.remove_from_crate(&c, &ids[..1]).unwrap();

    let changes = lib.changes_since(0, 100).unwrap();
    let find = |op: &str| changes.iter().find(|c| c.op == op).unwrap();
    let created = find("createCrate");
    assert_eq!(created.entity, "crate");
    assert_eq!(created.entity_id.as_deref(), Some(c.as_str()));
    let command: Command = serde_json::from_str(&created.data_json).unwrap();
    assert_eq!(
        command,
        Command::CreateCrate {
            id: c.clone(),
            parent_id: None,
            name: "C".into(),
            kind: CrateKind::Crate,
        }
    );
    assert!(created.data_json.contains("\"kind\":\"crate\""));

    let added = find("addToCrate");
    assert_eq!(added.entity, "crate_track");
    let Command::AddToCrate { crate_id, entries } = serde_json::from_str(&added.data_json).unwrap()
    else {
        panic!()
    };
    assert_eq!(crate_id, c);
    assert_eq!(entries.len(), 2);
    assert!(entries[0].position < entries[1].position);
    assert_eq!(
        entries[0],
        CrateEntry {
            track_id: ids[0].clone(),
            position: entries[0].position.clone()
        }
    );

    assert_eq!(find("moveInCrate").entity, "crate_track");
    assert_eq!(find("removeFromCrate").entity, "crate_track");
}

#[test]
fn a_failing_command_leaves_no_trace() {
    let (mut lib, ids) = library_with_tracks(2);
    let c = new_crate(&mut lib, "C");
    let seq = lib.changes_since(0, 1000).unwrap().len();
    // The second entry is unknown: the first must not stay.
    let result = lib.execute(Command::AddToCrate {
        crate_id: c.clone(),
        entries: vec![
            CrateEntry {
                track_id: ids[0].clone(),
                position: "a0".into(),
            },
            CrateEntry {
                track_id: "nope".into(),
                position: "a1".into(),
            },
        ],
    });
    assert!(result.is_err());
    assert!(order(&lib, &c).is_empty());
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), seq);
}

#[test]
fn tied_positions_are_listed_stably_and_can_be_moved_between() {
    let (mut lib, ids) = library_with_tracks(5);
    let c = new_crate(&mut lib, "C");
    // As after a sync: three tracks with the same position.
    let entry = |i: usize, p: &str| CrateEntry {
        track_id: ids[i].clone(),
        position: p.into(),
    };
    lib.execute(Command::AddToCrate {
        crate_id: c.clone(),
        entries: vec![
            entry(0, "a0"),
            entry(1, "a1"),
            entry(2, "a1"),
            entry(3, "a1"),
            entry(4, "a2"),
        ],
    })
    .unwrap();
    let mut tied = vec![ids[1].clone(), ids[2].clone(), ids[3].clone()];
    tied.sort();
    let mut expected = vec![ids[0].clone()];
    expected.extend(tied.clone());
    expected.push(ids[4].clone());
    assert_eq!(order(&lib, &c), expected);

    // Move the last of the tied tracks between the other two.
    lib.move_in_crate(&c, &[tied[2].clone()], Some(&tied[1]))
        .unwrap();
    let mut want = vec![
        ids[0].clone(),
        tied[0].clone(),
        tied[2].clone(),
        tied[1].clone(),
    ];
    want.push(ids[4].clone());
    assert_eq!(order(&lib, &c), want);
    // The result no longer depends on the tie-break.
    let positions: std::collections::HashSet<String> = lib
        .changes_since(0, 1000)
        .unwrap()
        .iter()
        .filter(|ch| ch.op == "moveInCrate")
        .flat_map(
            |ch| match serde_json::from_str::<Command>(&ch.data_json).unwrap() {
                Command::MoveInCrate { entries, .. } => entries.into_iter().map(|e| e.position),
                _ => unreachable!(),
            },
        )
        .collect();
    assert_eq!(positions.len(), 3);
}

#[test]
fn renaming_or_moving_to_the_same_place_writes_nothing() {
    let mut lib = Library::open_in_memory().unwrap();
    let folder = lib.create_crate(None, "F", CrateKind::Folder).unwrap();
    let c = lib
        .create_crate(Some(&folder), "C", CrateKind::Crate)
        .unwrap();
    let seq = lib.changes_since(0, 1000).unwrap().len();
    lib.rename_crate(&c, "  C ").unwrap();
    lib.move_crate(&c, Some(&folder)).unwrap();
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), seq);
    // Unknown items still fail.
    assert!(invalid(lib.rename_crate("nope", "X")).contains("unknown"));
}

#[test]
fn removing_returns_the_tracks_removed() {
    let (mut lib, ids) = library_with_tracks(3);
    let c = new_crate(&mut lib, "C");
    lib.add_to_crate(&c, &ids[..2]).unwrap();
    let removed = lib.remove_from_crate(&c, &ids).unwrap();
    assert_eq!(removed.len(), 2);
    assert!(lib.remove_from_crate(&c, &ids).unwrap().is_empty());
}

#[test]
fn a_move_may_rekey_neighbours_beyond_the_track_limit() {
    let (mut lib, ids) = library_with_tracks(1);
    let c = new_crate(&mut lib, "C");
    let entries = |n: usize| -> Vec<CrateEntry> {
        (0..n)
            .map(|i| CrateEntry {
                track_id: ids[0].clone(),
                position: format!("a{}", i % 9 + 1),
            })
            .collect()
    };
    // Past the tagging limit, but within what a move with re-keyed neighbours may carry:
    // it gets as far as applying (the track is not in the crate).
    let message = invalid(lib.execute(Command::MoveInCrate {
        crate_id: c.clone(),
        entries: entries(scdj_core::MAX_TAGGED_TRACKS + 1),
    }));
    assert!(message.contains("not in this crate"), "{message}");
    let message = invalid(lib.execute(Command::MoveInCrate {
        crate_id: c,
        entries: entries(2 * scdj_core::MAX_TAGGED_TRACKS + 1),
    }));
    assert!(message.contains("between 1 and"), "{message}");
}

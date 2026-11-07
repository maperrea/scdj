//! User tags: the tag tree, tagging tracks, and what they do to track listings.

use scdj_core::dev::fake_sc_tracks;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{Command, Error, Library, TagFilter, TrackFilter, TrackScope};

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

fn tag_ids_of(lib: &Library, track_id: &str) -> Vec<String> {
    lib.track(track_id).unwrap().unwrap().tag_ids
}

fn invalid(result: scdj_core::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Invalid(message)) => message,
        other => panic!("expected an invalid command, got {other:?}"),
    }
}

/// Makes a top-level tag.
fn root(lib: &mut Library, name: &str) -> String {
    lib.create_tag(None, name, None).unwrap()
}

/// Makes a tag under `parent`.
fn child(lib: &mut Library, parent: &str, name: &str) -> String {
    lib.create_tag(Some(parent), name, None).unwrap()
}

fn tag(lib: &Library, id: &str) -> scdj_core::Tag {
    lib.tags()
        .unwrap()
        .into_iter()
        .find(|t| t.id == id)
        .unwrap()
}

fn count_of(lib: &Library, id: &str) -> u64 {
    tag(lib, id).track_count
}

fn hotkeys_under(lib: &Library, parent: &str) -> Vec<Option<String>> {
    lib.tags()
        .unwrap()
        .into_iter()
        .filter(|t| t.parent_id.as_deref() == Some(parent))
        .map(|t| t.hotkey)
        .collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

/// The ids of the tracks a listing shows, sorted.
fn listed(lib: &Library, scope: TrackScope, filter: &TrackFilter) -> Vec<String> {
    sorted(
        lib.tracks(None, scope, filter, None, 0, 100)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect(),
    )
}

fn in_tag(id: &str) -> TrackScope {
    TrackScope::Tag { tag_id: id.into() }
}

#[test]
fn changes_are_logged_and_round_trip() {
    let (mut lib, ids) = library_with_tracks(1);
    let mood = lib.create_tag(None, "Mood", Some("#ff0000")).unwrap();
    let dark = lib.create_tag(Some(&mood), "Dark", None).unwrap();
    let light = lib.create_tag(Some(&mood), "Light", None).unwrap();
    lib.tag_tracks(&dark, &ids).unwrap();
    lib.move_tag(&light, None).unwrap();
    lib.set_tag_children_exclusive(&mood, true).unwrap();

    let changes = lib.changes_since(0, 100).unwrap();
    let find = |op: &str| changes.iter().find(|c| c.op == op).unwrap();
    let command_of = |op: &str| -> Command { serde_json::from_str(&find(op).data_json).unwrap() };

    let creates: Vec<_> = changes.iter().filter(|c| c.op == "createTag").collect();
    let created = creates[0];
    assert_eq!(created.entity, "tag");
    assert_eq!(created.entity_id.as_deref(), Some(mood.as_str()));
    assert_eq!(
        serde_json::from_str::<Command>(&created.data_json).unwrap(),
        Command::CreateTag {
            id: mood.clone(),
            parent_id: None,
            name: "Mood".into(),
            color: Some("#ff0000".into()),
            hotkey: None,
        }
    );
    assert!(created.data_json.contains("\"parentId\":null"));
    assert_eq!(
        serde_json::from_str::<Command>(&creates[1].data_json).unwrap(),
        Command::CreateTag {
            id: dark.clone(),
            parent_id: Some(mood.clone()),
            name: "Dark".into(),
            color: None,
            hotkey: Some("1".into()),
        }
    );

    let tagged = find("tagTracks");
    assert_eq!(tagged.entity, "track_tag");
    assert_eq!(
        command_of("tagTracks"),
        Command::TagTracks {
            tag_id: dark,
            track_ids: ids
        }
    );
    assert_eq!(find("moveTag").entity, "tag");
    assert_eq!(
        command_of("moveTag"),
        Command::MoveTag {
            id: light,
            parent_id: None
        }
    );
    assert_eq!(find("setTagChildrenExclusive").entity, "tag");
    assert_eq!(
        command_of("setTagChildrenExclusive"),
        Command::SetTagChildrenExclusive {
            id: mood,
            children_exclusive: true
        }
    );
}

#[test]
fn names_are_unique_among_siblings_ignoring_case() {
    let mut lib = Library::open_in_memory().unwrap();
    let mood = root(&mut lib, "Mood");
    let other = root(&mut lib, "Set position");
    assert!(invalid(lib.create_tag(None, " mood ", None)).contains("already"));
    assert!(invalid(lib.create_tag(None, "   ", None)).contains("empty"));
    assert!(invalid(lib.create_tag(None, &"x".repeat(65), None)).contains("64"));
    assert!(invalid(lib.create_tag(None, "Bad", Some("red"))).contains("colour"));
    assert!(invalid(lib.rename_tag(&other, "MOOD")).contains("already"));
    // Renaming to a different case of its own name is fine.
    lib.rename_tag(&mood, "MOOD").unwrap();

    let dark = child(&mut lib, &mood, "Dark");
    assert!(invalid(lib.create_tag(Some(&mood), "dark", None)).contains("already"));
    // The same name under another parent (or at the top level) is fine.
    child(&mut lib, &other, "dark");
    root(&mut lib, "Dark");
    lib.rename_tag(&dark, "DARK").unwrap();
    let light = child(&mut lib, &mood, "Light");
    assert!(invalid(lib.rename_tag(&light, "dark")).contains("already"));
    // A deleted tag's name is free again.
    lib.delete_tag(&dark).unwrap();
    child(&mut lib, &mood, "Dark");
    // The parent has to exist.
    assert!(invalid(lib.create_tag(Some("nope"), "x", None)).contains("unknown tag"));
}

#[test]
fn hotkeys_are_given_out_and_stolen_among_siblings() {
    let mut lib = Library::open_in_memory().unwrap();
    let parent = root(&mut lib, "Mood");
    // Top-level tags have no tag key.
    assert_eq!(tag(&lib, &parent).hotkey, None);
    let tags: Vec<String> = (1..=10)
        .map(|n| child(&mut lib, &parent, &format!("t{n}")))
        .collect();
    let mut expected: Vec<Option<String>> = (1..=9).map(|d| Some(d.to_string())).collect();
    expected.push(None);
    assert_eq!(hotkeys_under(&lib, &parent), expected);

    // The tenth takes 3 from the third.
    lib.set_tag_hotkey(&tags[9], Some("3")).unwrap();
    expected[2] = None;
    expected[9] = Some("3".into());
    assert_eq!(hotkeys_under(&lib, &parent), expected);

    lib.set_tag_hotkey(&tags[9], None).unwrap();
    expected[9] = None;
    assert_eq!(hotkeys_under(&lib, &parent), expected);
    assert!(invalid(lib.set_tag_hotkey(&tags[0], Some("0"))).contains("hotkey"));
    assert!(invalid(lib.set_tag_hotkey(&tags[0], Some("a"))).contains("hotkey"));

    // Top-level tags can't be given one.
    assert!(invalid(lib.set_tag_hotkey(&parent, Some("1"))).contains("no tag key"));
    assert!(
        invalid(lib.execute(Command::CreateTag {
            id: "x".into(),
            parent_id: None,
            name: "x".into(),
            color: None,
            hotkey: Some("1".into()),
        }))
        .contains("no tag key")
    );

    // Another parent has its own digits; so do grandchildren.
    let other = root(&mut lib, "Other");
    let first = child(&mut lib, &other, "x");
    assert_eq!(tag(&lib, &first).hotkey.as_deref(), Some("1"));
    let grand = child(&mut lib, &tags[0], "deep");
    assert_eq!(tag(&lib, &grand).hotkey.as_deref(), Some("1"));
}

#[test]
fn exclusive_children_hold_one_tag_per_track() {
    let (mut lib, ids) = library_with_tracks(2);
    let position = root(&mut lib, "Set position");
    lib.set_tag_children_exclusive(&position, true).unwrap();
    assert!(tag(&lib, &position).children_exclusive);
    let opener = child(&mut lib, &position, "opener");
    let peak = child(&mut lib, &position, "peak");
    lib.tag_tracks(&opener, &ids).unwrap();
    lib.tag_tracks(&peak, &ids[..1]).unwrap();
    assert_eq!(tag_ids_of(&lib, &ids[0]), vec![peak.clone()]);
    assert_eq!(tag_ids_of(&lib, &ids[1]), vec![opener.clone()]);
    // Tagging the parent itself is no sibling of its children.
    lib.tag_tracks(&position, &ids[..1]).unwrap();
    assert_eq!(
        tag_ids_of(&lib, &ids[0]),
        vec![position.clone(), peak.clone()]
    );

    // Grandchildren aren't restricted by the grandparent.
    let deep = child(&mut lib, &peak, "late");
    lib.tag_tracks(&deep, &ids[..1]).unwrap();
    assert_eq!(tag_ids_of(&lib, &ids[0]).len(), 3);

    // Not exclusive: it can't become so while a track has two children.
    let free = root(&mut lib, "Mood");
    let a = child(&mut lib, &free, "a");
    let b = child(&mut lib, &free, "b");
    lib.tag_tracks(&a, &ids).unwrap();
    lib.tag_tracks(&b, &ids[..1]).unwrap();
    let message = invalid(lib.set_tag_children_exclusive(&free, true));
    assert!(
        message.contains("1 tracks have more than one tag"),
        "{message}"
    );
    assert!(!tag(&lib, &free).children_exclusive);
    lib.untag_tracks(&b, &ids).unwrap();
    lib.set_tag_children_exclusive(&free, true).unwrap();
    assert!(tag(&lib, &free).children_exclusive);
    lib.set_tag_children_exclusive(&free, false).unwrap();
    assert!(!tag(&lib, &free).children_exclusive);
}

#[test]
fn merging_moves_tracks_and_removes_the_source() {
    let (mut lib, ids) = library_with_tracks(3);
    let mood = root(&mut lib, "Mood");
    let dark = child(&mut lib, &mood, "Dark");
    let gloomy = child(&mut lib, &mood, "Gloomy");
    lib.tag_tracks(&dark, &ids[..2]).unwrap();
    lib.tag_tracks(&gloomy, &ids[1..]).unwrap();

    assert!(invalid(lib.merge_tags(&dark, &dark)).contains("itself"));
    lib.merge_tags(&gloomy, &dark).unwrap();
    for id in &ids {
        assert_eq!(tag_ids_of(&lib, id), vec![dark.clone()]);
    }
    assert_eq!(count_of(&lib, &dark), 3);
    assert!(invalid(lib.rename_tag(&gloomy, "x")).contains("unknown tag"));
    assert!(lib.tags().unwrap().iter().all(|t| t.id != gloomy));
}

#[test]
fn merging_a_tag_into_its_parent_frees_its_name_for_its_children() {
    let (mut lib, ids) = library_with_tracks(1);
    let techno = root(&mut lib, "Techno");
    let dark = child(&mut lib, &techno, "Dark");
    let inner = child(&mut lib, &dark, "Dark");
    lib.tag_tracks(&inner, &ids).unwrap();

    lib.merge_tags(&dark, &techno).unwrap();
    assert_eq!(
        tag(&lib, &inner).parent_id.as_deref(),
        Some(techno.as_str())
    );
    assert!(lib.tags().unwrap().iter().all(|t| t.id != dark));
    assert_eq!(tag_ids_of(&lib, &ids[0]), vec![inner.clone()]);
}

#[test]
fn merging_re_parents_the_children() {
    let (mut lib, ids) = library_with_tracks(2);
    let techno = root(&mut lib, "Techno");
    let hard = root(&mut lib, "Hard Techno");
    let industrial = child(&mut lib, &hard, "Industrial");
    let acid = child(&mut lib, &hard, "Acid");
    let raw = child(&mut lib, &techno, "Raw");
    lib.tag_tracks(&industrial, &ids[..1]).unwrap();
    lib.tag_tracks(&hard, &ids[1..]).unwrap();
    // industrial and acid have digits 1 and 2; raw has 1 under techno.
    assert_eq!(tag(&lib, &industrial).hotkey.as_deref(), Some("1"));
    assert_eq!(tag(&lib, &raw).hotkey.as_deref(), Some("1"));

    lib.merge_tags(&hard, &techno).unwrap();
    assert_eq!(
        tag(&lib, &industrial).parent_id.as_deref(),
        Some(techno.as_str())
    );
    assert_eq!(tag(&lib, &acid).parent_id.as_deref(), Some(techno.as_str()));
    // Raw kept 1; industrial's digit clashed and went; acid's 2 was free.
    assert_eq!(tag(&lib, &raw).hotkey.as_deref(), Some("1"));
    assert_eq!(tag(&lib, &industrial).hotkey, None);
    assert_eq!(tag(&lib, &acid).hotkey.as_deref(), Some("2"));
    // The tracks of the source went to the target; counts include the children.
    assert_eq!(tag_ids_of(&lib, &ids[1]), vec![techno.clone()]);
    assert_eq!(count_of(&lib, &techno), 2);
    assert_eq!(
        listed(&lib, in_tag(&techno), &Default::default()),
        sorted(ids.clone())
    );

    // Into its own descendant: refused.
    assert!(invalid(lib.merge_tags(&techno, &industrial)).contains("inside"));
    // Children with the same name: refused, nothing changed.
    let other = root(&mut lib, "Other");
    child(&mut lib, &other, "Raw");
    let before = lib.tags().unwrap();
    assert!(invalid(lib.merge_tags(&other, &techno)).contains("Raw"));
    assert_eq!(lib.tags().unwrap(), before);
}

#[test]
fn merging_refuses_exclusive_violations() {
    let (mut lib, ids) = library_with_tracks(2);
    let position = root(&mut lib, "Position");
    lib.set_tag_children_exclusive(&position, true).unwrap();
    let opener = child(&mut lib, &position, "opener");
    let peak = child(&mut lib, &position, "peak");
    let closer = child(&mut lib, &position, "closer");
    lib.tag_tracks(&peak, &ids[..1]).unwrap();
    lib.tag_tracks(&closer, &ids[1..]).unwrap();
    // Within the exclusive parent, merging is fine.
    lib.merge_tags(&closer, &peak).unwrap();
    assert_eq!(count_of(&lib, &peak), 2);

    // From outside into an exclusive parent: refused when a track would hold two.
    let mood = root(&mut lib, "Mood");
    let dark = child(&mut lib, &mood, "Dark");
    lib.tag_tracks(&dark, &ids[..1]).unwrap();
    lib.tag_tracks(&opener, &ids[..1]).unwrap();
    let message = invalid(lib.merge_tags(&dark, &peak));
    assert!(message.contains("more than one tag"), "{message}");
    assert!(lib.tags().unwrap().iter().any(|t| t.id == dark));
    assert_eq!(tag_ids_of(&lib, &ids[0]).len(), 2);
    // A merge that leaves every track with one child is fine.
    lib.merge_tags(&dark, &opener).unwrap();
    assert_eq!(tag_ids_of(&lib, &ids[0]), vec![opener.clone()]);

    // Merging into the exclusive parent itself moves the source's children under it.
    lib.untag_tracks(&peak, &ids).unwrap();
    let x = root(&mut lib, "X");
    let (x1, x2) = (child(&mut lib, &x, "x1"), child(&mut lib, &x, "x2"));
    lib.tag_tracks(&x1, &ids[1..]).unwrap();
    lib.tag_tracks(&x2, &ids[1..]).unwrap();
    let message = invalid(lib.merge_tags(&x, &position));
    assert!(message.contains("Position"), "{message}");
    assert_eq!(tag(&lib, &x1).parent_id.as_deref(), Some(x.as_str()));
    lib.untag_tracks(&x2, &ids[1..]).unwrap();
    lib.merge_tags(&x, &position).unwrap();
    assert_eq!(tag(&lib, &x1).parent_id.as_deref(), Some(position.as_str()));
}

#[test]
fn moving_re_parents_a_tag_and_keeps_its_tracks() {
    let (mut lib, ids) = library_with_tracks(2);
    let techno = root(&mut lib, "Techno");
    let hard = child(&mut lib, &techno, "Hard");
    let industrial = child(&mut lib, &hard, "Industrial");
    let house = root(&mut lib, "House");
    lib.tag_tracks(&industrial, &ids[..1]).unwrap();

    // Into itself or something inside it.
    assert!(invalid(lib.move_tag(&techno, Some(&techno))).contains("inside"));
    assert!(invalid(lib.move_tag(&techno, Some(&industrial))).contains("inside"));
    assert!(invalid(lib.move_tag(&hard, Some(&industrial))).contains("inside"));
    assert!(invalid(lib.move_tag(&hard, Some("nope"))).contains("unknown tag"));

    lib.move_tag(&hard, Some(&house)).unwrap();
    assert_eq!(tag(&lib, &hard).parent_id.as_deref(), Some(house.as_str()));
    assert_eq!(count_of(&lib, &techno), 0);
    assert_eq!(count_of(&lib, &house), 1);
    assert_eq!(tag_ids_of(&lib, &ids[0]), vec![industrial.clone()]);
    assert_eq!(
        listed(&lib, in_tag(&house), &Default::default()),
        vec![ids[0].clone()]
    );

    // Moving to where it already is changes nothing and logs nothing.
    let logged = lib.changes_since(0, 1000).unwrap().len();
    lib.move_tag(&hard, Some(&house)).unwrap();
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), logged);
}

#[test]
fn moving_checks_names_and_handles_hotkeys() {
    let mut lib = Library::open_in_memory().unwrap();
    let a = root(&mut lib, "A");
    let b = root(&mut lib, "B");
    let a1 = child(&mut lib, &a, "one"); // key 1
    let a2 = child(&mut lib, &a, "two"); // key 2
    let b1 = child(&mut lib, &b, "uno"); // key 1
    let dup = child(&mut lib, &b, "ONE"); // key 2
    assert!(invalid(lib.move_tag(&dup, Some(&a))).contains("already"));
    assert!(invalid(lib.move_tag(&a1, Some(&b))).contains("already"));
    // To the top level: a name clash there, too.
    let top = root(&mut lib, "two");
    assert!(invalid(lib.move_tag(&a2, None)).contains("already"));
    lib.delete_tag(&top).unwrap();
    lib.delete_tag(&dup).unwrap();
    let b2 = child(&mut lib, &b, "dos"); // key 2
    assert_eq!(tag(&lib, &b2).hotkey.as_deref(), Some("2"));

    // Keys 1 and 2 are taken under B: the moved tags lose theirs.
    lib.move_tag(&a1, Some(&b)).unwrap();
    assert_eq!(tag(&lib, &a1).hotkey, None);
    lib.move_tag(&a2, Some(&b)).unwrap();
    assert_eq!(tag(&lib, &a2).hotkey, None);
    assert_eq!(tag(&lib, &b1).hotkey.as_deref(), Some("1"));
    assert_eq!(tag(&lib, &b2).hotkey.as_deref(), Some("2"));

    // Where the key is free it stays.
    let c = root(&mut lib, "C");
    let c1 = child(&mut lib, &c, "x"); // key 1
    let d = root(&mut lib, "D");
    child(&mut lib, &d, "y"); // key 1
    let d2 = child(&mut lib, &d, "z"); // key 2
    lib.move_tag(&d2, Some(&c)).unwrap();
    assert_eq!(tag(&lib, &d2).hotkey.as_deref(), Some("2"));
    assert_eq!(tag(&lib, &c1).hotkey.as_deref(), Some("1"));

    // To the top level the key goes.
    lib.move_tag(&d2, None).unwrap();
    assert_eq!(tag(&lib, &d2).parent_id, None);
    assert_eq!(tag(&lib, &d2).hotkey, None);
}

#[test]
fn moving_into_an_exclusive_parent_is_refused_when_a_track_would_hold_two() {
    let (mut lib, ids) = library_with_tracks(2);
    let position = root(&mut lib, "Position");
    lib.set_tag_children_exclusive(&position, true).unwrap();
    let opener = child(&mut lib, &position, "opener");
    let mood = root(&mut lib, "Mood");
    let dark = child(&mut lib, &mood, "Dark");
    lib.tag_tracks(&opener, &ids[..1]).unwrap();
    lib.tag_tracks(&dark, &ids).unwrap();

    let logged = lib.changes_since(0, 1000).unwrap().len();
    let message = invalid(lib.move_tag(&dark, Some(&position)));
    assert!(message.contains("Position"), "{message}");
    // Nothing changed.
    assert_eq!(tag(&lib, &dark).parent_id.as_deref(), Some(mood.as_str()));
    assert_eq!(tag(&lib, &dark).hotkey.as_deref(), Some("1"));
    assert_eq!(lib.changes_since(0, 1000).unwrap().len(), logged);
    assert_eq!(tag_ids_of(&lib, &ids[0]).len(), 2);

    // Once no track holds both, it works.
    lib.untag_tracks(&dark, &ids[..1]).unwrap();
    lib.move_tag(&dark, Some(&position)).unwrap();
    assert_eq!(
        tag(&lib, &dark).parent_id.as_deref(),
        Some(position.as_str())
    );
}

#[test]
fn deleting_hides_tags_everywhere() {
    let (mut lib, ids) = library_with_tracks(2);
    let mood = root(&mut lib, "Mood");
    let dark = child(&mut lib, &mood, "Dark");
    let light = child(&mut lib, &mood, "Light");
    lib.tag_tracks(&dark, &ids).unwrap();
    lib.tag_tracks(&light, &ids[..1]).unwrap();

    lib.delete_tag(&light).unwrap();
    assert_eq!(tag_ids_of(&lib, &ids[0]), vec![dark.clone()]);
    assert_eq!(lib.tags().unwrap().len(), 2);
    assert!(invalid(lib.tag_tracks(&light, &ids)).contains("unknown tag"));

    lib.delete_tag(&mood).unwrap();
    assert!(lib.tags().unwrap().is_empty());
    assert!(tag_ids_of(&lib, &ids[0]).is_empty());
    assert_eq!(
        lib.track_count(
            None,
            TrackScope::Untagged { as_of: None },
            &Default::default()
        )
        .unwrap(),
        2
    );
    assert!(invalid(lib.create_tag(Some(&mood), "x", None)).contains("unknown tag"));
    // The name can be used again.
    root(&mut lib, "Mood");
}

#[test]
fn deleting_removes_the_whole_subtree() {
    let (mut lib, ids) = library_with_tracks(3);
    let techno = root(&mut lib, "Techno");
    let hard = child(&mut lib, &techno, "Hard");
    let industrial = child(&mut lib, &hard, "Industrial");
    let house = root(&mut lib, "House");
    lib.tag_tracks(&techno, &ids[..1]).unwrap();
    lib.tag_tracks(&hard, &ids[1..2]).unwrap();
    lib.tag_tracks(&industrial, &ids[2..]).unwrap();
    lib.tag_tracks(&house, &ids[..1]).unwrap();

    let outcome = lib
        .execute(Command::DeleteTag { id: techno.clone() })
        .unwrap();
    assert_eq!(outcome.ids, vec![techno.clone()]);
    let remaining: Vec<String> = lib.tags().unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(remaining, vec![house.clone()]);
    assert_eq!(tag_ids_of(&lib, &ids[0]), vec![house]);
    assert!(tag_ids_of(&lib, &ids[1]).is_empty());
    assert!(tag_ids_of(&lib, &ids[2]).is_empty());
    for gone in [&techno, &hard, &industrial] {
        assert!(invalid(lib.rename_tag(gone, "x")).contains("unknown tag"));
    }
    // Their rows are physically gone too.
    let db_rows = lib
        .track_count(
            None,
            TrackScope::Untagged { as_of: None },
            &Default::default(),
        )
        .unwrap();
    assert_eq!(db_rows, 2);
}

#[test]
fn track_rows_carry_their_tags_in_order() {
    let (mut lib, ids) = library_with_tracks(1);
    let first = root(&mut lib, "First");
    let second = root(&mut lib, "Second");
    let b = child(&mut lib, &first, "b");
    let a = child(&mut lib, &first, "a");
    let z = child(&mut lib, &second, "z");
    // Tagged in a different order than they are created.
    for tag in [&z, &a, &b] {
        lib.tag_tracks(tag, &ids).unwrap();
    }
    let expected = vec![b, a, z];
    assert_eq!(tag_ids_of(&lib, &ids[0]), expected);
    let listed = lib
        .tracks(None, TrackScope::All, &Default::default(), None, 0, 10)
        .unwrap();
    assert_eq!(listed[0].tag_ids, expected);
    // The batched lookup agrees, and leaves out untagged and unknown tracks.
    let found = lib
        .tag_ids_for(&[ids[0].clone(), "nope".to_string()])
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[&ids[0]], expected);
}

#[test]
fn untagged_scope_lists_library_tracks_without_tags() {
    let (mut lib, ids) = library_with_tracks(3);
    let dark = lib.create_tag(None, "Dark", None).unwrap();
    assert_eq!(
        lib.track_count(
            None,
            TrackScope::Untagged { as_of: None },
            &Default::default()
        )
        .unwrap(),
        3
    );
    lib.tag_tracks(&dark, &ids[..1]).unwrap();
    assert_eq!(
        lib.track_count(
            None,
            TrackScope::Untagged { as_of: None },
            &Default::default()
        )
        .unwrap(),
        2
    );
    let listed = lib
        .tracks(
            None,
            TrackScope::Untagged { as_of: None },
            &Default::default(),
            None,
            0,
            10,
        )
        .unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|t| t.id != ids[0]));
    // Text search works too.
    let title = listed[0].title().to_string();
    let found = lib
        .tracks(
            Some(&title),
            TrackScope::Untagged { as_of: None },
            &Default::default(),
            None,
            0,
            10,
        )
        .unwrap();
    assert!(found.iter().any(|t| t.id == listed[0].id));
    assert_eq!(
        lib.track_count(
            Some("zzzzqqq"),
            TrackScope::Untagged { as_of: None },
            &Default::default()
        )
        .unwrap(),
        0
    );
    lib.untag_tracks(&dark, &ids[..1]).unwrap();
    assert_eq!(
        lib.track_count(
            None,
            TrackScope::Untagged { as_of: None },
            &Default::default()
        )
        .unwrap(),
        3
    );
}

#[test]
fn tag_scopes_include_everything_below_the_tag() {
    let (mut lib, ids) = library_with_tracks(5);
    let mood = root(&mut lib, "Mood");
    let dark = child(&mut lib, &mood, "Dark");
    let deep = child(&mut lib, &dark, "Deeper");
    let happy = child(&mut lib, &mood, "Happy");
    let set = root(&mut lib, "Set");
    let warm = child(&mut lib, &set, "Warm");
    lib.tag_tracks(&mood, &ids[..1]).unwrap();
    lib.tag_tracks(&dark, &ids[1..2]).unwrap();
    lib.tag_tracks(&deep, &ids[2..3]).unwrap();
    lib.tag_tracks(&happy, &ids[1..2]).unwrap();
    lib.tag_tracks(&warm, &ids[4..]).unwrap();
    let none = TrackFilter::default();

    // The parent itself, children and grandchildren; a track twice below counts once.
    assert_eq!(
        listed(&lib, in_tag(&mood), &none),
        sorted(ids[..3].to_vec())
    );
    assert_eq!(
        listed(&lib, in_tag(&dark), &none),
        sorted(ids[1..3].to_vec())
    );
    assert_eq!(listed(&lib, in_tag(&deep), &none), vec![ids[2].clone()]);
    assert_eq!(listed(&lib, in_tag(&happy), &none), vec![ids[1].clone()]);
    assert_eq!(listed(&lib, in_tag(&warm), &none), vec![ids[4].clone()]);
    assert_eq!(lib.track_count(None, in_tag(&mood), &none).unwrap(), 3);
    assert_eq!(lib.track_count(None, in_tag("nope"), &none).unwrap(), 0);

    // Text search combines with the scope.
    let title = lib.track(&ids[0]).unwrap().unwrap().title().to_string();
    let found = lib
        .tracks(Some(&title), in_tag(&mood), &none, None, 0, 10)
        .unwrap();
    assert!(found.iter().any(|t| t.id == ids[0]));
    assert_eq!(
        lib.track_count(Some("zzzzqqq"), in_tag(&mood), &none)
            .unwrap(),
        0
    );

    // Deleted descendants drop out.
    lib.delete_tag(&dark).unwrap();
    assert_eq!(
        listed(&lib, in_tag(&mood), &none),
        sorted(vec![ids[0].clone(), ids[1].clone()])
    );
    assert_eq!(lib.track_count(None, in_tag(&dark), &none).unwrap(), 0);
    assert_eq!(listed(&lib, in_tag(&deep), &none), Vec::<String>::new());
}

#[test]
fn tag_counts_include_descendants_once_and_skip_deleted_and_non_library_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut lib = Library::open(&path).unwrap();
    let tracks = fake_sc_tracks(4, 1);
    let ids: Vec<String> = tracks
        .iter()
        .map(|t| track_id_for_soundcloud(t.sc_track_id))
        .collect();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    let mood = root(&mut lib, "Mood");
    let dark = child(&mut lib, &mood, "Dark");
    let deep = child(&mut lib, &dark, "Deeper");
    let happy = child(&mut lib, &mood, "Happy");
    lib.tag_tracks(&dark, &ids).unwrap();
    // ids[0] is below Mood three times over, and counts once.
    lib.tag_tracks(&deep, &ids[..1]).unwrap();
    lib.tag_tracks(&happy, &ids[..1]).unwrap();
    lib.tag_tracks(&mood, &ids[..1]).unwrap();
    assert_eq!(count_of(&lib, &mood), 4);
    assert_eq!(count_of(&lib, &dark), 4);
    assert_eq!(count_of(&lib, &deep), 1);
    assert_eq!(count_of(&lib, &happy), 1);

    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("UPDATE track SET deleted_at = 1 WHERE id = ?1", [&ids[0]])
        .unwrap();
    db.execute("UPDATE track SET in_library = 0 WHERE id = ?1", [&ids[1]])
        .unwrap();
    assert_eq!(count_of(&lib, &mood), 2);
    assert_eq!(count_of(&lib, &dark), 2);
    assert_eq!(count_of(&lib, &deep), 0);
    assert_eq!(count_of(&lib, &happy), 0);
}

#[test]
fn tag_filter_matches_any_or_all_tags() {
    let (mut lib, ids) = library_with_tracks(5);
    let mood = root(&mut lib, "Mood");
    let dark = child(&mut lib, &mood, "Dark");
    let happy = child(&mut lib, &mood, "Happy");
    // ids[0]: dark; ids[1]: dark + happy; ids[2]: happy; ids[3], ids[4]: untagged.
    lib.tag_tracks(&dark, &ids[..2]).unwrap();
    lib.tag_tracks(&happy, &ids[1..3]).unwrap();

    let filter = |tag_ids: &[&String], match_all: bool| TrackFilter {
        tags: TagFilter {
            tag_ids: tag_ids.iter().map(|id| id.to_string()).collect(),
            match_all,
        },
        ..Default::default()
    };
    let listed = |lib: &Library, query: Option<&str>, scope: TrackScope, f: &TrackFilter| {
        let mut found: Vec<String> = lib
            .tracks(query, scope, f, None, 0, 10)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        found.sort();
        found
    };
    let all_scope = || TrackScope::All;

    let any = filter(&[&dark, &happy], false);
    assert_eq!(
        listed(&lib, None, all_scope(), &any),
        sorted(ids[..3].to_vec())
    );
    // Counts and the order snapshot agree with the listing.
    assert_eq!(lib.track_count(None, all_scope(), &any).unwrap(), 3);
    assert_eq!(
        lib.track_order(None, all_scope(), &any, None)
            .unwrap()
            .len(),
        3
    );

    let every = filter(&[&dark, &happy], true);
    assert_eq!(
        listed(&lib, None, all_scope(), &every),
        vec![ids[1].clone()]
    );
    assert_eq!(lib.track_count(None, all_scope(), &every).unwrap(), 1);
    assert_eq!(
        lib.track_order(None, all_scope(), &every, None)
            .unwrap()
            .len(),
        1
    );
    // Repeated ids don't make "all" unreachable.
    let repeated = filter(&[&dark, &dark], true);
    assert_eq!(lib.track_count(None, all_scope(), &repeated).unwrap(), 2);

    // An empty filter adds nothing, whatever `match_all` says.
    let empty = TrackFilter {
        tags: TagFilter {
            tag_ids: vec![],
            match_all: true,
        },
        ..Default::default()
    };
    assert_eq!(lib.track_count(None, all_scope(), &empty).unwrap(), 5);

    // Combined with scopes and the text query.
    let dark_only = filter(&[&dark], false);
    assert_eq!(
        lib.track_count(None, in_tag(&happy), &dark_only).unwrap(),
        1
    );
    assert_eq!(lib.track_count(None, in_tag(&mood), &every).unwrap(), 1);
    assert_eq!(
        lib.track_count(None, TrackScope::Untagged { as_of: None }, &any)
            .unwrap(),
        0
    );
    let title = lib.track(&ids[0]).unwrap().unwrap().title().to_string();
    assert_eq!(
        listed(&lib, Some(&title), all_scope(), &any),
        vec![ids[0].clone()]
    );
    assert_eq!(
        lib.track_count(Some("zzzzqqq"), all_scope(), &any).unwrap(),
        0
    );

    // Unknown and deleted tags match nothing.
    assert_eq!(
        lib.track_count(None, all_scope(), &filter(&[&"nope".to_string()], false))
            .unwrap(),
        0
    );
    lib.delete_tag(&happy).unwrap();
    assert_eq!(
        lib.track_count(None, all_scope(), &filter(&[&happy], false))
            .unwrap(),
        0
    );
    assert_eq!(lib.track_count(None, all_scope(), &every).unwrap(), 0);
    assert_eq!(lib.track_count(None, all_scope(), &any).unwrap(), 2);
}

#[test]
fn tag_filter_expands_parents_to_their_descendants() {
    let (mut lib, ids) = library_with_tracks(5);
    let techno = root(&mut lib, "Techno");
    let industrial = child(&mut lib, &techno, "Industrial");
    let acid = child(&mut lib, &techno, "Acid");
    let deeper = child(&mut lib, &industrial, "Raw");
    let position = root(&mut lib, "Set position");
    let opener = child(&mut lib, &position, "Opener");
    let closer = child(&mut lib, &position, "Closer");
    // ids[0]: industrial + opener; ids[1]: raw (grandchild) + closer;
    // ids[2]: acid; ids[3]: opener; ids[4]: nothing.
    lib.tag_tracks(&industrial, &ids[..1]).unwrap();
    lib.tag_tracks(&opener, &ids[..1]).unwrap();
    lib.tag_tracks(&deeper, &ids[1..2]).unwrap();
    lib.tag_tracks(&closer, &ids[1..2]).unwrap();
    lib.tag_tracks(&acid, &ids[2..3]).unwrap();
    lib.tag_tracks(&opener, &ids[3..4]).unwrap();

    let filter = |tag_ids: &[&String], match_all: bool| TrackFilter {
        tags: TagFilter {
            tag_ids: tag_ids.iter().map(|id| id.to_string()).collect(),
            match_all,
        },
        ..Default::default()
    };
    let scope = TrackScope::All;
    assert_eq!(
        listed(&lib, scope.clone(), &filter(&[&techno], false)),
        sorted(ids[..3].to_vec())
    );
    assert_eq!(
        listed(&lib, scope.clone(), &filter(&[&techno], true)),
        sorted(ids[..3].to_vec())
    );
    assert_eq!(
        listed(&lib, scope.clone(), &filter(&[&industrial], false)),
        sorted(ids[..2].to_vec())
    );
    // Any: the union of both subtrees.
    assert_eq!(
        listed(&lib, scope.clone(), &filter(&[&acid, &opener], false)),
        sorted(vec![ids[0].clone(), ids[2].clone(), ids[3].clone()])
    );
    assert_eq!(
        listed(&lib, scope.clone(), &filter(&[&techno, &position], false)).len(),
        4
    );
    // All: [Techno, Opener]: ids[0] has Techno>Industrial and Set position>Opener.
    assert_eq!(
        listed(&lib, scope.clone(), &filter(&[&techno, &opener], true)),
        vec![ids[0].clone()]
    );
    assert_eq!(
        listed(&lib, scope.clone(), &filter(&[&techno, &position], true)),
        sorted(ids[..2].to_vec())
    );
    assert_eq!(
        lib.track_count(None, scope.clone(), &filter(&[&techno, &position], true))
            .unwrap(),
        2
    );
    // A deleted descendant drops out of its parent's reach.
    lib.delete_tag(&acid).unwrap();
    assert_eq!(
        listed(&lib, scope, &filter(&[&techno], false)),
        sorted(ids[..2].to_vec())
    );
}

#[test]
fn tagging_adds_feed_tracks_to_the_library() {
    let mut lib = Library::open_in_memory().unwrap();
    let tracks = fake_sc_tracks(1, 2);
    let id = track_id_for_soundcloud(tracks[0].sc_track_id);
    lib.execute(Command::UpsertFeedTracks { tracks }).unwrap();
    assert!(!lib.track(&id).unwrap().unwrap().in_library);

    let mood = lib.create_tag(None, "Mood", None).unwrap();
    let dark = lib.create_tag(Some(&mood), "Dark", None).unwrap();
    lib.tag_tracks(&dark, std::slice::from_ref(&id)).unwrap();
    assert!(lib.track(&id).unwrap().unwrap().in_library);
    assert_eq!(
        lib.track_count(None, TrackScope::All, &Default::default())
            .unwrap(),
        1
    );

    // Untagging keeps it there; unknown tracks are refused.
    lib.untag_tracks(&dark, std::slice::from_ref(&id)).unwrap();
    assert!(lib.track(&id).unwrap().unwrap().in_library);
    assert!(invalid(lib.tag_tracks(&dark, &["nope".to_string()])).contains("unknown track"));
}

#[test]
fn tagging_and_untagging_are_idempotent() {
    let (mut lib, ids) = library_with_tracks(1);
    let mood = root(&mut lib, "Mood");
    let dark = child(&mut lib, &mood, "Dark");
    let outcome = |lib: &mut Library, on: bool| {
        let command = if on {
            Command::TagTracks {
                tag_id: dark.clone(),
                track_ids: ids.clone(),
            }
        } else {
            Command::UntagTracks {
                tag_id: dark.clone(),
                track_ids: ids.clone(),
            }
        };
        lib.execute(command).unwrap().ids
    };
    assert_eq!(outcome(&mut lib, true), ids);
    assert!(outcome(&mut lib, true).is_empty());
    assert_eq!(count_of(&lib, &dark), 1);
    assert_eq!(count_of(&lib, &mood), 1);
    assert_eq!(outcome(&mut lib, false), ids);
    assert!(outcome(&mut lib, false).is_empty());
    assert!(tag_ids_of(&lib, &ids[0]).is_empty());

    // Empty and oversized track lists are rejected before anything is written.
    assert!(
        lib.execute(Command::TagTracks {
            tag_id: dark.clone(),
            track_ids: vec![]
        })
        .is_err()
    );
    assert!(
        lib.tag_tracks(&dark, &vec!["x".to_string(); 10_001])
            .is_err()
    );
}

#[test]
fn a_failed_command_leaves_no_trace() {
    let (mut lib, ids) = library_with_tracks(1);
    let dark = root(&mut lib, "Dark");
    let before = lib.changes_since(0, 100).unwrap().len();
    // The second track doesn't exist: the first one's tag must not stay.
    let result = lib.tag_tracks(&dark, &[ids[0].clone(), "nope".to_string()]);
    assert!(result.is_err());
    assert!(tag_ids_of(&lib, &ids[0]).is_empty());
    assert_eq!(lib.changes_since(0, 100).unwrap().len(), before);
}

#[test]
fn untagged_as_of_a_mark_keeps_tracks_tagged_since() {
    let (mut lib, _) = library_with_tracks(6);
    let dark = root(&mut lib, "Dark");
    // Wait out the millisecond so the tagging below is after the mark.
    let mark = lib.tag_mark();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let scope = TrackScope::Untagged { as_of: Some(mark) };
    let page = |lib: &Library, offset| -> Vec<String> {
        lib.tracks(None, scope.clone(), &Default::default(), None, offset, 3)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect()
    };
    let first = page(&lib, 0);
    let second_before = page(&lib, 3);
    assert_eq!(first.len(), 3);
    lib.tag_tracks(&dark, &first).unwrap();
    assert_eq!(page(&lib, 3), second_before);
    assert_eq!(page(&lib, 0), first);
    assert_eq!(
        lib.track_count(None, scope, &Default::default()).unwrap(),
        6
    );
    // Live, the tagged ones are gone.
    let live = TrackScope::Untagged { as_of: None };
    assert_eq!(lib.track_count(None, live, &Default::default()).unwrap(), 3);
}

#[test]
fn tagging_without_a_change_writes_no_change_log_entry() {
    let (mut lib, ids) = library_with_tracks(2);
    let dark = root(&mut lib, "Dark");
    let logged = |lib: &Library| lib.changes_since(0, 1000).unwrap().len();

    assert_eq!(lib.tag_tracks(&dark, &ids[..1]).unwrap(), ids[..1].to_vec());
    let after_tagging = logged(&lib);
    // Already tagged: nothing changes, nothing is logged.
    assert!(lib.tag_tracks(&dark, &ids[..1]).unwrap().is_empty());
    // Untagging tracks without the tag.
    assert!(lib.untag_tracks(&dark, &ids[1..]).unwrap().is_empty());
    assert_eq!(logged(&lib), after_tagging);
    // A mixed list only passes on the tracks that change.
    assert_eq!(lib.tag_tracks(&dark, &ids).unwrap(), ids[1..].to_vec());
    assert_eq!(logged(&lib), after_tagging + 1);

    // Under a parent with exclusive children, the same tag again is a no-op; another
    // child is not.
    let set = root(&mut lib, "Set");
    lib.set_tag_children_exclusive(&set, true).unwrap();
    let warm = child(&mut lib, &set, "Warm");
    let peak = child(&mut lib, &set, "Peak");
    lib.tag_tracks(&warm, &ids[..1]).unwrap();
    let before = logged(&lib);
    assert!(lib.tag_tracks(&warm, &ids[..1]).unwrap().is_empty());
    assert_eq!(logged(&lib), before);
    assert_eq!(lib.tag_tracks(&peak, &ids[..1]).unwrap(), ids[..1].to_vec());
}

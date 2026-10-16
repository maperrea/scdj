//! User tags: categories, tags, tagging tracks, and what they do to track listings.

use scdj_core::dev::fake_sc_tracks;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{Command, Error, Library, TagFilter, TrackScope};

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

#[test]
fn changes_are_logged_and_round_trip() {
    let (mut lib, ids) = library_with_tracks(1);
    let category = lib
        .create_tag_category("Mood", Some("#ff0000"), false)
        .unwrap();
    let tag = lib.create_tag(&category, "Dark", None).unwrap();
    lib.tag_tracks(&tag, &ids).unwrap();

    let changes = lib.changes_since(0, 100).unwrap();
    let find = |op: &str| changes.iter().find(|c| c.op == op).unwrap();

    let created = find("createTagCategory");
    assert_eq!(created.entity, "tag_category");
    assert_eq!(created.entity_id.as_deref(), Some(category.as_str()));
    let command: Command = serde_json::from_str(&created.data_json).unwrap();
    assert_eq!(
        command,
        Command::CreateTagCategory {
            id: category.clone(),
            name: "Mood".into(),
            color: Some("#ff0000".into()),
            is_exclusive: false,
        }
    );

    let created = find("createTag");
    assert_eq!(created.entity, "tag");
    let command: Command = serde_json::from_str(&created.data_json).unwrap();
    assert_eq!(
        command,
        Command::CreateTag {
            id: tag.clone(),
            category_id: category,
            name: "Dark".into(),
            color: None,
            hotkey: Some("1".into()),
        }
    );

    let tagged = find("tagTracks");
    assert_eq!(tagged.entity, "track_tag");
    let command: Command = serde_json::from_str(&tagged.data_json).unwrap();
    assert_eq!(
        command,
        Command::TagTracks {
            tag_id: tag,
            track_ids: ids
        }
    );
}

#[test]
fn names_are_unique_per_scope_ignoring_case() {
    let mut lib = Library::open_in_memory().unwrap();
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let other = lib
        .create_tag_category("Set position", None, false)
        .unwrap();
    assert!(invalid(lib.create_tag_category(" mood ", None, false)).contains("already"));
    assert!(invalid(lib.create_tag_category("   ", None, false)).contains("empty"));
    assert!(invalid(lib.create_tag_category(&"x".repeat(65), None, false)).contains("64"));
    assert!(invalid(lib.create_tag_category("Bad", Some("red"), false)).contains("colour"));
    assert!(invalid(lib.rename_tag_category(&other, "MOOD")).contains("already"));
    // Renaming to a different case of its own name is fine.
    lib.rename_tag_category(&mood, "MOOD").unwrap();

    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
    assert!(invalid(lib.create_tag(&mood, "dark", None)).contains("already"));
    lib.create_tag(&other, "dark", None).unwrap();
    lib.rename_tag(&dark, "DARK").unwrap();
    let light = lib.create_tag(&mood, "Light", None).unwrap();
    assert!(invalid(lib.rename_tag(&light, "dark")).contains("already"));
    // A deleted tag's name is free again.
    lib.delete_tag(&dark).unwrap();
    lib.create_tag(&mood, "Dark", None).unwrap();
}

#[test]
fn hotkeys_are_given_out_and_stolen() {
    let mut lib = Library::open_in_memory().unwrap();
    let category = lib.create_tag_category("Mood", None, false).unwrap();
    let tags: Vec<String> = (1..=10)
        .map(|n| lib.create_tag(&category, &format!("t{n}"), None).unwrap())
        .collect();
    let hotkeys = |lib: &Library| -> Vec<Option<String>> {
        lib.tag_categories().unwrap()[0]
            .tags
            .iter()
            .map(|t| t.hotkey.clone())
            .collect()
    };
    let mut expected: Vec<Option<String>> = (1..=9).map(|d| Some(d.to_string())).collect();
    expected.push(None);
    assert_eq!(hotkeys(&lib), expected);

    // The tenth takes 3 from the third.
    lib.set_tag_hotkey(&tags[9], Some("3")).unwrap();
    expected[2] = None;
    expected[9] = Some("3".into());
    assert_eq!(hotkeys(&lib), expected);

    lib.set_tag_hotkey(&tags[9], None).unwrap();
    expected[9] = None;
    assert_eq!(hotkeys(&lib), expected);
    assert!(invalid(lib.set_tag_hotkey(&tags[0], Some("0"))).contains("hotkey"));
    assert!(invalid(lib.set_tag_hotkey(&tags[0], Some("a"))).contains("hotkey"));

    // Another category has its own digits.
    let other = lib.create_tag_category("Other", None, false).unwrap();
    let first = lib.create_tag(&other, "x", None).unwrap();
    let categories = lib.tag_categories().unwrap();
    let tag = categories[1].tags.iter().find(|t| t.id == first).unwrap();
    assert_eq!(tag.hotkey.as_deref(), Some("1"));
}

#[test]
fn exclusive_categories_hold_one_tag_per_track() {
    let (mut lib, ids) = library_with_tracks(2);
    let category = lib.create_tag_category("Set position", None, true).unwrap();
    let opener = lib.create_tag(&category, "opener", None).unwrap();
    let peak = lib.create_tag(&category, "peak", None).unwrap();
    lib.tag_tracks(&opener, &ids).unwrap();
    lib.tag_tracks(&peak, &ids[..1]).unwrap();
    assert_eq!(tag_ids_of(&lib, &ids[0]), vec![peak.clone()]);
    assert_eq!(tag_ids_of(&lib, &ids[1]), vec![opener.clone()]);

    // A non-exclusive category can't become exclusive while a track has two tags.
    let free = lib.create_tag_category("Mood", None, false).unwrap();
    let a = lib.create_tag(&free, "a", None).unwrap();
    let b = lib.create_tag(&free, "b", None).unwrap();
    lib.tag_tracks(&a, &ids).unwrap();
    lib.tag_tracks(&b, &ids[..1]).unwrap();
    let message = invalid(lib.set_tag_category_exclusive(&free, true));
    assert!(
        message.contains("1 tracks have more than one tag"),
        "{message}"
    );
    lib.untag_tracks(&b, &ids).unwrap();
    lib.set_tag_category_exclusive(&free, true).unwrap();
    assert!(lib.tag_categories().unwrap()[1].is_exclusive);
    lib.set_tag_category_exclusive(&free, false).unwrap();
}

#[test]
fn merging_moves_tracks_and_removes_the_source() {
    let (mut lib, ids) = library_with_tracks(3);
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
    let gloomy = lib.create_tag(&mood, "Gloomy", None).unwrap();
    lib.tag_tracks(&dark, &ids[..2]).unwrap();
    lib.tag_tracks(&gloomy, &ids[1..]).unwrap();

    assert!(invalid(lib.merge_tags(&dark, &dark)).contains("itself"));
    lib.merge_tags(&gloomy, &dark).unwrap();
    for id in &ids {
        assert_eq!(tag_ids_of(&lib, id), vec![dark.clone()]);
    }
    let categories = lib.tag_categories().unwrap();
    assert_eq!(categories[0].tags.len(), 1);
    assert_eq!(categories[0].tags[0].track_count, 3);
    assert!(invalid(lib.rename_tag(&gloomy, "x")).contains("unknown tag"));

    // Into a tag of another, exclusive category: refused. The other way round: fine.
    let position = lib.create_tag_category("Position", None, true).unwrap();
    let opener = lib.create_tag(&position, "opener", None).unwrap();
    assert!(invalid(lib.merge_tags(&dark, &opener)).contains("exclusive"));
    lib.merge_tags(&opener, &dark).unwrap();
    // Within one exclusive category.
    let peak = lib.create_tag(&position, "peak", None).unwrap();
    let closer = lib.create_tag(&position, "closer", None).unwrap();
    lib.tag_tracks(&peak, &ids[..1]).unwrap();
    lib.tag_tracks(&closer, &ids[1..]).unwrap();
    lib.merge_tags(&closer, &peak).unwrap();
    assert_eq!(lib.tag_categories().unwrap()[1].tags[0].track_count, 3);
}

#[test]
fn deleting_hides_tags_everywhere() {
    let (mut lib, ids) = library_with_tracks(2);
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
    let light = lib.create_tag(&mood, "Light", None).unwrap();
    lib.tag_tracks(&dark, &ids).unwrap();
    lib.tag_tracks(&light, &ids[..1]).unwrap();

    lib.delete_tag(&light).unwrap();
    assert_eq!(tag_ids_of(&lib, &ids[0]), vec![dark.clone()]);
    assert_eq!(lib.tag_categories().unwrap()[0].tags.len(), 1);
    assert!(invalid(lib.tag_tracks(&light, &ids)).contains("unknown tag"));

    lib.delete_tag_category(&mood).unwrap();
    assert!(lib.tag_categories().unwrap().is_empty());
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
    assert!(invalid(lib.create_tag(&mood, "x", None)).contains("unknown tag category"));
    // The name can be used again.
    lib.create_tag_category("Mood", None, false).unwrap();
}

#[test]
fn track_rows_carry_their_tags_in_order() {
    let (mut lib, ids) = library_with_tracks(1);
    let first = lib.create_tag_category("First", None, false).unwrap();
    let second = lib.create_tag_category("Second", None, false).unwrap();
    let b = lib.create_tag(&first, "b", None).unwrap();
    let a = lib.create_tag(&first, "a", None).unwrap();
    let z = lib.create_tag(&second, "z", None).unwrap();
    // Tagged in a different order than they are displayed.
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
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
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
fn tag_scopes_list_tracks_of_a_tag_or_category() {
    let (mut lib, ids) = library_with_tracks(4);
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
    let happy = lib.create_tag(&mood, "Happy", None).unwrap();
    let set = lib.create_tag_category("Set", None, false).unwrap();
    let warm = lib.create_tag(&set, "Warm", None).unwrap();
    lib.tag_tracks(&dark, &ids[..2]).unwrap();
    lib.tag_tracks(&happy, &ids[1..3]).unwrap();
    lib.tag_tracks(&warm, &ids[3..]).unwrap();

    let tag = |id: &str| TrackScope::Tag { tag_id: id.into() };
    let category = |id: &str| TrackScope::TagCategory {
        category_id: id.into(),
    };
    let listed = |lib: &Library, scope: TrackScope| -> Vec<String> {
        let mut found: Vec<String> = lib
            .tracks(None, scope, &Default::default(), None, 0, 10)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        found.sort();
        found
    };
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    assert_eq!(listed(&lib, tag(&dark)), sorted(ids[..2].to_vec()));
    assert_eq!(listed(&lib, tag(&warm)), sorted(ids[3..].to_vec()));
    // A track with two tags of the category is listed once.
    assert_eq!(listed(&lib, category(&mood)), sorted(ids[..3].to_vec()));
    assert_eq!(
        lib.track_count(None, category(&mood), &Default::default())
            .unwrap(),
        3
    );
    assert_eq!(
        lib.track_count(None, tag(&happy), &Default::default())
            .unwrap(),
        2
    );
    assert_eq!(
        lib.track_count(None, tag("nope"), &Default::default())
            .unwrap(),
        0
    );

    // Text search combines with the scope.
    let title = lib.track(&ids[0]).unwrap().unwrap().title().to_string();
    let found = lib
        .tracks(Some(&title), tag(&dark), &Default::default(), None, 0, 10)
        .unwrap();
    assert!(found.iter().any(|t| t.id == ids[0]));
    assert_eq!(
        lib.track_count(Some("zzzzqqq"), category(&mood), &Default::default())
            .unwrap(),
        0
    );

    // The category counts distinct tracks.
    let categories = lib.tag_categories().unwrap();
    assert_eq!(categories[0].track_count, 3);
    assert_eq!(categories[1].track_count, 1);

    // Deleted tags drop out.
    lib.delete_tag(&happy).unwrap();
    assert_eq!(
        lib.track_count(None, tag(&happy), &Default::default())
            .unwrap(),
        0
    );
    assert_eq!(listed(&lib, category(&mood)), sorted(ids[..2].to_vec()));
    assert_eq!(lib.tag_categories().unwrap()[0].track_count, 2);
}

#[test]
fn tag_filter_matches_any_or_all_tags() {
    let (mut lib, ids) = library_with_tracks(5);
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
    let happy = lib.create_tag(&mood, "Happy", None).unwrap();
    // ids[0]: dark; ids[1]: dark + happy; ids[2]: happy; ids[3], ids[4]: untagged.
    lib.tag_tracks(&dark, &ids[..2]).unwrap();
    lib.tag_tracks(&happy, &ids[1..3]).unwrap();

    let filter = |tag_ids: &[&String], match_all: bool| TagFilter {
        tag_ids: tag_ids.iter().map(|id| id.to_string()).collect(),
        match_all,
    };
    let listed = |lib: &Library, query: Option<&str>, scope: TrackScope, f: &TagFilter| {
        let mut found: Vec<String> = lib
            .tracks(query, scope, f, None, 0, 10)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        found.sort();
        found
    };
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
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
    let empty = TagFilter {
        tag_ids: vec![],
        match_all: true,
    };
    assert_eq!(lib.track_count(None, all_scope(), &empty).unwrap(), 5);

    // Combined with scopes and the text query.
    let dark_only = filter(&[&dark], false);
    assert_eq!(
        lib.track_count(
            None,
            TrackScope::Tag {
                tag_id: happy.clone()
            },
            &dark_only
        )
        .unwrap(),
        1
    );
    assert_eq!(
        lib.track_count(
            None,
            TrackScope::TagCategory {
                category_id: mood.clone()
            },
            &every
        )
        .unwrap(),
        1
    );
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
fn tagging_adds_feed_tracks_to_the_library() {
    let mut lib = Library::open_in_memory().unwrap();
    let tracks = fake_sc_tracks(1, 2);
    let id = track_id_for_soundcloud(tracks[0].sc_track_id);
    lib.execute(Command::UpsertFeedTracks { tracks }).unwrap();
    assert!(!lib.track(&id).unwrap().unwrap().in_library);

    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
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
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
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
    assert_eq!(lib.tag_categories().unwrap()[0].tags[0].track_count, 1);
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
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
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
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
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
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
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

    // In an exclusive category, the same tag again is a no-op; another tag is not.
    let set = lib.create_tag_category("Set", None, true).unwrap();
    let warm = lib.create_tag(&set, "Warm", None).unwrap();
    let peak = lib.create_tag(&set, "Peak", None).unwrap();
    lib.tag_tracks(&warm, &ids[..1]).unwrap();
    let before = logged(&lib);
    assert!(lib.tag_tracks(&warm, &ids[..1]).unwrap().is_empty());
    assert_eq!(logged(&lib), before);
    assert_eq!(lib.tag_tracks(&peak, &ids[..1]).unwrap(), ids[..1].to_vec());
}

#[test]
fn category_counts_skip_deleted_and_non_library_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut lib = Library::open(&path).unwrap();
    let tracks = fake_sc_tracks(3, 1);
    let ids: Vec<String> = tracks
        .iter()
        .map(|t| track_id_for_soundcloud(t.sc_track_id))
        .collect();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    let mood = lib.create_tag_category("Mood", None, false).unwrap();
    let dark = lib.create_tag(&mood, "Dark", None).unwrap();
    lib.tag_tracks(&dark, &ids).unwrap();
    assert_eq!(lib.tag_categories().unwrap()[0].track_count, 3);

    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("UPDATE track SET deleted_at = 1 WHERE id = ?1", [&ids[0]])
        .unwrap();
    db.execute("UPDATE track SET in_library = 0 WHERE id = ?1", [&ids[1]])
        .unwrap();
    assert_eq!(lib.tag_categories().unwrap()[0].track_count, 1);
}

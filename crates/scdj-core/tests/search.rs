//! Searching and filtering the library listing (P4.3): the full-text index and the value
//! filters (BPM, key, energy, rating).

use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{
    Command, Library, LibraryQuery, ScTrackData, SortColumn, TagFilter, TrackField, TrackScope,
    TrackSort, ValueFilter,
};

fn track(id: u64, title: &str, artist: &str, genre: &str) -> ScTrackData {
    ScTrackData {
        sc_track_id: id,
        available: true,
        title: Some(title.into()),
        artist: Some(artist.into()),
        user_name: Some("label_uploads".into()),
        genre: Some(genre.into()),
        ..ScTrackData::default()
    }
}

fn tid(id: u64) -> String {
    track_id_for_soundcloud(id)
}

fn upsert(lib: &mut Library, tracks: Vec<ScTrackData>) {
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
}

/// The sc ids of what a text search finds, sorted.
fn found(lib: &Library, query: &str) -> Vec<u64> {
    let mut ids: Vec<u64> = lib
        .tracks(
            &LibraryQuery {
                text: Some(query.into()),
                ..Default::default()
            },
            0,
            100,
        )
        .unwrap()
        .iter()
        .map(|t| t.sc_track_id.unwrap())
        .collect();
    ids.sort();
    // The count agrees with the listing.
    assert_eq!(
        lib.track_count(&LibraryQuery {
            text: Some(query.into()),
            ..Default::default()
        })
        .unwrap(),
        ids.len() as u64,
        "{query:?}"
    );
    ids
}

#[test]
fn searches_title_artist_uploader_genre_label_tags_and_comments() {
    let mut lib = Library::open_in_memory().unwrap();
    let mut beyonce = track(3, "100% Rave", "Beyoncé", "Hard Techno");
    beyonce.label_name = Some("Parlophone".into());
    upsert(
        &mut lib,
        vec![
            track(1, "Warehouse Ritual", "Halbton", "Techno"),
            track(2, "Acid Rain", "Halbton", "Acid House"),
            beyonce,
        ],
    );
    let ids: Vec<String> = [1, 2, 3].map(tid).into();
    let mood = lib.create_tag(None, "Peak time", None).unwrap();
    lib.tag_tracks(&mood, &ids[1..2]).unwrap();
    lib.set_track_field(
        &ids[0..1],
        TrackField::Comment(Some("needs a crossfade".into())),
    )
    .unwrap();

    assert_eq!(found(&lib, "techno"), [1, 3]);
    assert_eq!(found(&lib, "halbton acid"), [2]);
    assert_eq!(found(&lib, "HARD"), [3]);
    assert_eq!(found(&lib, "tech"), [1, 3], "prefix match");
    assert_eq!(
        found(&lib, "ech"),
        Vec::<u64>::new(),
        "tokens match from their start"
    );
    assert_eq!(
        found(&lib, "label_up"),
        [1, 2, 3],
        "`_` splits the word into independent prefixes"
    );
    assert_eq!(
        found(&lib, "label_uploads"),
        [1, 2, 3],
        "uploader name as a phrase"
    );
    assert_eq!(found(&lib, "beyonce"), [3], "diacritics are ignored");
    assert_eq!(
        found(&lib, "halb-wareh"),
        [1],
        "pieces of a hyphenated word match independently"
    );
    assert_eq!(found(&lib, "BEYONCÉ"), [3]);
    assert_eq!(
        found(&lib, "be\u{301}yonce\u{301}"),
        [3],
        "decomposed accents"
    );
    assert_eq!(found(&lib, "parlo"), [3], "label");
    assert_eq!(found(&lib, "peak"), [2], "tag name");
    assert_eq!(found(&lib, "peak time"), [2]);
    assert_eq!(found(&lib, "cross"), [1], "comment");
    assert_eq!(found(&lib, "100"), [3]);
    assert_eq!(found(&lib, "  "), [1, 2, 3], "blank query = everything");
    assert_eq!(
        found(&lib, "%"),
        [1, 2, 3],
        "no word characters = everything"
    );
    // Syntax characters never error.
    for q in [
        "-",
        ":",
        "\"",
        "*",
        "(",
        ")",
        "AND",
        "OR",
        "NEAR",
        "^",
        "a:b",
        "\"unbalanced",
        "foo*",
        "NOT techno",
        "title:warehouse",
        "NEAR(a b)",
        "- techno",
        "tech*",
        "(techno OR acid)",
    ] {
        let _ = found(&lib, q);
    }
    assert_eq!(found(&lib, "AND"), Vec::<u64>::new());
    assert_eq!(
        found(&lib, "NOT techno"),
        Vec::<u64>::new(),
        "NOT is a word here"
    );
    assert_eq!(found(&lib, "- techno"), [1, 3]);
    assert_eq!(
        lib.tracks(
            &LibraryQuery {
                text: Some("halbton".into()),
                ..Default::default()
            },
            1,
            10
        )
        .unwrap()
        .len(),
        1,
        "paging applies after filtering"
    );
}

#[test]
fn the_index_follows_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut lib = Library::open(&path).unwrap();
    upsert(
        &mut lib,
        vec![
            track(1, "Alpha", "One", "House"),
            track(2, "Beta", "Two", "House"),
        ],
    );
    let ids: Vec<String> = [1, 2].map(tid).into();

    lib.set_track_field(&ids[0..1], TrackField::TitleOverride(Some("Gamma".into())))
        .unwrap();
    assert_eq!(found(&lib, "gamma"), [1]);
    assert_eq!(
        found(&lib, "alpha"),
        Vec::<u64>::new(),
        "the shown title replaces it"
    );
    lib.set_track_field(&ids[0..1], TrackField::TitleOverride(None))
        .unwrap();
    assert_eq!(found(&lib, "alpha"), [1]);

    lib.set_track_field(&ids[1..2], TrackField::Comment(Some("sunrise".into())))
        .unwrap();
    assert_eq!(found(&lib, "sunrise"), [2]);
    lib.set_track_field(&ids[1..2], TrackField::Comment(None))
        .unwrap();
    assert_eq!(found(&lib, "sunrise"), Vec::<u64>::new());

    lib.set_track_field(
        &ids[0..1],
        TrackField::ArtistOverride(Some("Remixer".into())),
    )
    .unwrap();
    assert_eq!(found(&lib, "remixer"), [1]);

    // A re-import with a new label.
    let mut relabeled = track(2, "Beta", "Two", "House");
    relabeled.label_name = Some("Kompakt".into());
    upsert(&mut lib, vec![relabeled]);
    assert_eq!(found(&lib, "kompakt"), [2]);
    upsert(&mut lib, vec![track(2, "Beta", "Two", "House")]);
    assert_eq!(found(&lib, "kompakt"), Vec::<u64>::new());

    // Tagging, untagging, renaming, merging, deleting.
    let dark = lib.create_tag(None, "Dark", None).unwrap();
    let deep = lib.create_tag(None, "Deep", None).unwrap();
    assert_eq!(found(&lib, "dark"), Vec::<u64>::new());
    lib.tag_tracks(&dark, &ids).unwrap();
    assert_eq!(found(&lib, "dark"), [1, 2]);
    lib.untag_tracks(&dark, &ids[0..1]).unwrap();
    assert_eq!(found(&lib, "dark"), [2]);
    lib.rename_tag(&dark, "Murky").unwrap();
    assert_eq!(found(&lib, "dark"), Vec::<u64>::new());
    assert_eq!(found(&lib, "murky"), [2]);
    lib.tag_tracks(&deep, &ids[0..1]).unwrap();
    lib.merge_tags(&deep, &dark).unwrap();
    assert_eq!(found(&lib, "deep"), Vec::<u64>::new());
    assert_eq!(found(&lib, "murky"), [1, 2]);
    lib.delete_tag(&dark).unwrap();
    assert_eq!(found(&lib, "murky"), Vec::<u64>::new());

    // A tombstoned track stays out of the results.
    assert_eq!(found(&lib, "beta"), [2]);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE track SET deleted_at = 1 WHERE sc_track_id = 2", [])
        .unwrap();
    assert_eq!(found(&lib, "beta"), Vec::<u64>::new());
}

// ---- Value filters -------------------------------------------------------------

/// Five tracks with BPM, key, energy and rating spread out; track 5 has none of them.
fn value_library() -> (Library, Vec<String>) {
    let mut lib = Library::open_in_memory().unwrap();
    let mut tracks: Vec<ScTrackData> = (1..=5)
        .map(|n| track(n, &format!("Song {n}"), "Artist", "Techno"))
        .collect();
    tracks[3].bpm = Some(150.0); // SoundCloud's BPM; the user's takes over when set
    upsert(&mut lib, tracks);
    let ids: Vec<String> = (1..=5).map(tid).collect();
    let set = |lib: &mut Library, n: usize, fields: Vec<TrackField>| {
        for field in fields {
            lib.set_track_field(&ids[n..=n], field).unwrap();
        }
    };
    set(
        &mut lib,
        0,
        vec![
            TrackField::Bpm(Some(120.0)),
            TrackField::Key(Some("8A".into())),
            TrackField::Energy(Some(3)),
            TrackField::Rating(Some(1)),
        ],
    );
    set(
        &mut lib,
        1,
        vec![
            TrackField::Bpm(Some(128.0)),
            TrackField::Key(Some("8A".into())),
            TrackField::Energy(Some(6)),
            TrackField::Rating(Some(3)),
        ],
    );
    set(
        &mut lib,
        2,
        vec![
            TrackField::Bpm(Some(140.0)),
            TrackField::Key(Some("12B".into())),
            TrackField::Energy(Some(9)),
            TrackField::Rating(Some(5)),
        ],
    );
    // Track 4 keeps SoundCloud's 150 BPM.
    set(&mut lib, 3, vec![TrackField::Key(Some("3A".into()))]);
    (lib, ids)
}

fn values(f: impl FnOnce(&mut ValueFilter)) -> LibraryQuery {
    let mut v = ValueFilter::default();
    f(&mut v);
    LibraryQuery {
        value_filter: v,
        ..Default::default()
    }
}

/// The sc ids a filter lists (natural order flipped to ascending), after checking the
/// count and the order snapshot agree.
fn listed(
    lib: &Library,
    query: Option<&str>,
    scope: TrackScope,
    filter: &LibraryQuery,
) -> Vec<u64> {
    let tracks = lib
        .tracks(
            &LibraryQuery {
                text: query.map(Into::into),
                scope: scope.clone(),
                ..filter.clone()
            },
            0,
            100,
        )
        .unwrap();
    assert_eq!(
        lib.track_count(&LibraryQuery {
            text: query.map(Into::into),
            scope: scope.clone(),
            ..filter.clone()
        })
        .unwrap(),
        tracks.len() as u64
    );
    let order = lib
        .track_order(
            &LibraryQuery {
                text: query.map(Into::into),
                scope,
                ..filter.clone()
            },
            None,
        )
        .unwrap();
    assert_eq!(order.len(), tracks.len());
    let mut ids: Vec<u64> = tracks.iter().map(|t| t.sc_track_id.unwrap()).collect();
    let by_order: Vec<u64> = lib
        .tracks_by_rowids(&order)
        .unwrap()
        .iter()
        .map(|t| t.sc_track_id.unwrap())
        .collect();
    assert_eq!(by_order, ids, "snapshot order = page order");
    ids.sort();
    ids
}

#[test]
fn filters_by_bpm() {
    let (lib, _) = value_library();
    let l = |f: LibraryQuery| listed(&lib, None, TrackScope::All, &f);
    assert_eq!(l(values(|v| v.bpm_min = Some(128.0))), [2, 3, 4]);
    assert_eq!(l(values(|v| v.bpm_max = Some(128.0))), [1, 2]);
    assert_eq!(
        l(values(|v| {
            v.bpm_min = Some(125.0);
            v.bpm_max = Some(145.0)
        })),
        [2, 3]
    );
    assert_eq!(
        l(values(|v| {
            v.bpm_min = Some(145.0);
            v.bpm_max = Some(125.0)
        })),
        [2, 3],
        "reversed bounds are swapped"
    );
    assert_eq!(
        l(values(|v| {
            v.bpm_min = Some(0.0);
            v.bpm_max = Some(500.0)
        })),
        [1, 2, 3, 4],
        "a bound excludes tracks without a BPM"
    );
}

#[test]
fn filters_by_key() {
    let (lib, _) = value_library();
    let l = |keys: &[&str]| {
        listed(
            &lib,
            None,
            TrackScope::All,
            &values(|v| v.keys = keys.iter().map(|k| k.to_string()).collect()),
        )
    };
    assert_eq!(l(&["8A"]), [1, 2]);
    assert_eq!(l(&["8a", "12B", "8A"]), [1, 2, 3], "normalized and deduped");
    assert_eq!(l(&["Am"]), [1, 2], "musical notation is read");
    assert_eq!(l(&["nope", "3A"]), [4], "invalid keys are dropped");
    assert_eq!(
        l(&["nope"]),
        Vec::<u64>::new(),
        "only invalid keys match nothing"
    );
    assert_eq!(l(&[]), [1, 2, 3, 4, 5], "no keys = no filter");
}

#[test]
fn filters_by_energy_and_rating() {
    let (lib, _) = value_library();
    let l = |f: LibraryQuery| listed(&lib, None, TrackScope::All, &f);
    assert_eq!(l(values(|v| v.energy_min = Some(6))), [2, 3]);
    assert_eq!(l(values(|v| v.energy_max = Some(6))), [1, 2]);
    assert_eq!(
        l(values(|v| {
            v.energy_min = Some(9);
            v.energy_max = Some(3)
        })),
        [1, 2, 3]
    );
    assert_eq!(l(values(|v| v.rating_min = Some(3))), [2, 3]);
    assert_eq!(l(values(|v| v.rating_max = Some(1))), [1]);
    assert_eq!(
        l(values(|v| {
            v.rating_min = Some(2);
            v.rating_max = Some(4)
        })),
        [2]
    );
}

#[test]
fn value_filters_combine_with_each_other_scope_tags_and_text() {
    let (mut lib, ids) = value_library();
    let l = |lib: &Library, q: Option<&str>, s: TrackScope, f: &LibraryQuery| listed(lib, q, s, f);
    let both = values(|v| {
        v.bpm_min = Some(125.0);
        v.keys = vec!["8A".into(), "12B".into()];
        v.rating_min = Some(3);
    });
    assert_eq!(l(&lib, None, TrackScope::All, &both), [2, 3]);
    let narrower = values(|v| {
        v.bpm_min = Some(125.0);
        v.keys = vec!["8A".into(), "12B".into()];
        v.energy_max = Some(8);
    });
    assert_eq!(l(&lib, None, TrackScope::All, &narrower), [2]);

    // With a text query.
    assert_eq!(l(&lib, Some("song 3"), TrackScope::All, &both), [3]);
    assert_eq!(
        l(&lib, Some("song 1"), TrackScope::All, &both),
        Vec::<u64>::new()
    );

    // With a scope and a tag filter.
    let warm = lib.create_tag(None, "Warm", None).unwrap();
    let cold = lib.create_tag(None, "Cold", None).unwrap();
    lib.tag_tracks(&warm, &ids[0..3]).unwrap();
    lib.tag_tracks(&cold, &ids[1..2]).unwrap();
    let scope = TrackScope::Tag {
        tag_id: warm.clone(),
    };
    assert_eq!(l(&lib, None, scope.clone(), &both), [2, 3]);
    let mut with_tags = both.clone();
    with_tags.tag_filter = TagFilter {
        tag_ids: vec![cold.clone()],
        match_all: false,
    };
    assert_eq!(l(&lib, None, scope.clone(), &with_tags), [2]);
    assert_eq!(l(&lib, Some("song"), TrackScope::All, &with_tags), [2]);
    assert_eq!(
        l(&lib, None, TrackScope::Untagged { as_of: None }, &both),
        Vec::<u64>::new()
    );

    // Sorting still works under a filter.
    let sort = Some(TrackSort {
        column: SortColumn::Bpm,
        descending: true,
    });
    let order = lib.track_order(&both, sort).unwrap();
    let order: Vec<u64> = lib
        .tracks_by_rowids(&order)
        .unwrap()
        .iter()
        .map(|t| t.sc_track_id.unwrap())
        .collect();
    assert_eq!(order, [3, 2]);
}

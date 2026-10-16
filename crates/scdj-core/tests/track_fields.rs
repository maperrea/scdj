//! The user's own fields on tracks (P4.1): the `SetTrackField` command and sorting the
//! paged library listing.

use std::time::Instant;

use scdj_core::dev::fake_sc_tracks;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::music_key::{musical_name, parse_key};
use scdj_core::{Command, Error, Library, SortColumn, TrackField, TrackScope, TrackSort};

/// A library with `count` fake tracks; returns their internal ids (oldest first).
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

fn one(id: &str) -> Vec<String> {
    vec![id.to_string()]
}

fn sorted(column: SortColumn, descending: bool) -> Option<TrackSort> {
    Some(TrackSort { column, descending })
}

/// The tracks of the whole listing in the given order.
fn listing(lib: &Library, sort: Option<TrackSort>) -> Vec<scdj_core::Track> {
    lib.tracks(None, TrackScope::All, &Default::default(), sort, 0, 1000)
        .unwrap()
}

#[test]
fn keys_parse_and_name() {
    assert_eq!(parse_key("c#m").as_deref(), Some("12A"));
    assert_eq!(parse_key("Dbm").as_deref(), Some("12A"));
    assert_eq!(parse_key("08a").as_deref(), Some("8A"));
    assert_eq!(parse_key("nonsense"), None);
    assert_eq!(musical_name("8A"), Some("Am"));
}

#[test]
fn sets_every_field_and_logs_it() {
    let (mut lib, ids) = library_with_tracks(2);
    let id = &ids[0];
    let fields = [
        TrackField::TitleOverride(Some("My title".into())),
        TrackField::ArtistOverride(Some("My artist".into())),
        TrackField::Bpm(Some(128.0)),
        TrackField::Key(Some("8A".into())),
        TrackField::Energy(Some(7)),
        TrackField::Rating(Some(4)),
        TrackField::Color(Some("#e5484d".into())),
        TrackField::Comment(Some("peak time".into())),
    ];
    for field in fields {
        assert_eq!(lib.set_track_field(&one(id), field).unwrap(), one(id));
    }
    let track = lib.track(id).unwrap().unwrap();
    assert_eq!(track.title(), "My title");
    assert_eq!(track.artist(), "My artist");
    assert_eq!(track.bpm, Some(128.0));
    assert_eq!(track.musical_key.as_deref(), Some("8A"));
    assert_eq!(track.energy, Some(7));
    assert_eq!(track.rating, Some(4));
    assert_eq!(track.color.as_deref(), Some("#e5484d"));
    assert_eq!(track.comment.as_deref(), Some("peak time"));
    // The other track is untouched.
    let other = lib.track(&ids[1]).unwrap().unwrap();
    assert_eq!(other.rating, None);

    let changes = lib.changes_since(0, 100).unwrap();
    let logged: Vec<_> = changes.iter().filter(|c| c.op == "setTrackField").collect();
    assert_eq!(logged.len(), 8);
    assert!(logged.iter().all(|c| c.entity == "track"));
    assert_eq!(logged[0].entity_id.as_deref(), Some(id.as_str()));
    let data: serde_json::Value = serde_json::from_str(&logged[2].data_json).unwrap();
    assert_eq!(data["type"], "setTrackField");
    assert_eq!(data["field"]["field"], "bpm");
    assert_eq!(data["field"]["value"], 128.0);
    // The log replays into a command.
    let command: Command = serde_json::from_str(&logged[5].data_json).unwrap();
    assert_eq!(
        command,
        Command::SetTrackField {
            track_ids: one(id),
            field: TrackField::Rating(Some(4)),
        }
    );

    // None clears.
    lib.set_track_field(&one(id), TrackField::Rating(None))
        .unwrap();
    assert_eq!(lib.track(id).unwrap().unwrap().rating, None);
}

#[test]
fn normalizes_what_was_typed() {
    let (mut lib, ids) = library_with_tracks(1);
    let id = &ids[0];
    let set = |lib: &mut Library, field| lib.set_track_field(&one(id), field).unwrap();
    set(&mut lib, TrackField::Comment(Some("  hello  ".into())));
    assert_eq!(
        lib.track(id).unwrap().unwrap().comment.as_deref(),
        Some("hello")
    );
    set(&mut lib, TrackField::Comment(Some("   ".into())));
    assert_eq!(lib.track(id).unwrap().unwrap().comment, None);
    set(&mut lib, TrackField::Bpm(Some(127.456)));
    assert_eq!(lib.track(id).unwrap().unwrap().bpm, Some(127.46));
    set(&mut lib, TrackField::Key(Some(" c#m ".into())));
    assert_eq!(
        lib.track(id).unwrap().unwrap().musical_key.as_deref(),
        Some("12A")
    );
    set(&mut lib, TrackField::Rating(Some(3)));
    set(&mut lib, TrackField::Rating(Some(0)));
    assert_eq!(lib.track(id).unwrap().unwrap().rating, None);
    set(&mut lib, TrackField::Color(Some("#E5484D".into())));
    assert_eq!(
        lib.track(id).unwrap().unwrap().color.as_deref(),
        Some("#e5484d")
    );
    set(&mut lib, TrackField::Key(Some("".into())));
    assert_eq!(lib.track(id).unwrap().unwrap().musical_key, None);
}

#[test]
fn an_override_equal_to_soundcloud_clears_it() {
    let (mut lib, ids) = library_with_tracks(2);
    let id = &ids[0];
    let sc = lib.track(id).unwrap().unwrap();
    lib.set_track_field(&one(id), TrackField::TitleOverride(Some("Mine".into())))
        .unwrap();
    assert_eq!(lib.track(id).unwrap().unwrap().title(), "Mine");
    lib.set_track_field(&one(id), TrackField::TitleOverride(sc.sc_title.clone()))
        .unwrap();
    let back = lib.track(id).unwrap().unwrap();
    assert_eq!(back.title_override, None);
    assert_eq!(back.title(), sc.sc_title.as_deref().unwrap());

    lib.set_track_field(&one(id), TrackField::ArtistOverride(Some("Me".into())))
        .unwrap();
    lib.set_track_field(&one(id), TrackField::ArtistOverride(sc.sc_artist.clone()))
        .unwrap();
    assert_eq!(lib.track(id).unwrap().unwrap().artist_override, None);

    // Equal to SoundCloud's for one of several tracks only: stays an override.
    let both = vec![ids[0].clone(), ids[1].clone()];
    lib.set_track_field(&both, TrackField::TitleOverride(sc.sc_title.clone()))
        .unwrap();
    assert!(
        lib.track(&ids[1])
            .unwrap()
            .unwrap()
            .title_override
            .is_some()
    );
}

#[test]
fn refuses_bad_values() {
    let (mut lib, ids) = library_with_tracks(1);
    let id = one(&ids[0]);
    let bad = |lib: &mut Library, field| invalid(lib.set_track_field(&id, field));
    assert!(bad(&mut lib, TrackField::Bpm(Some(10.0))).contains("BPM"));
    assert!(bad(&mut lib, TrackField::Bpm(Some(301.0))).contains("BPM"));
    assert!(bad(&mut lib, TrackField::Bpm(Some(f64::NAN))).contains("BPM"));
    assert!(bad(&mut lib, TrackField::Key(Some("H".into()))).contains("not a key"));
    assert!(bad(&mut lib, TrackField::Energy(Some(0))).contains("energy"));
    assert!(bad(&mut lib, TrackField::Energy(Some(11))).contains("energy"));
    assert!(bad(&mut lib, TrackField::Rating(Some(6))).contains("rating"));
    assert!(bad(&mut lib, TrackField::Color(Some("red".into()))).contains("colour"));
    assert!(bad(&mut lib, TrackField::Comment(Some("x".repeat(2001)))).contains("comment"));
    assert!(bad(&mut lib, TrackField::TitleOverride(Some("x".repeat(513)))).contains("title"));
    // Nothing was written.
    assert!(
        lib.changes_since(0, 100)
            .unwrap()
            .iter()
            .all(|c| c.op != "setTrackField")
    );

    // Counts and ids.
    assert!(invalid(lib.set_track_field(&[], TrackField::Rating(Some(1)))).contains("between"));
    let many = vec!["x".to_string(); 10_001];
    assert!(invalid(lib.set_track_field(&many, TrackField::Rating(Some(1)))).contains("between"));
    assert!(
        invalid(lib.set_track_field(&one("nope"), TrackField::Rating(Some(1)))).contains("unknown")
    );

    // The command itself refuses non-canonical values, so a replay can't differ.
    for field in [
        TrackField::Key(Some("8a".into())),
        TrackField::Comment(Some(" x".into())),
        TrackField::Rating(Some(0)),
    ] {
        let result = lib.execute(Command::SetTrackField {
            track_ids: id.clone(),
            field,
        });
        invalid(result);
    }
}

#[test]
fn a_no_op_writes_no_log_row_and_editing_adds_to_the_library() {
    let (mut lib, ids) = library_with_tracks(1);
    let id = &ids[0];
    lib.set_track_field(&one(id), TrackField::Rating(Some(3)))
        .unwrap();
    let after_first = lib.changes_since(0, 100).unwrap().len();
    // Same value again: nothing changes, nothing is logged.
    assert!(
        lib.set_track_field(&one(id), TrackField::Rating(Some(3)))
            .unwrap()
            .is_empty()
    );
    assert!(
        lib.set_track_field(&one(id), TrackField::Comment(None))
            .unwrap()
            .is_empty()
    );
    assert_eq!(lib.changes_since(0, 100).unwrap().len(), after_first);

    // A track only seen in the feed joins the library when it's edited.
    let feed_track = fake_sc_tracks(1, 7);
    let feed_id = track_id_for_soundcloud(feed_track[0].sc_track_id);
    lib.execute(Command::UpsertFeedTracks { tracks: feed_track })
        .unwrap();
    assert!(!lib.track(&feed_id).unwrap().unwrap().in_library);
    assert_eq!(
        lib.set_track_field(&one(&feed_id), TrackField::Energy(Some(5)))
            .unwrap(),
        one(&feed_id)
    );
    assert!(lib.track(&feed_id).unwrap().unwrap().in_library);
    // Even clearing a field that was empty puts it there.
    let more = fake_sc_tracks(1, 8);
    let more_id = track_id_for_soundcloud(more[0].sc_track_id);
    lib.execute(Command::UpsertFeedTracks { tracks: more })
        .unwrap();
    lib.set_track_field(&one(&more_id), TrackField::Comment(None))
        .unwrap();
    assert!(lib.track(&more_id).unwrap().unwrap().in_library);
}

#[test]
fn edits_many_tracks_at_once() {
    let (mut lib, ids) = library_with_tracks(5);
    lib.set_track_field(&ids[..2], TrackField::Rating(Some(2)))
        .unwrap();
    // Two already have it: only the others change.
    let changed = lib
        .set_track_field(&ids[..4], TrackField::Rating(Some(2)))
        .unwrap();
    assert_eq!(changed, ids[2..4].to_vec());
    let rated = listing(&lib, None)
        .iter()
        .filter(|t| t.rating == Some(2))
        .count();
    assert_eq!(rated, 4);
}

#[test]
fn liked_at_shows_live_likes() {
    use scdj_core::ScLikeData;
    let (mut lib, ids) = library_with_tracks(2);
    let tracks = fake_sc_tracks(2, 1);
    lib.execute(Command::SetScLikes {
        likes: vec![ScLikeData {
            sc_track_id: tracks[0].sc_track_id,
            liked_at: Some("2024-05-01T10:00:00Z".into()),
        }],
        unliked: vec![],
        complete: false,
    })
    .unwrap();
    assert_eq!(
        lib.track(&ids[0]).unwrap().unwrap().liked_at.as_deref(),
        Some("2024-05-01T10:00:00Z")
    );
    assert_eq!(lib.track(&ids[1]).unwrap().unwrap().liked_at, None);
    lib.execute(Command::SetScLikes {
        likes: vec![],
        unliked: vec![tracks[0].sc_track_id],
        complete: false,
    })
    .unwrap();
    assert_eq!(lib.track(&ids[0]).unwrap().unwrap().liked_at, None);
}

/// Puts known values on five tracks (the rest stay empty) and returns their ids.
fn library_with_values() -> (Library, Vec<String>) {
    let (mut lib, ids) = library_with_tracks(8);
    let set = |lib: &mut Library, i: usize, field| {
        lib.set_track_field(&one(&ids[i]), field).unwrap();
    };
    for (i, (bpm, key, energy, rating, color, comment)) in [
        (130.0, "8A", 3, 5, "#e5484d", "b comment"),
        (122.5, "12B", 9, 1, "#3e63dd", "A comment"),
        (140.0, "2A", 5, 3, "#30a46c", "c comment"),
        (99.0, "10B", 1, 2, "#f76b15", "d comment"),
        (126.0, "1A", 10, 4, "#8e4ec6", "e comment"),
    ]
    .into_iter()
    .enumerate()
    {
        set(&mut lib, i, TrackField::Bpm(Some(bpm)));
        set(&mut lib, i, TrackField::Key(Some(key.into())));
        set(&mut lib, i, TrackField::Energy(Some(energy)));
        set(&mut lib, i, TrackField::Rating(Some(rating)));
        set(&mut lib, i, TrackField::Color(Some(color.into())));
        set(&mut lib, i, TrackField::Comment(Some(comment.into())));
    }
    (lib, ids)
}

/// The values a sort puts first, in order, for the tracks that have one.
fn sorted_values<T: PartialEq>(
    lib: &Library,
    column: SortColumn,
    descending: bool,
    value: impl Fn(&scdj_core::Track) -> Option<T>,
) -> Vec<Option<T>> {
    listing(lib, sorted(column, descending))
        .iter()
        .map(value)
        .collect()
}

/// Asserts the non-empty values are in order and every empty one comes after them.
fn assert_nulls_last<T: PartialOrd + std::fmt::Debug>(values: &[Option<T>], descending: bool) {
    let first_empty = values
        .iter()
        .position(Option::is_none)
        .unwrap_or(values.len());
    assert!(
        values[first_empty..].iter().all(Option::is_none),
        "empty values must come last: {values:?}"
    );
    let present: Vec<&T> = values[..first_empty]
        .iter()
        .map(|v| v.as_ref().unwrap())
        .collect();
    assert!(
        present.windows(2).all(|w| if descending {
            w[0] >= w[1]
        } else {
            w[0] <= w[1]
        }),
        "not in order: {present:?}"
    );
}

#[test]
fn sorts_by_every_column_with_empty_values_last() {
    let (lib, _) = library_with_values();
    for descending in [false, true] {
        let by = |column| sorted_values(&lib, column, descending, |_| Some(()));
        // Every column lists all tracks.
        assert_eq!(by(SortColumn::Title).len(), 8);

        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Bpm, descending, |t| t.effective_bpm()),
            descending,
        );
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Energy, descending, |t| t.energy),
            descending,
        );
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Rating, descending, |t| t.rating),
            descending,
        );
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Color, descending, |t| t.color.clone()),
            descending,
        );
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Comment, descending, |t| {
                t.comment.as_ref().map(|c| c.to_lowercase())
            }),
            descending,
        );
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Duration, descending, |t| t.sc_duration_ms),
            descending,
        );
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Title, descending, |t| {
                t.sc_title.as_ref().map(|c| c.to_lowercase())
            }),
            descending,
        );
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Artist, descending, |t| {
                Some(t.artist().to_lowercase())
            }),
            descending,
        );
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Genre, descending, |t| {
                t.sc_genre
                    .as_ref()
                    .filter(|g| !g.trim().is_empty())
                    .map(|g| g.to_lowercase())
            }),
            descending,
        );
    }

    // Key: by Camelot number, then letter.
    let key_of = |t: &scdj_core::Track| {
        t.musical_key.as_ref().map(|k| {
            let (number, letter) = k.split_at(k.len() - 1);
            (number.parse::<u8>().unwrap(), letter.to_string())
        })
    };
    for descending in [false, true] {
        assert_nulls_last(
            &sorted_values(&lib, SortColumn::Key, descending, key_of),
            descending,
        );
    }
    let ascending: Vec<_> = listing(&lib, sorted(SortColumn::Key, false))
        .iter()
        .filter_map(|t| t.musical_key.clone())
        .collect();
    assert_eq!(ascending, ["1A", "2A", "8A", "10B", "12B"]);
}

#[test]
fn sorts_by_user_values_over_soundcloud_ones() {
    let (mut lib, ids) = library_with_tracks(3);
    // The fake tracks' own BPMs are ignored where the user set one.
    lib.set_track_field(&one(&ids[0]), TrackField::Bpm(Some(200.0)))
        .unwrap();
    lib.set_track_field(
        &one(&ids[1]),
        TrackField::TitleOverride(Some("AAA first".into())),
    )
    .unwrap();
    lib.set_track_field(
        &one(&ids[2]),
        TrackField::ArtistOverride(Some("zzz last".into())),
    )
    .unwrap();
    let by_bpm = listing(&lib, sorted(SortColumn::Bpm, true));
    assert_eq!(by_bpm[0].id, ids[0]);
    let by_title = listing(&lib, sorted(SortColumn::Title, false));
    assert_eq!(by_title[0].id, ids[1]);
    let by_artist = listing(&lib, sorted(SortColumn::Artist, true));
    assert_eq!(by_artist[0].id, ids[2]);
}

#[test]
fn sorts_by_plays_and_likes() {
    use scdj_core::ScLikeData;
    let (mut lib, ids) = library_with_tracks(4);
    let tracks = fake_sc_tracks(4, 1);
    lib.execute(Command::SetScLikes {
        likes: vec![
            ScLikeData {
                sc_track_id: tracks[1].sc_track_id,
                liked_at: Some("2024-01-01T00:00:00Z".into()),
            },
            ScLikeData {
                sc_track_id: tracks[3].sc_track_id,
                liked_at: Some("2024-06-01T00:00:00Z".into()),
            },
        ],
        unliked: vec![],
        complete: false,
    })
    .unwrap();
    let liked = listing(&lib, sorted(SortColumn::Liked, true));
    assert_eq!(liked[0].id, ids[3]);
    assert_eq!(liked[1].id, ids[1]);
    let liked = listing(&lib, sorted(SortColumn::Liked, false));
    assert_eq!(liked[0].id, ids[1]);
    assert!(liked[2].liked_at.is_none() && liked[3].liked_at.is_none());

    for (i, count) in [(0usize, 3), (2, 1)] {
        for n in 0..count {
            lib.record_play(tracks[i].sc_track_id, 1_000 + n as i64 * 100_000, 10_000)
                .unwrap();
        }
    }
    let plays = listing(&lib, sorted(SortColumn::PlayCount, true));
    assert_eq!(
        (plays[0].id.as_str(), plays[1].id.as_str()),
        (ids[0].as_str(), ids[2].as_str())
    );
    assert!(plays[2].play_count == 0 && plays[3].play_count == 0);
    let plays = listing(&lib, sorted(SortColumn::PlayCount, false));
    assert_eq!(plays[0].id, ids[2]);
    let last = listing(&lib, sorted(SortColumn::LastPlayed, true));
    assert!(last[0].last_played_at.is_some() && last[2].last_played_at.is_none());
}

#[test]
fn sorted_pages_are_stable_and_filters_still_apply() {
    let (lib, ids) = library_with_tracks(40);
    // Many tracks share a genre or BPM: ties must not repeat or drop rows between pages.
    for column in [SortColumn::Genre, SortColumn::Bpm, SortColumn::Artist] {
        for descending in [false, true] {
            let sort = sorted(column, descending);
            let whole = lib
                .tracks(None, TrackScope::All, &Default::default(), sort, 0, 100)
                .unwrap();
            let mut paged = Vec::new();
            for offset in (0..40).step_by(7) {
                paged.extend(
                    lib.tracks(None, TrackScope::All, &Default::default(), sort, offset, 7)
                        .unwrap(),
                );
            }
            let whole_ids: Vec<_> = whole.iter().map(|t| &t.id).collect();
            let paged_ids: Vec<_> = paged.iter().map(|t| &t.id).collect();
            assert_eq!(whole_ids, paged_ids, "{column:?} descending={descending}");
            assert_eq!(whole_ids.len(), ids.len());
        }
    }
    // Ties are broken by the natural order: newest first.
    let by_genre = lib
        .tracks(
            None,
            TrackScope::All,
            &Default::default(),
            sorted(SortColumn::Genre, false),
            0,
            100,
        )
        .unwrap();
    let techno: Vec<_> = by_genre
        .iter()
        .filter(|t| t.sc_genre.as_deref() == Some("Techno"))
        .map(|t| t.created_at)
        .collect();
    assert!(techno.windows(2).all(|w| w[0] >= w[1]));
    // The text filter works with a sort; None keeps the natural order.
    let word = lib.track(&ids[0]).unwrap().unwrap().sc_title.unwrap();
    let first_word = word.split_whitespace().next().unwrap().to_string();
    let filtered = lib
        .tracks(
            Some(&first_word),
            TrackScope::All,
            &Default::default(),
            sorted(SortColumn::Title, false),
            0,
            100,
        )
        .unwrap();
    assert!(!filtered.is_empty() && filtered.len() < 40);
    let natural = lib
        .tracks(None, TrackScope::All, &Default::default(), None, 0, 100)
        .unwrap();
    assert_eq!(natural[0].id, ids[39]);
}

#[test]
fn a_snapshot_pages_stably_while_sort_values_change() {
    let (mut lib, ids) = library_with_tracks(30);
    let sort = sorted(SortColumn::Rating, true);
    for (i, id) in ids.iter().enumerate() {
        lib.set_track_field(&one(id), TrackField::Rating(Some(i as u8 % 5 + 1)))
            .unwrap();
    }
    let order = lib
        .track_order(None, TrackScope::All, &Default::default(), sort)
        .unwrap();
    assert_eq!(order.len(), 30);
    let whole = lib
        .tracks(None, TrackScope::All, &Default::default(), sort, 0, 100)
        .unwrap();
    let first = lib.tracks_by_rowids(&order[..10]).unwrap();
    // Ratings change between the pages: the snapshot's later pages don't shift.
    for id in &ids[..15] {
        lib.set_track_field(&one(id), TrackField::Rating(Some(1)))
            .unwrap();
    }
    let rest = lib.tracks_by_rowids(&order[10..]).unwrap();
    let paged: Vec<_> = first.iter().chain(&rest).map(|t| &t.id).collect();
    let expected: Vec<_> = whole.iter().map(|t| &t.id).collect();
    assert_eq!(paged, expected);
}

/// Timing of sorted pages on 50k tracks with the user's fields filled in. Run with
/// `cargo test -p scdj-core --release --test track_fields -- --ignored --nocapture`.
#[test]
#[ignore = "timing run"]
fn sorted_page_timings_on_fifty_thousand_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(&dir.path().join("library.db")).unwrap();
    let tracks = fake_sc_tracks(50_000, 1);
    let ids: Vec<String> = tracks
        .iter()
        .map(|t| track_id_for_soundcloud(t.sc_track_id))
        .collect();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    for (n, chunk) in ids.chunks(10_000).enumerate() {
        let n = n as u8;
        let keys = ["8A", "12B", "3A", "5B", "1A"];
        for field in [
            TrackField::Bpm(Some(100.0 + f64::from(n) * 7.0)),
            TrackField::Key(Some(keys[n as usize % keys.len()].into())),
            TrackField::Energy(Some(n % 10 + 1)),
            TrackField::Rating(Some(n % 5 + 1)),
            TrackField::Color(Some("#3e63dd".into())),
            TrackField::Comment(Some(format!("comment {n}"))),
        ] {
            lib.set_track_field(chunk, field).unwrap();
        }
    }
    let columns = [
        SortColumn::Title,
        SortColumn::Artist,
        SortColumn::Bpm,
        SortColumn::Key,
        SortColumn::Energy,
        SortColumn::Rating,
        SortColumn::Color,
        SortColumn::Genre,
        SortColumn::Duration,
        SortColumn::PlayCount,
        SortColumn::LastPlayed,
        SortColumn::Liked,
        SortColumn::Comment,
    ];
    let started = Instant::now();
    let order = lib
        .track_order(
            None,
            TrackScope::All,
            &Default::default(),
            sorted(SortColumn::Title, false),
        )
        .unwrap();
    eprintln!(
        "snapshot (Title): {:?}, {} ids, {} bytes of JSON",
        started.elapsed(),
        order.len(),
        serde_json::to_string(&order).unwrap().len()
    );
    let started = Instant::now();
    lib.tracks_by_rowids(&order[30_000..30_200]).unwrap();
    eprintln!("200 rows by id: {:?}", started.elapsed());
    let started = Instant::now();
    lib.tracks(None, TrackScope::All, &Default::default(), None, 0, 200)
        .unwrap();
    eprintln!("natural order      : {:?}", started.elapsed());
    for column in columns {
        for (offset, label) in [(0, "first page"), (30_000, "page at 30k")] {
            let started = Instant::now();
            let page = lib
                .tracks(
                    None,
                    TrackScope::All,
                    &Default::default(),
                    sorted(column, false),
                    offset,
                    200,
                )
                .unwrap();
            eprintln!(
                "{column:?} ascending, {label}: {:?} ({} rows)",
                started.elapsed(),
                page.len()
            );
        }
    }
}

//! Helpers shared by the library tests.

use scdj_core::dev::fake_sc_tracks;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_core::{Command, Error, Library};

/// A library with `count` fake tracks; returns their internal ids (oldest first).
pub fn library_with_tracks(count: usize) -> (Library, Vec<String>) {
    let mut lib = Library::open_in_memory().unwrap();
    let tracks = fake_sc_tracks(count, 1);
    let ids = tracks
        .iter()
        .map(|t| track_id_for_soundcloud(t.sc_track_id))
        .collect();
    lib.execute(Command::UpsertScTracks { tracks }).unwrap();
    (lib, ids)
}

/// The message of a refused command.
pub fn invalid(result: scdj_core::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Invalid(message)) => message,
        other => panic!("expected an invalid command, got {other:?}"),
    }
}

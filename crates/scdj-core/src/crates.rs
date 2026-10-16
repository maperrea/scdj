//! Crates (PLAN.md P4.7): the user's own playlists, in folders. Every change is a
//! command (see `command.rs`); the rules (names, nesting, what can hold tracks) are
//! checked when it is applied. Positions of tracks in a crate are fractional index keys
//! (`position.rs`) chosen here and carried in the command, so replaying the log gives the
//! same order.

use std::collections::HashSet;

use crate::command::{Command, CrateEntry, MAX_TAGGED_TRACKS};
use crate::error::{Error, Result};
use crate::ids::new_id;
use crate::library::Library;
use crate::model::{Crate, CrateKind, Track};
use crate::position::n_keys_between;
use crate::repo;

impl Library {
    /// Every crate and folder (build the tree from `parent_id`).
    pub fn crates(&self) -> Result<Vec<Crate>> {
        repo::list_crates(self.conn())
    }

    /// Creates a crate or folder inside the folder `parent_id` (`None`: top level).
    /// Returns its id.
    pub fn create_crate(
        &mut self,
        parent_id: Option<&str>,
        name: &str,
        kind: CrateKind,
    ) -> Result<String> {
        let id = new_id();
        self.execute(Command::CreateCrate {
            id: id.clone(),
            parent_id: parent_id.map(str::to_string),
            name: name.to_string(),
            kind,
        })?;
        Ok(id)
    }

    /// Renaming to the name it has already does nothing (no change-log entry).
    pub fn rename_crate(&mut self, id: &str, name: &str) -> Result<()> {
        if self
            .crates()?
            .iter()
            .any(|c| c.id == id && c.name == name.trim())
        {
            return Ok(());
        }
        self.execute(Command::RenameCrate {
            id: id.to_string(),
            name: name.to_string(),
        })
        .map(|_| ())
    }

    /// Moves a crate or folder into the folder `parent_id` (`None`: top level).
    /// Moving it to the folder it is in does nothing (no change-log entry).
    pub fn move_crate(&mut self, id: &str, parent_id: Option<&str>) -> Result<()> {
        if self
            .crates()?
            .iter()
            .any(|c| c.id == id && c.parent_id.as_deref() == parent_id)
        {
            return Ok(());
        }
        self.execute(Command::MoveCrate {
            id: id.to_string(),
            parent_id: parent_id.map(str::to_string),
        })
        .map(|_| ())
    }

    /// Removes a crate or folder and everything in it; the tracks stay in the library.
    /// Returns the ids of everything removed.
    pub fn delete_crate(&mut self, id: &str) -> Result<Vec<String>> {
        Ok(self
            .execute(Command::DeleteCrate { id: id.to_string() })?
            .ids)
    }

    /// The tracks of a crate in their order.
    pub fn crate_tracks(&self, crate_id: &str) -> Result<Vec<Track>> {
        repo::list_crate_tracks(self.conn(), crate_id)
    }

    /// The ids of the crates a track (internal id) is in.
    pub fn crate_ids_for_track(&self, track_id: &str) -> Result<Vec<String>> {
        repo::crate_ids_for_track(self.conn(), track_id)
    }

    /// Adds tracks (internal ids) after the last one of the crate, in the order given,
    /// and puts them into the library. Returns the tracks added (those not in it yet);
    /// nothing is written when there are none.
    pub fn add_to_crate(&mut self, crate_id: &str, track_ids: &[String]) -> Result<Vec<String>> {
        check_track_count(track_ids)?;
        Ok(self
            .execute_built(|tx| {
                let current = repo::crate_positions(tx, crate_id)?;
                let present: HashSet<&str> = current.iter().map(|(t, _)| t.as_str()).collect();
                let mut seen = HashSet::new();
                let new: Vec<&String> = track_ids
                    .iter()
                    .filter(|t| !present.contains(t.as_str()) && seen.insert(t.as_str()))
                    .collect();
                if new.is_empty() {
                    return Ok(None);
                }
                let last = current.last().map(|(_, p)| p.as_str());
                let positions = n_keys_between(last, None, new.len())?;
                let entries = new
                    .into_iter()
                    .zip(positions)
                    .map(|(track_id, position)| CrateEntry {
                        track_id: track_id.clone(),
                        position,
                    })
                    .collect();
                Ok(Some(Command::AddToCrate {
                    crate_id: crate_id.to_string(),
                    entries,
                }))
            })?
            .ids)
    }

    /// Removes tracks from the crate; they stay in the library. Returns the tracks that
    /// were in it; nothing is written when none were.
    pub fn remove_from_crate(
        &mut self,
        crate_id: &str,
        track_ids: &[String],
    ) -> Result<Vec<String>> {
        check_track_count(track_ids)?;
        Ok(self
            .execute_built(|tx| {
                let current = repo::crate_positions(tx, crate_id)?;
                let present: HashSet<&str> = current.iter().map(|(t, _)| t.as_str()).collect();
                let having: Vec<String> = track_ids
                    .iter()
                    .filter(|t| present.contains(t.as_str()))
                    .cloned()
                    .collect();
                Ok((!having.is_empty()).then(|| Command::RemoveFromCrate {
                    crate_id: crate_id.to_string(),
                    track_ids: having,
                }))
            })?
            .ids)
    }

    /// Moves tracks of the crate, keeping the order given, to just before `before` (a
    /// track of the crate that isn't among them; `None`: the end). Nothing is written
    /// when the order wouldn't change. Tracks that share a position (possible after a
    /// sync) get new, distinct positions along with the moved ones.
    pub fn move_in_crate(
        &mut self,
        crate_id: &str,
        track_ids: &[String],
        before: Option<&str>,
    ) -> Result<()> {
        check_track_count(track_ids)?;
        self.execute_built(|tx| {
            let current = repo::crate_positions(tx, crate_id)?;
            let in_crate: HashSet<&str> = current.iter().map(|(t, _)| t.as_str()).collect();
            let mut moved: Vec<&String> = Vec::new();
            let mut moved_set: HashSet<&str> = HashSet::new();
            for track_id in track_ids {
                if !in_crate.contains(track_id.as_str()) {
                    return Err(Error::Invalid(format!(
                        "track {track_id} is not in this crate"
                    )));
                }
                if moved_set.insert(track_id.as_str()) {
                    moved.push(track_id);
                }
            }
            if let Some(before) = before {
                if moved_set.contains(before) {
                    return Err(Error::Invalid(
                        "can't move tracks before one of themselves".into(),
                    ));
                }
                if !in_crate.contains(before) {
                    return Err(Error::Invalid(format!(
                        "track {before} is not in this crate"
                    )));
                }
            }
            // The others, in order; the moved ones go between two of them.
            let rest: Vec<&(String, String)> = current
                .iter()
                .filter(|(t, _)| !moved_set.contains(t.as_str()))
                .collect();
            let at = match before {
                Some(before) => rest
                    .iter()
                    .position(|(t, _)| t == before)
                    .unwrap_or(rest.len()),
                None => rest.len(),
            };
            let mut order: Vec<&str> = rest.iter().map(|(t, _)| t.as_str()).collect();
            for (i, m) in moved.iter().enumerate() {
                order.insert(at + i, m.as_str());
            }
            if order
                .iter()
                .copied()
                .eq(current.iter().map(|(t, _)| t.as_str()))
            {
                return Ok(None);
            }
            let prev = at.checked_sub(1).map(|i| rest[i].1.as_str());
            let next = rest.get(at).map(|(_, p)| p.as_str());
            let entry = |track_id: &str, position: String| CrateEntry {
                track_id: track_id.to_string(),
                position,
            };
            let entries: Vec<CrateEntry> = if prev.zip(next).is_some_and(|(p, n)| p >= n) {
                // Tied positions around the gap: key the whole tied run again.
                let tied = prev.unwrap_or_default();
                let start = rest.iter().position(|(_, p)| p == tied).unwrap_or(0);
                let end = rest.iter().rposition(|(_, p)| p == tied).unwrap_or(at);
                let left = start.checked_sub(1).map(|i| rest[i].1.as_str());
                let right = rest.get(end + 1).map(|(_, p)| p.as_str());
                let mut run: Vec<&str> = rest[start..at].iter().map(|(t, _)| t.as_str()).collect();
                run.extend(moved.iter().map(|m| m.as_str()));
                run.extend(rest[at..=end].iter().map(|(t, _)| t.as_str()));
                let positions = n_keys_between(left, right, run.len())?;
                run.into_iter()
                    .zip(positions)
                    .map(|(t, p)| entry(t, p))
                    .collect()
            } else {
                let positions = n_keys_between(prev, next, moved.len())?;
                moved
                    .iter()
                    .zip(positions)
                    .map(|(t, p)| entry(t, p))
                    .collect()
            };
            Ok(Some(Command::MoveInCrate {
                crate_id: crate_id.to_string(),
                entries,
            }))
        })
        .map(|_| ())
    }
}

/// Same limit as the commands', checked before filtering.
fn check_track_count(track_ids: &[String]) -> Result<()> {
    if track_ids.is_empty() || track_ids.len() > MAX_TAGGED_TRACKS {
        return Err(Error::Invalid(format!(
            "use between 1 and {MAX_TAGGED_TRACKS} tracks at a time"
        )));
    }
    Ok(())
}

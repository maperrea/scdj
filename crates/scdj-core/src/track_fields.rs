//! The user's own data on tracks (PLAN.md P4.1): title and artist overrides, BPM, key,
//! energy, rating, colour, comment. Every change is a [`Command::SetTrackField`]; the
//! command carries canonical values (see [`Library::set_track_field`]), so replaying the
//! change log gives the same result.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::command::{Command, MAX_TAGGED_TRACKS};
use crate::error::{Error, Result};
use crate::library::Library;
use crate::model::Track;
use crate::music_key::parse_key;
use crate::repo;

const MAX_NAME_CHARS: usize = 512;
const MAX_COMMENT_CHARS: usize = 2000;
pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 300.0;

/// One of the user's fields on a track and its new value; `None` clears it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "field", content = "value", rename_all = "camelCase")]
pub enum TrackField {
    /// Shown instead of SoundCloud's title.
    TitleOverride(Option<String>),
    /// Shown instead of SoundCloud's artist.
    ArtistOverride(Option<String>),
    /// 20 to 300.
    Bpm(Option<f64>),
    /// A Camelot code (`"8A"`).
    Key(Option<String>),
    /// 1 to 10.
    Energy(Option<u8>),
    /// 1 to 5.
    Rating(Option<u8>),
    /// `#rrggbb`.
    Color(Option<String>),
    Comment(Option<String>),
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

/// A text that is already trimmed, not empty, and at most `max` characters.
fn check_text(value: &Option<String>, what: &str, max: usize) -> Result<()> {
    let Some(text) = value else { return Ok(()) };
    if text.is_empty() || text.trim() != text {
        return Err(invalid(format!("the {what} is empty or not trimmed")));
    }
    if text.chars().count() > max {
        return Err(invalid(format!(
            "the {what} is longer than {max} characters"
        )));
    }
    Ok(())
}

impl TrackField {
    /// Checks the value (before anything is written).
    pub(crate) fn validate(&self) -> Result<()> {
        match self {
            TrackField::TitleOverride(v) => check_text(v, "title", MAX_NAME_CHARS),
            TrackField::ArtistOverride(v) => check_text(v, "artist", MAX_NAME_CHARS),
            TrackField::Comment(v) => check_text(v, "comment", MAX_COMMENT_CHARS),
            TrackField::Bpm(Some(bpm))
                if !(bpm.is_finite() && (MIN_BPM..=MAX_BPM).contains(bpm)) =>
            {
                Err(invalid(format!(
                    "the BPM must be between {MIN_BPM} and {MAX_BPM}"
                )))
            }
            TrackField::Key(Some(key)) if parse_key(key).as_deref() != Some(key.as_str()) => {
                Err(invalid(format!("{key:?} is not a Camelot key (1A to 12B)")))
            }
            TrackField::Energy(Some(energy)) if !(1..=10).contains(energy) => {
                Err(invalid("the energy must be between 1 and 10"))
            }
            TrackField::Rating(Some(rating)) if !(1..=5).contains(rating) => {
                Err(invalid("the rating must be between 1 and 5"))
            }
            TrackField::Color(Some(color))
                if !(color.len() == 7
                    && color.starts_with('#')
                    && color[1..].bytes().all(|b| b.is_ascii_hexdigit())) =>
            {
                Err(invalid(format!(
                    "invalid colour {color:?} (expected #rrggbb)"
                )))
            }
            _ => Ok(()),
        }
    }

    /// The canonical form of what the user typed (see [`Self::normalized`]), checked.
    /// Fails for a value that would be refused, so callers can find out before they
    /// change anything else (e.g. store tracks).
    pub fn checked(self) -> Result<Self> {
        let field = self.normalized()?;
        field.validate()?;
        Ok(field)
    }

    /// The canonical form of what the user typed: texts trimmed (empty clears), a BPM
    /// rounded to two decimals, a key as a Camelot code (an unknown key is refused), a
    /// rating of 0 clearing it, a colour in lower case.
    fn normalized(self) -> Result<Self> {
        fn text(value: Option<String>) -> Option<String> {
            value
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        }
        Ok(match self {
            TrackField::TitleOverride(v) => TrackField::TitleOverride(text(v)),
            TrackField::ArtistOverride(v) => TrackField::ArtistOverride(text(v)),
            TrackField::Comment(v) => TrackField::Comment(text(v)),
            TrackField::Color(v) => TrackField::Color(text(v).map(|c| c.to_lowercase())),
            TrackField::Bpm(v) => TrackField::Bpm(v.map(|b| (b * 100.0).round() / 100.0)),
            TrackField::Key(v) => TrackField::Key(match text(v) {
                None => None,
                Some(key) => Some(parse_key(&key).ok_or_else(|| {
                    invalid(format!(
                        "{key:?} is not a key (try 8A, or a name like Am or C#m)"
                    ))
                })?),
            }),
            TrackField::Rating(v) => TrackField::Rating(v.filter(|r| *r != 0)),
            TrackField::Energy(v) => TrackField::Energy(v),
        })
    }
}

impl Library {
    /// Sets one of the user's fields on tracks (internal ids) and puts them into the
    /// library. At most 10 000 tracks at a time. A title or artist equal to SoundCloud's
    /// (for every track) clears the override instead. Returns the tracks that changed;
    /// nothing is written (no change-log entry) when none does.
    pub fn set_track_field(
        &mut self,
        track_ids: &[String],
        field: TrackField,
    ) -> Result<Vec<String>> {
        if track_ids.is_empty() || track_ids.len() > MAX_TAGGED_TRACKS {
            return Err(invalid(format!(
                "edit between 1 and {MAX_TAGGED_TRACKS} tracks at a time"
            )));
        }
        let mut field = field.checked()?;
        match &field {
            TrackField::TitleOverride(Some(title))
                if self.all_sc_match(track_ids, true, title)? =>
            {
                field = TrackField::TitleOverride(None);
            }
            TrackField::ArtistOverride(Some(artist))
                if self.all_sc_match(track_ids, false, artist)? =>
            {
                field = TrackField::ArtistOverride(None);
            }
            _ => {}
        }
        let changing = repo::tracks_to_set_field(self.conn(), track_ids, &field)?;
        if changing.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .execute(Command::SetTrackField {
                track_ids: changing,
                field,
            })?
            .ids)
    }

    /// Whether `value` is SoundCloud's title (or artist) of every stored track given.
    fn all_sc_match(&self, track_ids: &[String], title: bool, value: &str) -> Result<bool> {
        for id in track_ids {
            let Some((sc_title, sc_artist)) = repo::sc_title_and_artist(self.conn(), id)? else {
                return Ok(false);
            };
            let theirs = if title { sc_title } else { sc_artist };
            if theirs.as_deref() != Some(value) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The tracks among the given ones (internal ids) that are stored, with everything
    /// the library has on them (the user's fields, tags, likes).
    pub fn tracks_by_ids(&self, track_ids: &[String]) -> Result<HashMap<String, Track>> {
        repo::tracks_by_ids(self.conn(), track_ids)
    }
}

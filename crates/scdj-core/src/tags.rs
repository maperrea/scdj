//! User tags (PLAN.md P4.4): categories and tags the user makes up (set position, mood,
//! …) and puts on tracks. Every change is a command (see `command.rs`); the rules
//! (names, colours, hotkeys, exclusive categories) are checked when it is applied.
//! "Tags" here are never SoundCloud's own (see `TrackExtras::sc_tag_list`).

use crate::command::{Command, MAX_TAGGED_TRACKS};
use crate::error::{Error, Result};
use crate::ids::new_id;
use crate::library::Library;
use crate::model::TagCategory;
use crate::repo;

impl Library {
    /// The categories with their tags, in display order.
    pub fn tag_categories(&self) -> Result<Vec<TagCategory>> {
        repo::list_tag_categories(self.conn())
    }

    /// The live tag ids of each of the given tracks (internal ids), in display order;
    /// untagged tracks are left out.
    pub fn tag_ids_for(
        &self,
        track_ids: &[String],
    ) -> Result<std::collections::HashMap<String, Vec<String>>> {
        repo::tag_ids_for(self.conn(), track_ids)
    }

    /// Creates a category (`color` as `#rrggbb`). Returns its id.
    pub fn create_tag_category(
        &mut self,
        name: &str,
        color: Option<&str>,
        is_exclusive: bool,
    ) -> Result<String> {
        let id = new_id();
        self.execute(Command::CreateTagCategory {
            id: id.clone(),
            name: name.to_string(),
            color: color.map(str::to_string),
            is_exclusive,
        })?;
        Ok(id)
    }

    pub fn rename_tag_category(&mut self, id: &str, name: &str) -> Result<()> {
        self.execute(Command::RenameTagCategory {
            id: id.to_string(),
            name: name.to_string(),
        })
        .map(|_| ())
    }

    pub fn set_tag_category_color(&mut self, id: &str, color: Option<&str>) -> Result<()> {
        self.execute(Command::SetTagCategoryColor {
            id: id.to_string(),
            color: color.map(str::to_string),
        })
        .map(|_| ())
    }

    /// Turning it on fails when a track already has several tags of the category.
    pub fn set_tag_category_exclusive(&mut self, id: &str, is_exclusive: bool) -> Result<()> {
        self.execute(Command::SetTagCategoryExclusive {
            id: id.to_string(),
            is_exclusive,
        })
        .map(|_| ())
    }

    /// Removes the category, its tags, and their use on tracks.
    pub fn delete_tag_category(&mut self, id: &str) -> Result<()> {
        self.execute(Command::DeleteTagCategory { id: id.to_string() })
            .map(|_| ())
    }

    /// Creates a tag with the lowest free hotkey of its category (none when all nine are
    /// taken). Returns its id.
    pub fn create_tag(
        &mut self,
        category_id: &str,
        name: &str,
        color: Option<&str>,
    ) -> Result<String> {
        let id = new_id();
        let hotkey = repo::free_tag_hotkey(self.conn(), category_id)?;
        self.execute(Command::CreateTag {
            id: id.clone(),
            category_id: category_id.to_string(),
            name: name.to_string(),
            color: color.map(str::to_string),
            hotkey,
        })?;
        Ok(id)
    }

    pub fn rename_tag(&mut self, id: &str, name: &str) -> Result<()> {
        self.execute(Command::RenameTag {
            id: id.to_string(),
            name: name.to_string(),
        })
        .map(|_| ())
    }

    pub fn set_tag_color(&mut self, id: &str, color: Option<&str>) -> Result<()> {
        self.execute(Command::SetTagColor {
            id: id.to_string(),
            color: color.map(str::to_string),
        })
        .map(|_| ())
    }

    /// Sets the tag's hotkey (`"1"` to `"9"`, or `None`); another tag of the category that
    /// has it loses it.
    pub fn set_tag_hotkey(&mut self, id: &str, hotkey: Option<&str>) -> Result<()> {
        self.execute(Command::SetTagHotkey {
            id: id.to_string(),
            hotkey: hotkey.map(str::to_string),
        })
        .map(|_| ())
    }

    /// Moves the tracks of `source` to `target` and removes `source`.
    pub fn merge_tags(&mut self, source: &str, target: &str) -> Result<()> {
        self.execute(Command::MergeTags {
            source_id: source.to_string(),
            target_id: target.to_string(),
        })
        .map(|_| ())
    }

    /// Removes the tag and its use on tracks.
    pub fn delete_tag(&mut self, id: &str) -> Result<()> {
        self.execute(Command::DeleteTag { id: id.to_string() })
            .map(|_| ())
    }

    /// Tags tracks (internal ids) and puts them into the library; in an exclusive
    /// category their other tags of it go. At most 10 000 tracks at a time. Returns the
    /// tracks that changed; nothing is written (no change-log entry) when none does.
    pub fn tag_tracks(&mut self, tag_id: &str, track_ids: &[String]) -> Result<Vec<String>> {
        check_track_count(track_ids)?;
        let changing = repo::tracks_to_tag(self.conn(), tag_id, track_ids)?;
        self.execute_tagging(tag_id, &changing, true)
    }

    /// Removes the tag from tracks (internal ids); they stay in the library. Returns the
    /// tracks that had it; nothing is written when none did.
    pub fn untag_tracks(&mut self, tag_id: &str, track_ids: &[String]) -> Result<Vec<String>> {
        check_track_count(track_ids)?;
        let having = repo::tracks_with_tag(self.conn(), tag_id, track_ids)?;
        self.execute_tagging(tag_id, &having, false)
    }

    /// Applies a tagging command, unless there are no tracks left to change.
    fn execute_tagging(
        &mut self,
        tag_id: &str,
        track_ids: &[String],
        on: bool,
    ) -> Result<Vec<String>> {
        let tag_id = tag_id.to_string();
        let track_ids = track_ids.to_vec();
        if track_ids.is_empty() {
            return Ok(Vec::new());
        }
        let command = if on {
            Command::TagTracks { tag_id, track_ids }
        } else {
            Command::UntagTracks { tag_id, track_ids }
        };
        Ok(self.execute(command)?.ids)
    }
}

/// Same limit as the command's, checked before filtering so an oversized list is refused
/// even when most of it would be left out.
fn check_track_count(track_ids: &[String]) -> Result<()> {
    if track_ids.is_empty() || track_ids.len() > MAX_TAGGED_TRACKS {
        return Err(Error::Invalid(format!(
            "tag between 1 and {MAX_TAGGED_TRACKS} tracks at a time"
        )));
    }
    Ok(())
}

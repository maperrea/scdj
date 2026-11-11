//! JSON export and import of everything the user made (PLAN.md P4.8): tags, crates,
//! the user's fields on tracks, play history, likes, and library settings, keyed by
//! SoundCloud track id, so a library survives a reinstall or moves to another machine.
//!
//! Importing is a merge: nothing local is deleted or overwritten except the user's own
//! track fields the export has a value for. It is one command
//! ([`Command::ImportLibraryData`]), so it is atomic and logged.
//!
//! Not exported: mirrors of SoundCloud playlists and the feed (they come back with a
//! SoundCloud sync), local audio files (`track_file`: paths are per machine), device settings,
//! the session token and any other secret, the change log.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::Path;

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::command::Command;
use crate::error::{Error, Result};
use crate::hlc::wall_clock_ms;
use crate::ids::{new_id, track_id_for_soundcloud};
use crate::library::Library;
use crate::model::{CrateKind, LinkedAccount, ScTrackData};
use crate::position::key_between;
use crate::repo;
use crate::settings::keys;
use crate::track_fields::TrackField;

pub const EXPORT_FORMAT: &str = "scdj-library-export";
pub const EXPORT_VERSION: u32 = 1;

const MAX_TAG_NAME_CHARS: usize = 64;
const MAX_TEXT_CHARS: usize = 512;
/// How many skipped items are written to the log (the summary keeps all of them).
const MAX_LOGGED_SKIPS: usize = 200;

/// Library settings an import may set (anything else in a file is skipped).
const KNOWN_LIBRARY_SETTINGS: &[&str] = &[
    keys::FEED_ADDS_TO_LIBRARY.name,
    keys::SOUNDCLOUD_ACCOUNT.name,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryExport {
    pub format: String,
    pub version: u32,
    /// Unix ms.
    pub exported_at: i64,
    pub app_version: String,
    pub tracks: Vec<ExportTrack>,
    /// Live tags, parents before children.
    pub tags: Vec<ExportTag>,
    /// Live crates and folders, parents first.
    pub crates: Vec<ExportCrate>,
    /// Library-scoped settings by name.
    #[serde(default)]
    pub library_settings: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTrack {
    pub sc_track_id: u64,
    /// SoundCloud's data as stored, enough to recreate the track offline.
    pub soundcloud: ScTrackData,
    pub in_library: bool,
    /// Unix ms the track was first stored.
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drm_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist_override: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remixer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<ExportLike>,
    /// Ids of the tags it has (see [`LibraryExport::tags`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plays: Vec<ExportPlay>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportLike {
    /// SoundCloud's timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liked_at: Option<String>,
    /// Unix ms the like was noticed gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unliked_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportPlay {
    pub started_at: i64,
    pub listened_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTag {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default)]
    pub children_exclusive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,
    pub sort: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportCrate {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub name: String,
    pub kind: CrateKind,
    pub sort: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<ExportCrateTrack>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportCrateTrack {
    pub sc_track_id: u64,
    /// Fractional index key (`position.rs`).
    pub position: String,
    pub added_at: i64,
}

/// What an export holds, for messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportCounts {
    pub tracks: usize,
    pub tags: usize,
    pub crates: usize,
    pub crate_tracks: usize,
    pub plays: usize,
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub tracks_created: usize,
    /// Tracks that were already stored and got something from the export.
    pub tracks_updated: usize,
    pub tags_created: usize,
    pub tags_matched: usize,
    pub crates_created: usize,
    pub crates_matched: usize,
    pub track_tags_added: usize,
    pub crate_tracks_added: usize,
    pub plays_added: usize,
    pub likes_set: usize,
    pub settings_set: usize,
    /// What could not be imported, one line each (also logged as warnings).
    pub skipped: Vec<String>,
}

impl ImportSummary {
    /// Whether the import wrote nothing (everything was there already, or skipped).
    pub fn is_noop(&self) -> bool {
        self.tracks_created
            + self.tracks_updated
            + self.tags_created
            + self.crates_created
            + self.track_tags_added
            + self.crate_tracks_added
            + self.plays_added
            + self.likes_set
            + self.settings_set
            == 0
    }
}

impl LibraryExport {
    /// Fails for a file that isn't an export or comes from a newer version.
    pub fn check_header(&self) -> Result<()> {
        check_header(&self.format, self.version)
    }

    pub fn counts(&self) -> ExportCounts {
        ExportCounts {
            tracks: self.tracks.len(),
            tags: self.tags.len(),
            crates: self.crates.len(),
            crate_tracks: self.crates.iter().map(|c| c.tracks.len()).sum(),
            plays: self.tracks.iter().map(|t| t.plays.len()).sum(),
        }
    }
}

impl LibraryExport {
    /// Writes the export as JSON to `path`, through a temporary file, so a failure never
    /// leaves half a file.
    pub fn write_to(&self, path: &Path) -> Result<()> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        let result = (|| -> std::io::Result<()> {
            let mut out = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            serde_json::to_writer(&mut out, self)?;
            out.flush()?;
            out.get_ref().sync_all()?;
            drop(out);
            std::fs::rename(&tmp, path)?;
            if let Some(dir) = path.parent() {
                crate::backup::sync_dir(if dir.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    dir
                });
            }
            Ok(())
        })();
        result.map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            Error::Export(format!("cannot write {}: {e}", path.display()))
        })
    }
}

fn check_header(format: &str, version: u32) -> Result<()> {
    if format != EXPORT_FORMAT {
        return Err(Error::Export(format!(
            "not a ScDJ export (format {format:?})"
        )));
    }
    if version > EXPORT_VERSION {
        return Err(Error::Export(format!(
            "this export has version {version}; this ScDJ reads up to version {EXPORT_VERSION} (update ScDJ)"
        )));
    }
    Ok(())
}

/// Reads an export file, checking its format and version.
pub fn read_export(path: &Path) -> Result<LibraryExport> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::Export(format!("cannot read {}: {e}", path.display())))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| Error::Export(format!("{} is not valid JSON: {e}", path.display())))?;
    let format = value.get("format").and_then(|v| v.as_str()).unwrap_or("");
    let version = value.get("version").and_then(|v| v.as_u64()).unwrap_or(0);
    check_header(format, version.min(u64::from(u32::MAX)) as u32)?;
    serde_json::from_value(value)
        .map_err(|e| Error::Export(format!("{} is damaged: {e}", path.display())))
}

impl Library {
    /// Everything the user made, in one consistent read.
    pub fn export_data(&self) -> Result<LibraryExport> {
        let tx = self.conn().unchecked_transaction()?;
        let mut export = LibraryExport {
            format: EXPORT_FORMAT.into(),
            version: EXPORT_VERSION,
            exported_at: wall_clock_ms() as i64,
            app_version: env!("CARGO_PKG_VERSION").into(),
            tracks: Vec::new(),
            tags: Vec::new(),
            crates: Vec::new(),
            library_settings: BTreeMap::new(),
        };
        export.tracks = export_tracks(&tx)?;
        export.tags = export_tags(&tx)?;
        export.crates = export_crates(&tx)?;
        export.library_settings = export_settings(&tx)?;
        Ok(export)
    }

    /// Writes [`Self::export_data`] to `path` (see [`LibraryExport::write_to`]).
    pub fn write_export(&self, path: &Path) -> Result<ExportCounts> {
        let export = self.export_data()?;
        export.write_to(path)?;
        Ok(export.counts())
    }

    /// Merges an export into the library (see the module docs), as one command.
    pub fn import_data(&mut self, export: LibraryExport) -> Result<ImportSummary> {
        let summary = self
            .execute(Command::ImportLibraryData(Box::new(export)))?
            .import
            .ok_or_else(|| Error::Export("the import produced no summary".into()))?;
        // Logged only now that the import is committed (or found nothing to do).
        for line in summary.skipped.iter().take(MAX_LOGGED_SKIPS) {
            warn!(target: "scdj::import", "{line}");
        }
        if summary.skipped.len() > MAX_LOGGED_SKIPS {
            warn!(
                target: "scdj::import",
                "… and {} more", summary.skipped.len() - MAX_LOGGED_SKIPS
            );
        }
        info!(
            target: "scdj::import",
            tracks_created = summary.tracks_created,
            tracks_updated = summary.tracks_updated,
            tags_created = summary.tags_created,
            tags_matched = summary.tags_matched,
            crates_created = summary.crates_created,
            crates_matched = summary.crates_matched,
            track_tags_added = summary.track_tags_added,
            crate_tracks_added = summary.crate_tracks_added,
            plays_added = summary.plays_added,
            likes_set = summary.likes_set,
            settings_set = summary.settings_set,
            skipped = summary.skipped.len(),
            "imported library data"
        );
        Ok(summary)
    }
}

// ---- Export -------------------------------------------------------------------

fn export_tracks(conn: &Connection) -> Result<Vec<ExportTrack>> {
    let mut likes: HashMap<String, ExportLike> = HashMap::new();
    for row in conn
        .prepare("SELECT track_id, liked_at, unliked_at FROM sc_like")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ExportLike {
                    liked_at: r.get(1)?,
                    unliked_at: r.get(2)?,
                },
            ))
        })?
    {
        let (id, like) = row?;
        likes.insert(id, like);
    }
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    for row in conn
        .prepare(
            "SELECT tt.track_id, tt.tag_id FROM track_tag tt
             JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
             ORDER BY g.sort, g.name, g.id",
        )?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
    {
        let (track, tag) = row?;
        tags.entry(track).or_default().push(tag);
    }
    let mut plays: HashMap<String, Vec<ExportPlay>> = HashMap::new();
    for row in conn
        .prepare(
            "SELECT track_id, started_at, listened_ms FROM play_history
             ORDER BY started_at, listened_ms, id",
        )?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ExportPlay {
                    started_at: r.get(1)?,
                    listened_ms: r.get(2)?,
                },
            ))
        })?
    {
        let (track, play) = row?;
        plays.entry(track).or_default().push(play);
    }

    let mut statement = conn.prepare(
        "SELECT id, sc_track_id, sc_available, sc_permalink_url, sc_user_id, sc_user_name,
                sc_title, sc_artist, sc_artwork_url, sc_waveform_url, sc_genre, sc_tag_list,
                sc_bpm, sc_label_name, sc_release_year, sc_duration_ms, sc_policy,
                sc_streamable, sc_downloadable, sc_purchase_url, sc_purchase_title,
                sc_playability, in_library, created_at, sc_drm_only, title_override,
                artist_override, remixer, bpm, musical_key, energy, rating, color, comment
         FROM track t
         WHERE deleted_at IS NULL AND sc_track_id IS NOT NULL AND (
               in_library = 1 OR play_count > 0
            OR title_override IS NOT NULL OR artist_override IS NOT NULL OR remixer IS NOT NULL
            OR bpm IS NOT NULL OR musical_key IS NOT NULL OR energy IS NOT NULL
            OR rating IS NOT NULL OR color IS NOT NULL OR comment IS NOT NULL
            OR EXISTS (SELECT 1 FROM track_tag WHERE track_id = t.id)
            OR EXISTS (SELECT 1 FROM crate_track WHERE track_id = t.id)
            OR EXISTS (SELECT 1 FROM play_history WHERE track_id = t.id)
            OR EXISTS (SELECT 1 FROM sc_like WHERE track_id = t.id))
         ORDER BY created_at, sc_track_id",
    )?;
    let rows = statement.query_map([], |r| {
        let id: String = r.get(0)?;
        let sc_track_id = r.get::<_, i64>(1)? as u64;
        Ok((
            id,
            ExportTrack {
                sc_track_id,
                soundcloud: ScTrackData {
                    sc_track_id,
                    available: r.get(2)?,
                    permalink_url: r.get(3)?,
                    user_id: r.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                    user_name: r.get(5)?,
                    title: r.get(6)?,
                    artist: r.get(7)?,
                    artwork_url: r.get(8)?,
                    waveform_url: r.get(9)?,
                    genre: r.get(10)?,
                    tag_list: r.get(11)?,
                    bpm: r.get(12)?,
                    label_name: r.get(13)?,
                    release_year: r.get(14)?,
                    duration_ms: r.get::<_, Option<i64>>(15)?.map(|v| v as u64),
                    policy: r.get(16)?,
                    streamable: r.get(17)?,
                    downloadable: r.get(18)?,
                    purchase_url: r.get(19)?,
                    purchase_title: r.get(20)?,
                    playability: r.get(21)?,
                },
                in_library: r.get(22)?,
                created_at: r.get(23)?,
                drm_only: r.get(24)?,
                title_override: r.get(25)?,
                artist_override: r.get(26)?,
                remixer: r.get(27)?,
                bpm: r.get(28)?,
                key: r.get(29)?,
                energy: r.get(30)?,
                // A rating of 0 means none.
                rating: r.get::<_, Option<u8>>(31)?.filter(|v| *v != 0),
                color: r.get(32)?,
                comment: r.get(33)?,
                like: None,
                tags: Vec::new(),
                plays: Vec::new(),
            },
        ))
    })?;
    let mut tracks = Vec::new();
    for row in rows {
        let (id, mut track) = row?;
        track.like = likes.remove(&id);
        track.tags = tags.remove(&id).unwrap_or_default();
        track.plays = plays.remove(&id).unwrap_or_default();
        tracks.push(track);
    }
    Ok(tracks)
}

fn export_tags(conn: &Connection) -> Result<Vec<ExportTag>> {
    let all = conn
        .prepare(
            "SELECT id, parent_id, name, color, children_exclusive, hotkey, sort FROM tag
             WHERE deleted_at IS NULL ORDER BY sort, name, id",
        )?
        .query_map([], |r| {
            Ok(ExportTag {
                id: r.get(0)?,
                parent_id: r.get(1)?,
                name: r.get(2)?,
                color: r.get(3)?,
                children_exclusive: r.get(4)?,
                hotkey: r.get(5)?,
                sort: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(parents_first(all, |t| &t.id, |t| t.parent_id.as_deref()))
}

fn export_crates(conn: &Connection) -> Result<Vec<ExportCrate>> {
    let mut entries: HashMap<String, Vec<ExportCrateTrack>> = HashMap::new();
    for row in conn
        .prepare(
            "SELECT ct.crate_id, t.sc_track_id, ct.position, ct.added_at FROM crate_track ct
             JOIN track t ON t.id = ct.track_id AND t.deleted_at IS NULL
             WHERE t.sc_track_id IS NOT NULL ORDER BY ct.position, ct.track_id",
        )?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ExportCrateTrack {
                    sc_track_id: r.get::<_, i64>(1)? as u64,
                    position: r.get(2)?,
                    added_at: r.get(3)?,
                },
            ))
        })?
    {
        let (crate_id, entry) = row?;
        entries.entry(crate_id).or_default().push(entry);
    }
    let all = conn
        .prepare(
            "SELECT id, parent_id, name, kind, sort FROM crate
             WHERE deleted_at IS NULL ORDER BY sort, name, id",
        )?
        .query_map([], |r| {
            let kind: String = r.get(3)?;
            Ok(ExportCrate {
                id: r.get(0)?,
                parent_id: r.get(1)?,
                name: r.get(2)?,
                kind: if kind == "folder" {
                    CrateKind::Folder
                } else {
                    CrateKind::Crate
                },
                sort: r.get(4)?,
                tracks: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut ordered = parents_first(all, |c| &c.id, |c| c.parent_id.as_deref());
    for item in &mut ordered {
        item.tracks = entries.remove(&item.id).unwrap_or_default();
    }
    Ok(ordered)
}

/// Puts parents before their children (keeping the given order otherwise); items whose
/// parent isn't in the list are dropped.
fn parents_first<T>(
    items: Vec<T>,
    id: impl Fn(&T) -> &str,
    parent: impl Fn(&T) -> Option<&str>,
) -> Vec<T> {
    let mut placed: HashSet<String> = HashSet::new();
    let mut pending = items;
    let mut out = Vec::with_capacity(pending.len());
    loop {
        let before = pending.len();
        let mut next = Vec::new();
        for item in pending {
            if parent(&item).is_none_or(|p| placed.contains(p)) {
                placed.insert(id(&item).to_string());
                out.push(item);
            } else {
                next.push(item);
            }
        }
        pending = next;
        if pending.is_empty() || pending.len() == before {
            return out;
        }
    }
}

fn export_settings(conn: &Connection) -> Result<BTreeMap<String, serde_json::Value>> {
    let mut out = BTreeMap::new();
    for row in conn
        .prepare("SELECT key, value_json FROM setting WHERE substr(key, 1, 8) = 'library.'")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
    {
        let (key, json) = row?;
        out.insert(key[8..].to_string(), serde_json::from_str(&json)?);
    }
    Ok(out)
}

// ---- Import -------------------------------------------------------------------

/// Merges `data` into the library inside `tx`. Returns the summary (the ids touched are
/// not listed: the import changes too many things to name).
///
/// Note for sync (Phase 9): ids are generated while applying (`new_id` for plays, and for
/// tags and crates whose id is taken), so replaying this command on another device would
/// not give the same rows. A new device must start from a snapshot, not replay this op.
pub(crate) fn apply_import(
    tx: &Transaction,
    data: &LibraryExport,
    now: i64,
) -> Result<(Vec<String>, ImportSummary)> {
    data.check_header()?;
    let mut importer = Importer {
        tx,
        now,
        summary: ImportSummary::default(),
        skip_likes: false,
    };
    // Likes of another SoundCloud account must not mix into this library.
    let local_account = repo::get_setting::<serde_json::Value>(
        tx,
        &format!("library.{}", keys::SOUNDCLOUD_ACCOUNT.name),
    )?;
    let skip_likes = match (
        data.library_settings.get(keys::SOUNDCLOUD_ACCOUNT.name),
        local_account,
    ) {
        (Some(theirs), Some(ours)) if *theirs != ours => {
            importer.skip(
                "likes: the export is from another SoundCloud account than this library, so none were imported"
                    .into(),
            );
            true
        }
        _ => false,
    };
    importer.skip_likes = skip_likes;
    let tags = importer.tags(&data.tags)?;
    let crates = importer.crates(&data.crates)?;
    importer.tracks(&data.tracks, &tags)?;
    importer.crate_tracks(&data.crates, &crates)?;
    importer.settings(&data.library_settings)?;
    Ok((Vec::new(), importer.summary))
}

struct Importer<'a> {
    tx: &'a Transaction<'a>,
    now: i64,
    summary: ImportSummary,
    skip_likes: bool,
}

fn is_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether the text is trimmed, not empty and at most `max` characters.
fn clean_text(text: &str, max: usize) -> bool {
    !text.is_empty() && text.trim() == text && text.chars().count() <= max
}

impl Importer<'_> {
    /// Notes an item that can't be imported. Logged after the commit (see `import_data`).
    fn skip(&mut self, message: String) {
        self.summary.skipped.push(message);
    }

    /// `id`, unless a row of the table has it already (a removed one), then a new id.
    fn free_id(&self, table: &str, id: &str) -> Result<String> {
        let taken = self.tx.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1)"),
            [id],
            |r| r.get::<_, bool>(0),
        )?;
        Ok(if taken || id.is_empty() {
            new_id()
        } else {
            id.to_string()
        })
    }

    /// Imports the tags; returns export tag id to local tag id.
    fn tags(&mut self, tags: &[ExportTag]) -> Result<HashMap<String, String>> {
        let mut map: HashMap<String, String> = HashMap::new();
        for tag in tags {
            let by_id: Option<String> = self
                .tx
                .query_row(
                    "SELECT id FROM tag WHERE id = ?1 AND deleted_at IS NULL",
                    [&tag.id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = by_id {
                map.insert(tag.id.clone(), id);
                self.summary.tags_matched += 1;
                continue;
            }
            let parent = match &tag.parent_id {
                None => None,
                Some(p) => match map.get(p) {
                    Some(local) => Some(local.clone()),
                    None => {
                        self.skip(format!(
                            "tag {:?}: its parent is missing or was skipped",
                            tag.name
                        ));
                        continue;
                    }
                },
            };
            let name = tag.name.trim();
            if !clean_text(name, MAX_TAG_NAME_CHARS) {
                self.skip(format!("tag {:?}: invalid name", tag.name));
                continue;
            }
            let lower = name.to_lowercase();
            let mut siblings = self.tx.prepare(
                "SELECT id, name, hotkey FROM tag WHERE parent_id IS ?1 AND deleted_at IS NULL",
            )?;
            let siblings: Vec<(String, String, Option<String>)> = siblings
                .query_map([&parent], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            if let Some((id, _, _)) = siblings.iter().find(|(_, n, _)| n.to_lowercase() == lower) {
                map.insert(tag.id.clone(), id.clone());
                self.summary.tags_matched += 1;
                continue;
            }
            let color = match tag.color.as_deref() {
                Some(c) if !is_color(c) => {
                    self.skip(format!(
                        "tag {name:?}: invalid colour {c:?}, imported without"
                    ));
                    None
                }
                other => other.map(str::to_lowercase),
            };
            let hotkey = match tag.hotkey.as_deref() {
                None => None,
                Some(k) if !matches!(k.as_bytes(), [b'1'..=b'9']) => {
                    self.skip(format!("tag {name:?}: invalid key {k:?}, imported without"));
                    None
                }
                Some(_) if parent.is_none() => {
                    self.skip(format!("tag {name:?}: top-level tags have no key"));
                    None
                }
                Some(k) if siblings.iter().any(|(_, _, h)| h.as_deref() == Some(k)) => {
                    self.skip(format!(
                        "tag {name:?}: key {k} is taken by a sibling, imported without"
                    ));
                    None
                }
                Some(k) => Some(k.to_string()),
            };
            let id = self.free_id("tag", &tag.id)?;
            self.tx.execute(
                "INSERT INTO tag (id, parent_id, name, color, children_exclusive, hotkey, sort,
                                  created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    parent,
                    name,
                    color,
                    tag.children_exclusive,
                    hotkey,
                    if tag.sort.is_empty() { &id } else { &tag.sort },
                    self.now
                ],
            )?;
            map.insert(tag.id.clone(), id);
            self.summary.tags_created += 1;
        }
        Ok(map)
    }

    /// Imports crates and folders (not their tracks); returns export id to local id.
    fn crates(&mut self, crates: &[ExportCrate]) -> Result<HashMap<String, String>> {
        let mut map: HashMap<String, String> = HashMap::new();
        for item in crates {
            let by_id: Option<String> = self
                .tx
                .query_row(
                    "SELECT kind FROM crate WHERE id = ?1 AND deleted_at IS NULL",
                    [&item.id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(kind) = by_id {
                if kind == item.kind.as_str() {
                    map.insert(item.id.clone(), item.id.clone());
                    self.summary.crates_matched += 1;
                } else {
                    self.skip(format!(
                        "crate {:?}: a {kind} with the same id exists here",
                        item.name
                    ));
                }
                continue;
            }
            let parent = match &item.parent_id {
                None => None,
                Some(p) => match map.get(p) {
                    Some(local) => Some(local.clone()),
                    None => {
                        self.skip(format!(
                            "crate {:?}: its folder is missing or was skipped",
                            item.name
                        ));
                        continue;
                    }
                },
            };
            let name = item.name.trim();
            if !clean_text(name, MAX_TAG_NAME_CHARS) {
                self.skip(format!("crate {:?}: invalid name", item.name));
                continue;
            }
            let lower = name.to_lowercase();
            let siblings: Vec<(String, String, String)> = self
                .tx
                .prepare(
                    "SELECT id, name, kind FROM crate WHERE parent_id IS ?1 AND deleted_at IS NULL",
                )?
                .query_map([&parent], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            if let Some((id, _, kind)) = siblings.iter().find(|(_, n, _)| n.to_lowercase() == lower)
            {
                if kind == item.kind.as_str() {
                    map.insert(item.id.clone(), id.clone());
                    self.summary.crates_matched += 1;
                } else {
                    self.skip(format!(
                        "crate {name:?}: there is already a {kind} with this name here"
                    ));
                }
                continue;
            }
            if let Some(parent) = &parent {
                let kind: String =
                    self.tx
                        .query_row("SELECT kind FROM crate WHERE id = ?1", [parent], |r| {
                            r.get(0)
                        })?;
                if kind != "folder" {
                    self.skip(format!(
                        "crate {name:?}: it would go into a crate, not a folder"
                    ));
                    continue;
                }
            }
            let id = self.free_id("crate", &item.id)?;
            self.tx.execute(
                "INSERT INTO crate (id, parent_id, name, kind, sort, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id,
                    parent,
                    name,
                    item.kind.as_str(),
                    if item.sort.is_empty() {
                        &id
                    } else {
                        &item.sort
                    },
                    self.now
                ],
            )?;
            map.insert(item.id.clone(), id);
            self.summary.crates_created += 1;
        }
        Ok(map)
    }

    /// Creates missing tracks and merges the user's data into all of them.
    fn tracks(&mut self, tracks: &[ExportTrack], tags: &HashMap<String, String>) -> Result<()> {
        for track in tracks {
            if track.sc_track_id == 0 {
                self.skip("a track without a SoundCloud id".into());
                continue;
            }
            let id = track_id_for_soundcloud(track.sc_track_id);
            let name = format!(
                "track {} ({})",
                track.sc_track_id,
                track.soundcloud.title.as_deref().unwrap_or("untitled")
            );
            let exists = self.tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM track WHERE id = ?1)",
                [&id],
                |r| r.get::<_, bool>(0),
            )?;
            let mut changes = 0;
            if !exists {
                // Written in full even when SoundCloud no longer had it, so what was
                // stored comes back as it was.
                repo::upsert_sc_track(
                    self.tx,
                    &ScTrackData {
                        sc_track_id: track.sc_track_id,
                        available: true,
                        ..track.soundcloud.clone()
                    },
                    self.now,
                    track.in_library,
                )?;
                self.tx.execute(
                    "UPDATE track SET sc_available = ?1, created_at = ?2 WHERE id = ?3",
                    params![
                        track.soundcloud.available,
                        if track.created_at > 0 {
                            track.created_at
                        } else {
                            self.now
                        },
                        id
                    ],
                )?;
                self.summary.tracks_created += 1;
            } else {
                if track.in_library {
                    changes += self.tx.execute(
                        "UPDATE track SET in_library = 1, updated_at = ?1 WHERE id = ?2 AND in_library = 0",
                        params![self.now, id],
                    )?;
                }
                changes += self.fill_stub(track, &id)?;
            }
            changes += self.fields(track, &id, &name)?;

            if let Some(like) = track.like.as_ref().filter(|_| !self.skip_likes) {
                let has_row = self.tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM sc_like WHERE track_id = ?1)",
                    [&id],
                    |r| r.get::<_, bool>(0),
                )?;
                if !has_row {
                    self.tx.execute(
                        "INSERT INTO sc_like (track_id, liked_at, unliked_at) VALUES (?1, ?2, ?3)",
                        params![id, like.liked_at, like.unliked_at],
                    )?;
                    self.summary.likes_set += 1;
                    changes += 1;
                }
            }

            for export_tag in &track.tags {
                let Some(tag_id) = tags.get(export_tag) else {
                    self.skip(format!("{name}: tag {export_tag} is not in the export"));
                    continue;
                };
                changes += self.tag_track(&id, tag_id, &name)?;
            }

            let mut plays = 0;
            for play in &track.plays {
                if play.started_at <= 0 || play.listened_ms < 0 {
                    self.skip(format!("{name}: invalid play record"));
                    continue;
                }
                let known = self.tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM play_history WHERE track_id = ?1 AND started_at = ?2)",
                    params![id, play.started_at],
                    |r| r.get::<_, bool>(0),
                )?;
                if !known {
                    self.tx.execute(
                        "INSERT INTO play_history (id, track_id, started_at, listened_ms)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![new_id(), id, play.started_at, play.listened_ms],
                    )?;
                    plays += 1;
                }
            }
            if plays > 0 {
                // Added to the count (not recounted), so a count ahead of the history stays.
                self.tx.execute(
                    "UPDATE track SET
                         play_count = play_count + ?3,
                         last_played_at = max(coalesce(last_played_at, 0),
                             (SELECT max(started_at) FROM play_history WHERE track_id = ?1)),
                         updated_at = ?2
                     WHERE id = ?1",
                    params![id, self.now, plays as i64],
                )?;
                self.summary.plays_added += plays;
                changes += plays;
            }
            if exists && changes > 0 {
                self.summary.tracks_updated += 1;
            }
        }
        Ok(())
    }

    /// A stored track whose SoundCloud data is empty (a stub) gets the export's, if it has
    /// any. `sc_available` stays as stored here. Returns 1 if filled.
    fn fill_stub(&mut self, track: &ExportTrack, id: &str) -> Result<usize> {
        let sc = &track.soundcloud;
        if sc.title.is_none() && sc.permalink_url.is_none() {
            return Ok(0);
        }
        Ok(self.tx.execute(
            "UPDATE track SET sc_permalink_url = ?2, sc_user_id = ?3, sc_user_name = ?4,
                 sc_title = ?5, sc_artist = ?6, sc_artwork_url = ?7, sc_waveform_url = ?8,
                 sc_genre = ?9, sc_tag_list = ?10, sc_bpm = ?11, sc_label_name = ?12,
                 sc_release_year = ?13, sc_duration_ms = ?14, sc_policy = ?15,
                 sc_streamable = ?16, sc_downloadable = ?17, sc_purchase_url = ?18,
                 sc_purchase_title = ?19, sc_playability = ?20, updated_at = ?21
             WHERE id = ?1 AND sc_title IS NULL AND sc_permalink_url IS NULL",
            params![
                id,
                sc.permalink_url,
                sc.user_id.map(|v| v as i64),
                sc.user_name,
                sc.title,
                sc.artist,
                sc.artwork_url,
                sc.waveform_url,
                sc.genre,
                sc.tag_list,
                sc.bpm,
                sc.label_name,
                sc.release_year,
                sc.duration_ms.map(|v| v as i64),
                sc.policy,
                sc.streamable,
                sc.downloadable,
                sc.purchase_url,
                sc.purchase_title,
                sc.playability,
                self.now
            ],
        )?)
    }

    /// Sets the user's fields the export has a value for. Returns how many changed.
    fn fields(&mut self, track: &ExportTrack, id: &str, name: &str) -> Result<usize> {
        let mut fields: Vec<TrackField> = Vec::new();
        let mut push = |field: Option<TrackField>| fields.extend(field);
        push(
            track
                .title_override
                .clone()
                .map(|v| TrackField::TitleOverride(Some(v))),
        );
        push(
            track
                .artist_override
                .clone()
                .map(|v| TrackField::ArtistOverride(Some(v))),
        );
        push(track.bpm.map(|v| TrackField::Bpm(Some(v))));
        push(track.key.clone().map(|v| TrackField::Key(Some(v))));
        push(track.energy.map(|v| TrackField::Energy(Some(v))));
        push(track.rating.map(|v| TrackField::Rating(Some(v))));
        push(
            track
                .color
                .as_ref()
                .map(|v| TrackField::Color(Some(v.to_lowercase()))),
        );
        push(track.comment.clone().map(|v| TrackField::Comment(Some(v))));

        let mut changed = 0;
        for field in fields {
            if let Err(e) = field.validate() {
                self.skip(format!("{name}: {e}"));
                continue;
            }
            let (column, value) = repo::column_and_value(&field);
            changed += self.set_column(id, column, value)?;
        }
        if let Some(remixer) = &track.remixer {
            if clean_text(remixer, MAX_TEXT_CHARS) {
                changed += self.set_column(id, "remixer", Value::Text(remixer.clone()))?;
            } else {
                self.skip(format!("{name}: invalid remixer"));
            }
        }
        if let Some(drm) = track.drm_only {
            // What playing showed here is never overwritten, only filled in.
            changed += self.tx.execute(
                "UPDATE track SET sc_drm_only = ?1, updated_at = ?2
                 WHERE id = ?3 AND sc_drm_only IS NULL",
                params![drm, self.now, id],
            )?;
        }
        Ok(changed)
    }

    fn set_column(&self, id: &str, column: &str, value: Value) -> Result<usize> {
        Ok(self.tx.execute(
            &format!(
                "UPDATE track SET {column} = ?1, updated_at = ?2 WHERE id = ?3 AND {column} IS NOT ?1"
            ),
            params![value, self.now, id],
        )?)
    }

    /// Puts a tag on a track unless it has it or an exclusive sibling. Returns 1 if added.
    fn tag_track(&mut self, track_id: &str, tag_id: &str, name: &str) -> Result<usize> {
        let has = self.tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM track_tag WHERE track_id = ?1 AND tag_id = ?2)",
            params![track_id, tag_id],
            |r| r.get::<_, bool>(0),
        )?;
        if has {
            return Ok(0);
        }
        let conflict: Option<String> = self
            .tx
            .query_row(
                "SELECT s.name FROM tag p
                 JOIN tag s ON s.parent_id = p.id AND s.deleted_at IS NULL
                 JOIN track_tag tt ON tt.tag_id = s.id AND tt.track_id = ?2
                 WHERE p.children_exclusive = 1
                   AND p.id = (SELECT parent_id FROM tag WHERE id = ?1)
                 LIMIT 1",
                params![tag_id, track_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(other) = conflict {
            self.skip(format!(
                "{name}: not tagged with {tag_id}: it already has {other:?}, and only one of them is allowed"
            ));
            return Ok(0);
        }
        self.tx.execute(
            "INSERT INTO track_tag (track_id, tag_id, created_at) VALUES (?1, ?2, ?3)",
            params![track_id, tag_id, self.now],
        )?;
        self.summary.track_tags_added += 1;
        Ok(1)
    }

    /// Adds the tracks of the exported crates that the local crates lack.
    fn crate_tracks(
        &mut self,
        crates: &[ExportCrate],
        map: &HashMap<String, String>,
    ) -> Result<()> {
        for item in crates {
            let Some(crate_id) = map.get(&item.id) else {
                continue;
            };
            if item.tracks.is_empty() {
                continue;
            }
            if item.kind != CrateKind::Crate {
                self.skip(format!("folder {:?} cannot hold tracks", item.name));
                continue;
            }
            let rows: Vec<(String, String)> = self
                .tx
                .prepare("SELECT track_id, position FROM crate_track WHERE crate_id = ?1")?
                .query_map([crate_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut present: HashSet<String> = rows.iter().map(|(t, _)| t.clone()).collect();
            let mut used: HashSet<String> = rows.iter().map(|(_, p)| p.clone()).collect();
            let mut last: Option<String> = rows.into_iter().map(|(_, p)| p).max();
            for entry in &item.tracks {
                let track_id = track_id_for_soundcloud(entry.sc_track_id);
                let exists = self.tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM track WHERE id = ?1 AND deleted_at IS NULL)",
                    [&track_id],
                    |r| r.get::<_, bool>(0),
                )?;
                if !exists {
                    self.skip(format!(
                        "crate {:?}: track {} is not in the export",
                        item.name, entry.sc_track_id
                    ));
                    continue;
                }
                if present.contains(&track_id) {
                    continue;
                }
                // The export's position, unless it is unusable or taken here.
                let usable = !used.contains(&entry.position)
                    && key_between(Some(&entry.position), None).is_ok();
                let position = if usable {
                    entry.position.clone()
                } else {
                    key_between(last.as_deref(), None)?
                };
                self.tx.execute(
                    "INSERT INTO crate_track (crate_id, track_id, position, added_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![crate_id, track_id, position, entry.added_at.max(0)],
                )?;
                if last.as_ref().is_none_or(|l| *l < position) {
                    last = Some(position.clone());
                }
                used.insert(position);
                present.insert(track_id.clone());
                self.summary.crate_tracks_added += 1;
            }
        }
        Ok(())
    }

    /// Sets the known library settings that are missing locally.
    fn settings(&mut self, settings: &BTreeMap<String, serde_json::Value>) -> Result<()> {
        for (name, value) in settings {
            if !KNOWN_LIBRARY_SETTINGS.contains(&name.as_str()) {
                self.skip(format!("setting {name:?} is not known to this version"));
                continue;
            }
            let valid = if name == keys::SOUNDCLOUD_ACCOUNT.name {
                serde_json::from_value::<LinkedAccount>(value.clone()).is_ok()
            } else {
                value.is_boolean()
            };
            if !valid {
                self.skip(format!("setting {name:?} has an invalid value"));
                continue;
            }
            let key = format!("library.{name}");
            let local = repo::get_setting::<serde_json::Value>(self.tx, &key)?;
            match local {
                None => {
                    repo::set_setting(self.tx, &key, value)?;
                    self.summary.settings_set += 1;
                }
                Some(local) if name == keys::SOUNDCLOUD_ACCOUNT.name && local != *value => {
                    self.skip(
                        "setting \"soundcloud_account\": this library belongs to another SoundCloud account, kept"
                            .into(),
                    );
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
}

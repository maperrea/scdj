//! JSON export and import of everything the user made (PLAN.md P4.8): tags, crates,
//! the user's fields on tracks, play history, likes, and library settings, keyed by
//! SoundCloud track id, so a library survives a reinstall or moves to another machine.
//!
//! Importing is a merge: nothing local is deleted or overwritten except the user's own
//! track fields the export has a value for. It is one command
//! ([`Command::ImportLibraryData`]), so it is atomic and logged.
//!
//! Not exported: mirrors of SoundCloud playlists and the feed (they come back with a
//! SoundCloud sync), local audio files (`track_file`) and saved exports (`saved_export`,
//! `exported_file`, `export_skipped`; paths are per machine), device settings, the session token and any other secret, the change log.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::Path;

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Params, Transaction, params};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use ts_rs::TS;

use crate::command::Command;
use crate::error::{Error, Result};
use crate::hlc::wall_clock_ms;
use crate::ids::{new_id, track_id_for_soundcloud};
use crate::library::Library;
use crate::model::{CrateKind, LinkedAccount, ScTrackData};
use crate::position::{key_between, n_keys_between};
use crate::repo::{self, query_all};
use crate::settings::keys;
use crate::track_fields::{MAX_NAME_CHARS, TrackField, check_color, check_text};

pub const EXPORT_FORMAT: &str = "scdj-library-export";
pub const EXPORT_VERSION: u32 = 1;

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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExportCounts {
    pub tracks: usize,
    pub tags: usize,
    pub crates: usize,
    pub crate_tracks: usize,
    pub plays: usize,
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "DataImportSummary")]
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

#[derive(Deserialize)]
struct Header {
    #[serde(default)]
    format: String,
    #[serde(default)]
    version: u32,
}

/// Reads an export file, checking its format and version.
pub fn read_export(path: &Path) -> Result<LibraryExport> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::Export(format!("cannot read {}: {e}", path.display())))?;
    // First on its own, for a clear message when the rest has another shape.
    let header: Header = serde_json::from_str(&text)
        .map_err(|e| Error::Export(format!("{} is not a ScDJ export: {e}", path.display())))?;
    check_header(&header.format, header.version)?;
    serde_json::from_str(&text)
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
        let counts = ImportSummary {
            skipped: Vec::new(),
            ..summary.clone()
        };
        let skipped = summary.skipped.len();
        info!(target: "scdj::import", ?counts, skipped, "imported library data");
        Ok(summary)
    }
}

// ---- Export -------------------------------------------------------------------

/// Rows of (id, item) as the items of each id, in the order of the rows.
fn grouped<T>(rows: Vec<(String, T)>) -> HashMap<String, Vec<T>> {
    let mut groups: HashMap<String, Vec<T>> = HashMap::new();
    for (id, item) in rows {
        groups.entry(id).or_default().push(item);
    }
    groups
}

fn export_tracks(conn: &Connection) -> Result<Vec<ExportTrack>> {
    let mut likes: HashMap<String, ExportLike> = query_all(
        conn,
        "SELECT track_id, liked_at, unliked_at FROM sc_like",
        [],
        |r| {
            let like = ExportLike {
                liked_at: r.get(1)?,
                unliked_at: r.get(2)?,
            };
            Ok((r.get(0)?, like))
        },
    )?;
    let mut tags = grouped(query_all(
        conn,
        "SELECT tt.track_id, tt.tag_id FROM track_tag tt
         JOIN tag g ON g.id = tt.tag_id AND g.deleted_at IS NULL
         ORDER BY g.sort, g.name, g.id",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?);
    let mut plays = grouped(query_all(
        conn,
        "SELECT track_id, started_at, listened_ms FROM play_history
         ORDER BY started_at, listened_ms, id",
        [],
        |r| {
            let play = ExportPlay {
                started_at: r.get(1)?,
                listened_ms: r.get(2)?,
            };
            Ok((r.get(0)?, play))
        },
    )?);

    let sql = format!(
        "SELECT id, in_library, created_at, sc_drm_only, title_override, artist_override,
                remixer, bpm, musical_key, energy, rating, color, comment, {}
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
         ORDER BY created_at, rowid",
        repo::sc_track_data_columns()
    );
    query_all(conn, &sql, [], |r| {
        let id: String = r.get(0)?;
        let soundcloud = repo::sc_track_data_from_row(r, 13)?;
        Ok(ExportTrack {
            sc_track_id: soundcloud.sc_track_id,
            soundcloud,
            in_library: r.get(1)?,
            created_at: r.get(2)?,
            drm_only: r.get(3)?,
            title_override: r.get(4)?,
            artist_override: r.get(5)?,
            remixer: r.get(6)?,
            bpm: r.get(7)?,
            key: r.get(8)?,
            energy: r.get(9)?,
            // A rating of 0 means none.
            rating: r.get::<_, Option<u8>>(10)?.filter(|v| *v != 0),
            color: r.get(11)?,
            comment: r.get(12)?,
            like: likes.remove(&id),
            tags: tags.remove(&id).unwrap_or_default(),
            plays: plays.remove(&id).unwrap_or_default(),
        })
    })
}

fn export_tags(conn: &Connection) -> Result<Vec<ExportTag>> {
    let all = query_all(
        conn,
        "SELECT id, parent_id, name, color, children_exclusive, hotkey, sort FROM tag
         WHERE deleted_at IS NULL ORDER BY sort, name, id",
        [],
        |r| {
            Ok(ExportTag {
                id: r.get(0)?,
                parent_id: r.get(1)?,
                name: r.get(2)?,
                color: r.get(3)?,
                children_exclusive: r.get(4)?,
                hotkey: r.get(5)?,
                sort: r.get(6)?,
            })
        },
    )?;
    Ok(parents_first(all, |t| &t.id, |t| t.parent_id.as_deref()))
}

fn export_crates(conn: &Connection) -> Result<Vec<ExportCrate>> {
    let mut entries = grouped(query_all(
        conn,
        "SELECT ct.crate_id, t.sc_track_id, ct.position, ct.added_at FROM crate_track ct
         JOIN track t ON t.id = ct.track_id AND t.deleted_at IS NULL
         WHERE t.sc_track_id IS NOT NULL ORDER BY ct.position, ct.track_id",
        [],
        |r| {
            let entry = ExportCrateTrack {
                sc_track_id: r.get(1)?,
                position: r.get(2)?,
                added_at: r.get(3)?,
            };
            Ok((r.get(0)?, entry))
        },
    )?);
    let all = query_all(
        conn,
        "SELECT id, parent_id, name, kind, sort FROM crate
         WHERE deleted_at IS NULL ORDER BY sort, name, id",
        [],
        |r| {
            let id: String = r.get(0)?;
            Ok(ExportCrate {
                tracks: entries.remove(&id).unwrap_or_default(),
                id,
                parent_id: r.get(1)?,
                name: r.get(2)?,
                kind: r.get(3)?,
                sort: r.get(4)?,
            })
        },
    )?;
    Ok(parents_first(all, |c| &c.id, |c| c.parent_id.as_deref()))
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

/// Merges `data` into the library inside `tx`.
///
/// Note for sync (Phase 9): ids are generated while applying (`new_id` for plays, and for
/// tags and crates whose id is taken), so replaying this command on another device would
/// not give the same rows. A new device must start from a snapshot, not replay this op.
pub(crate) fn apply_import(
    tx: &Transaction,
    data: &LibraryExport,
    now: i64,
) -> Result<ImportSummary> {
    let account = &keys::SOUNDCLOUD_ACCOUNT;
    let theirs = data.library_settings.get(account.name);
    let ours = repo::get_setting::<LinkedAccount>(tx, &account.storage_key())?;
    let mut importer = Importer {
        tx,
        now,
        summary: ImportSummary::default(),
        // By id: the username can change.
        other_account: theirs.zip(ours).is_some_and(|(theirs, ours)| {
            LinkedAccount::deserialize(theirs).map_or(true, |a| a.sc_user_id != ours.sc_user_id)
        }),
    };
    // Likes of another SoundCloud account must not mix into this library.
    if importer.other_account {
        importer.skip(
            "likes: the export is from another SoundCloud account than this library, so none were imported"
                .into(),
        );
    }
    let tags = importer.tags(&data.tags)?;
    let crates = importer.crates(&data.crates)?;
    importer.tracks(&data.tracks, &tags)?;
    importer.crate_tracks(&data.crates, &crates)?;
    importer.settings(&data.library_settings)?;
    Ok(importer.summary)
}

struct Importer<'a> {
    tx: &'a Transaction<'a>,
    now: i64,
    summary: ImportSummary,
    /// The export belongs to another SoundCloud account than this library.
    other_account: bool,
}

/// Where an exported tag or crate goes.
enum Place {
    /// It is this local one (by id, or by name under the same parent).
    Existing(String),
    New {
        parent: Option<String>,
        name: String,
    },
    /// Nowhere (noted).
    Skipped,
}

impl Importer<'_> {
    /// Notes an item that can't be imported. Logged after the commit (see `import_data`).
    fn skip(&mut self, message: String) {
        self.summary.skipped.push(message);
    }

    /// Whether the query finds a row.
    fn exists(&self, sql: &str, params: impl Params) -> Result<bool> {
        Ok(self.tx.prepare_cached(sql)?.exists(params)?)
    }

    /// `id`, unless a row of the table has it already (a removed one), then a new id.
    fn free_id(&self, table: &str, id: &str) -> Result<String> {
        let taken = self.exists(&format!("SELECT 1 FROM {table} WHERE id = ?1"), [id])?;
        Ok(if taken || id.is_empty() {
            new_id()
        } else {
            id.to_string()
        })
    }

    /// Finds the place of an exported item of `table` (`tag` or `crate`); `map` has the
    /// local ids of those before it.
    fn place(
        &mut self,
        table: &str,
        id: &str,
        parent_id: Option<&str>,
        name: &str,
        map: &HashMap<String, String>,
    ) -> Result<Place> {
        let live = format!("SELECT 1 FROM {table} WHERE id = ?1 AND deleted_at IS NULL");
        if self.exists(&live, [id])? {
            return Ok(Place::Existing(id.to_string()));
        }
        let parent = parent_id.map(|p| map.get(p).cloned());
        if parent == Some(None) {
            self.skip(format!(
                "{table} {name:?}: its parent is missing or was skipped"
            ));
            return Ok(Place::Skipped);
        }
        let parent = parent.flatten();
        let Ok(name) = repo::clean_name(table, name) else {
            self.skip(format!("{table} {name:?}: invalid name"));
            return Ok(Place::Skipped);
        };
        let same_name = repo::find_by_name(self.tx, table, parent.as_deref(), &name, "")?;
        Ok(match same_name {
            Some(local) => Place::Existing(local),
            None => Place::New { parent, name },
        })
    }

    /// Imports the tags; returns export tag id to local tag id.
    fn tags(&mut self, tags: &[ExportTag]) -> Result<HashMap<String, String>> {
        let mut map: HashMap<String, String> = HashMap::new();
        for tag in tags {
            let (parent, name) =
                match self.place("tag", &tag.id, tag.parent_id.as_deref(), &tag.name, &map)? {
                    Place::Existing(local) => {
                        map.insert(tag.id.clone(), local);
                        self.summary.tags_matched += 1;
                        continue;
                    }
                    Place::New { parent, name } => (parent, name),
                    Place::Skipped => continue,
                };
            let mut color = tag.color.as_ref().map(|c| c.to_lowercase());
            if check_color(color.as_deref()).is_err() {
                self.skip(format!(
                    "tag {name:?}: invalid colour {color:?}, imported without"
                ));
                color = None;
            }
            let mut hotkey = tag.hotkey.as_deref();
            if let Some(key) = hotkey {
                let siblings = repo::live_children(self.tx, parent.as_deref())?;
                let problem = if repo::check_hotkey(hotkey).is_err() {
                    Some("is invalid")
                } else if parent.is_none() {
                    Some("is on a top-level tag")
                } else if siblings.iter().any(|(_, _, k)| k.as_deref() == hotkey) {
                    Some("is taken by a sibling")
                } else {
                    None
                };
                if let Some(problem) = problem {
                    self.skip(format!(
                        "tag {name:?}: key {key:?} {problem}, imported without"
                    ));
                    hotkey = None;
                }
            }
            let id = self.free_id("tag", &tag.id)?;
            self.tx.execute(
                "INSERT INTO tag (id, parent_id, name, color, children_exclusive, hotkey, sort,
                                  created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, coalesce(nullif(?7, ''), ?1), ?8)",
                params![
                    id,
                    parent,
                    name,
                    color,
                    tag.children_exclusive,
                    hotkey,
                    tag.sort,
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
            let parent_id = item.parent_id.as_deref();
            let (parent, name) = match self.place("crate", &item.id, parent_id, &item.name, &map)? {
                Place::Existing(local) => {
                    let kind = repo::crate_kind(self.tx, &local)?;
                    if kind == item.kind {
                        map.insert(item.id.clone(), local);
                        self.summary.crates_matched += 1;
                    } else {
                        self.skip(format!(
                            "crate {:?}: there is already a {} with this name or id",
                            item.name,
                            kind.as_str()
                        ));
                    }
                    continue;
                }
                Place::New { parent, name } => (parent, name),
                Place::Skipped => continue,
            };
            if let Some(parent) = &parent
                && repo::crate_kind(self.tx, parent)? != CrateKind::Folder
            {
                self.skip(format!(
                    "crate {name:?}: it would go into a crate, not a folder"
                ));
                continue;
            }
            let id = self.free_id("crate", &item.id)?;
            self.tx.execute(
                "INSERT INTO crate (id, parent_id, name, kind, sort, created_at)
                 VALUES (?1, ?2, ?3, ?4, coalesce(nullif(?5, ''), ?1), ?6)",
                params![id, parent, name, item.kind, item.sort, self.now],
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
            let sc = &track.soundcloud;
            // SQLite integers are signed.
            let numbers = [Some(track.sc_track_id), sc.user_id, sc.duration_ms];
            if numbers.into_iter().flatten().any(|n| n > i64::MAX as u64) {
                self.skip(format!(
                    "track {}: a number is too large",
                    track.sc_track_id
                ));
                continue;
            }
            let id = track_id_for_soundcloud(track.sc_track_id);
            let name = format!(
                "track {} ({})",
                track.sc_track_id,
                track.soundcloud.title.as_deref().unwrap_or("untitled")
            );
            // Whether SoundCloud still has it, and whether that's all that is known (a stub).
            let stored: Option<(bool, bool)> = self
                .tx
                .query_row(
                    "SELECT sc_available, sc_title IS NULL AND sc_permalink_url IS NULL
                     FROM track WHERE id = ?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let mut changes = 0;
            let fills_stub = matches!(stored, Some((_, true)))
                && (sc.title.is_some() || sc.permalink_url.is_some());
            if stored.is_none() || fills_stub {
                // Written in full even when SoundCloud no longer had it, so what was
                // stored comes back as it was.
                let full = ScTrackData {
                    sc_track_id: track.sc_track_id,
                    available: true,
                    ..sc.clone()
                };
                repo::upsert_sc_track(self.tx, &full, self.now, track.in_library)?;
                let available = stored.map_or(sc.available, |(available, _)| available);
                self.tx.execute(
                    "UPDATE track SET sc_available = ?1 WHERE id = ?2",
                    params![available, id],
                )?;
                changes += 1;
            }
            if stored.is_none() {
                if track.created_at > 0 {
                    self.tx.execute(
                        "UPDATE track SET created_at = ?1 WHERE id = ?2",
                        params![track.created_at, id],
                    )?;
                }
                self.summary.tracks_created += 1;
            } else if track.in_library {
                changes += self.tx.execute(
                    "UPDATE track SET in_library = 1, updated_at = ?1 WHERE id = ?2 AND in_library = 0",
                    params![self.now, id],
                )?;
            }
            changes += self.fields(track, &id, &name)?;

            if let Some(like) = track.like.as_ref().filter(|_| !self.other_account) {
                let added = self.tx.execute(
                    "INSERT INTO sc_like (track_id, liked_at, unliked_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (track_id) DO NOTHING",
                    params![id, like.liked_at, like.unliked_at],
                )?;
                self.summary.likes_set += added;
                changes += added;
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
                let known = "SELECT 1 FROM play_history WHERE track_id = ?1 AND started_at = ?2";
                if !self.exists(known, params![id, play.started_at])? {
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
            if stored.is_some() && changes > 0 {
                self.summary.tracks_updated += 1;
            }
        }
        Ok(())
    }

    /// Sets the user's fields the export has a value for. Returns how many changed.
    fn fields(&mut self, track: &ExportTrack, id: &str, name: &str) -> Result<usize> {
        let t = track.clone();
        let fields = [
            t.title_override.map(|v| TrackField::TitleOverride(Some(v))),
            t.artist_override
                .map(|v| TrackField::ArtistOverride(Some(v))),
            t.bpm.map(|v| TrackField::Bpm(Some(v))),
            t.key.map(|v| TrackField::Key(Some(v))),
            t.energy.map(|v| TrackField::Energy(Some(v))),
            t.rating.map(|v| TrackField::Rating(Some(v))),
            t.color.map(|v| TrackField::Color(Some(v.to_lowercase()))),
            t.comment.map(|v| TrackField::Comment(Some(v))),
        ];

        let mut changed = 0;
        for field in fields.into_iter().flatten() {
            if let Err(e) = field.validate() {
                self.skip(format!("{name}: {e}"));
                continue;
            }
            let (column, value) = repo::column_and_value(&field);
            changed += self.set_column(id, column, value)?;
        }
        if let Err(e) = check_text(&track.remixer, "remixer", MAX_NAME_CHARS) {
            self.skip(format!("{name}: {e}"));
        } else if let Some(remixer) = &track.remixer {
            changed += self.set_column(id, "remixer", Value::Text(remixer.clone()))?;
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
        let has = "SELECT 1 FROM track_tag WHERE track_id = ?1 AND tag_id = ?2";
        if self.exists(has, [track_id, tag_id])? {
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

    /// Adds the tracks of the exported crates that the local crates lack: after the local
    /// ones, in the export's order.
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
            let local = repo::crate_positions(self.tx, crate_id)?;
            let mut present: HashSet<String> = local.iter().map(|(t, _)| t.clone()).collect();
            let mut new: Vec<(String, &ExportCrateTrack)> = Vec::new();
            for entry in &item.tracks {
                let track_id = track_id_for_soundcloud(entry.sc_track_id);
                let stored = "SELECT 1 FROM track WHERE id = ?1 AND deleted_at IS NULL";
                if !self.exists(stored, [&track_id])? {
                    self.skip(format!(
                        "crate {:?}: track {} is not in the export",
                        item.name, entry.sc_track_id
                    ));
                } else if present.insert(track_id.clone()) {
                    new.push((track_id, entry));
                }
            }
            // An empty crate takes the export's positions as they are, if they're usable.
            let ascending = new.is_sorted_by(|(_, a), (_, b)| a.position < b.position);
            let valid =
                |(_, e): &(_, &ExportCrateTrack)| key_between(Some(&e.position), None).is_ok();
            let positions = if local.is_empty() && ascending && new.iter().all(valid) {
                new.iter().map(|(_, e)| e.position.clone()).collect()
            } else {
                let last = local.last().map(|(_, position)| position.as_str());
                n_keys_between(last, None, new.len())?
            };
            for ((track_id, entry), position) in new.iter().zip(positions) {
                self.summary.crate_tracks_added += self.tx.execute(
                    "INSERT INTO crate_track (crate_id, track_id, position, added_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![crate_id, track_id, position, entry.added_at.max(0)],
                )?;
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
            if repo::get_setting::<serde_json::Value>(self.tx, &key)?.is_none() {
                repo::set_setting(self.tx, &key, value)?;
                self.summary.settings_set += 1;
            } else if name == keys::SOUNDCLOUD_ACCOUNT.name && self.other_account {
                self.skip(
                    "setting \"soundcloud_account\": this library belongs to another SoundCloud account, kept"
                        .into(),
                );
            }
        }
        Ok(())
    }
}

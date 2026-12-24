//! Importing a SoundCloud account into the library (PLAN.md Phase 2, importers and
//! incremental re-sync): the like history and the own and liked playlists with their
//! tracks.
//!
//! Two steps, so the library is never locked while waiting for SoundCloud:
//! 1. Fetch through a [`SoundCloudSource`] (async): [`fetch_account`] gets everything, or
//!    only what's new since the last import (a few requests).
//! 2. [`Library::import`] compares with what's stored and saves only the differences,
//!    so an import that finds nothing new writes nothing (not even to the change log).
//!
//! [`sync_account`] does both, for the account and then for its feed.
//!
//! Likes that are gone are marked unliked and mirrors of playlists that are gone are
//! removed. The user's own data is never touched.

use std::borrow::BorrowMut;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use scdj_soundcloud::{
    OriginalDownload, Playability, ScPlaylist, ScPlaylistLike, ScTrack, ScTrackLike, ScUser,
    SoundCloudSource,
};
use serde::Serialize;
use tracing::{info, warn};

use crate::command::Command;
use crate::error::{Error, Result};
use crate::feed::{FeedMode, FeedSummary, fetch_feed};
use crate::hlc::wall_clock_ms;
use crate::library::Library;
use crate::model::{LinkedAccount, ScLikeData, ScPlaylistData, ScTrackData, TrackScope};
use crate::repo;
use crate::settings::keys;

/// How many of the newest likes a quick [`fetch_account`] looks at before falling back to the
/// whole history (one page).
const QUICK_LIKES: usize = 200;

/// How far a fetch got.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "step", rename_all = "camelCase")]
pub enum ImportProgress {
    Likes,
    Playlists,
    /// Loading the tracks of playlist `done + 1` of `total`.
    #[serde(rename_all = "camelCase")]
    PlaylistTracks {
        done: usize,
        total: usize,
        title: String,
    },
    /// Fetching what's new for the feed.
    Feed,
    Saving,
}

impl std::fmt::Display for ImportProgress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Likes => write!(f, "Fetching likes…"),
            Self::Playlists => write!(f, "Fetching playlists…"),
            Self::PlaylistTracks { done, total, title } => {
                write!(f, "Loading playlist {} of {total}: {title}", done + 1)
            }
            Self::Feed => write!(f, "Fetching the feed…"),
            Self::Saving => write!(f, "Saving into the library…"),
        }
    }
}

/// What a fetch got from SoundCloud.
#[derive(Debug, Clone)]
pub struct AccountSnapshot {
    pub account: ScUser,
    /// Newest first.
    pub likes: Vec<ScTrackLike>,
    /// `likes` is the whole like history (so likes missing from it were unliked), not
    /// only the newest ones.
    pub likes_complete: bool,
    /// All of them (the lists are always complete).
    pub own_playlists: Vec<ScPlaylist>,
    pub liked_playlists: Vec<ScPlaylistLike>,
    /// Playlists whose tracks weren't loaded because they haven't changed since the last
    /// import; their stored track lists are kept.
    pub unchanged_playlists: HashSet<u64>,
}

/// What the library already has, for a quick [`fetch_account`].
#[derive(Debug, Clone, Default)]
pub struct SyncState {
    /// Liked tracks: SoundCloud id → when liked.
    pub likes: HashMap<u64, Option<String>>,
    /// Playlist mirrors: SoundCloud id → SoundCloud's `last_modified`.
    pub playlists: HashMap<u64, Option<String>>,
}

/// What an import changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub account: String,
    /// Liked tracks after the import, and how that changed.
    pub likes: u64,
    pub new_likes: u64,
    pub unliked: u64,
    /// Playlist mirrors after the import, and how that changed.
    pub playlists: u64,
    pub new_playlists: u64,
    pub updated_playlists: u64,
    pub removed_playlists: u64,
    /// Tracks in the library after the import, and how many are new or had new data.
    pub tracks: u64,
    pub new_tracks: u64,
    pub updated_tracks: u64,
    /// Tracks that came into the feed, and those in it not seen yet.
    pub new_in_feed: u64,
    pub feed_unseen: u64,
}

impl ImportSummary {
    /// Adds what the feed import (run after this one) changed.
    fn add_feed(&mut self, feed: &FeedSummary) {
        self.new_in_feed += feed.new_items;
        self.feed_unseen = feed.unseen;
        self.new_tracks += feed.added_to_library;
        self.tracks = feed.tracks;
    }

    /// The import changed something in the library.
    pub fn changed(&self) -> bool {
        !self.changes().is_empty()
    }

    /// What changed, e.g. "2 new likes, 1 playlist changed"; empty if nothing did.
    pub fn changes(&self) -> String {
        let counts = [
            (self.new_likes, "new like", "new likes"),
            (self.unliked, "unliked track", "unliked tracks"),
            (self.new_playlists, "new playlist", "new playlists"),
            (
                self.updated_playlists,
                "playlist changed",
                "playlists changed",
            ),
            (
                self.removed_playlists,
                "playlist removed",
                "playlists removed",
            ),
            (self.new_in_feed, "new in the feed", "new in the feed"),
            (self.new_tracks, "new track", "new tracks"),
            (self.updated_tracks, "track updated", "tracks updated"),
        ];
        counts
            .iter()
            .filter(|(n, ..)| *n > 0)
            .map(|(n, one, many)| format!("{n} {}", if *n == 1 { one } else { many }))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// One step with the library locked. `L` is a [`Library`] or a `&mut` to one.
fn locked<L: BorrowMut<Library>, T>(library: &Mutex<L>, step: impl FnOnce(&mut Library) -> T) -> T {
    let mut library = library.lock().unwrap_or_else(PoisonError::into_inner);
    step((*library).borrow_mut())
}

/// Imports `account`'s likes and playlists (`quick`: only what changed since the last
/// import) and then what's new for the feed: from its own feed if `signed_in` as it, else
/// from the accounts it follows. A feed that fails is only logged; the import is kept.
///
/// The library is locked only to read or save, never while waiting for SoundCloud.
pub async fn sync_account<L: BorrowMut<Library> + Send>(
    source: &dyn SoundCloudSource,
    library: &Mutex<L>,
    account: &ScUser,
    quick: bool,
    signed_in: bool,
    progress: &(dyn Fn(ImportProgress) + Send + Sync),
) -> Result<ImportSummary> {
    let known = quick
        .then(|| locked(library, |l| l.sync_state()))
        .transpose()?;
    let snapshot = fetch_account(source, account.clone(), known.as_ref(), progress).await?;
    progress(ImportProgress::Saving);
    let mut summary = locked(library, |l| l.import(&snapshot))?;

    let feed = async {
        let mode = if signed_in {
            FeedMode::SignedIn
        } else {
            FeedMode::Profile
        };
        let known = locked(library, |l| l.feed_state())?;
        let now = wall_clock_ms() as i64;
        let snapshot = fetch_feed(source, account, mode, &known, now, progress).await?;
        progress(ImportProgress::Saving);
        locked(library, |l| l.import_feed(&snapshot))
    };
    match feed.await {
        Ok(feed) => summary.add_feed(&feed),
        Err(e) => warn!(error = %e, "could not update the feed"),
    }
    Ok(summary)
}

/// Downloads `account`'s likes and playlists.
///
/// Without `known`: the whole like history and every playlist's tracks (thorough, but
/// many requests for big accounts). With it, only what changed since the import that left
/// the library there: the newest likes (the whole history only if the like count shows
/// something was unliked or there are many new ones), the playlist lists, and the tracks
/// of playlists that are new or changed.
pub async fn fetch_account(
    source: &dyn SoundCloudSource,
    account: ScUser,
    known: Option<&SyncState>,
    progress: &(dyn Fn(ImportProgress) + Send + Sync),
) -> Result<AccountSnapshot> {
    progress(ImportProgress::Likes);
    let (likes, likes_complete) = match known {
        None => (source.track_likes(account.id, None).await?, true),
        Some(known) => {
            let newest = source.track_likes(account.id, Some(QUICK_LIKES)).await?;
            if newest.len() < QUICK_LIKES {
                // That's all of them.
                (newest, true)
            } else if newest_are_enough(&newest, known, account.likes_count) {
                (newest, false)
            } else {
                (source.track_likes(account.id, None).await?, true)
            }
        }
    };

    progress(ImportProgress::Playlists);
    let mut own_playlists = source.user_playlists(account.id).await?;
    let mut liked_playlists = source.playlist_likes(account.id).await?;

    let mut unchanged_playlists = HashSet::new();
    let to_load: Vec<&mut ScPlaylist> = own_playlists
        .iter_mut()
        .chain(liked_playlists.iter_mut().map(|l| &mut l.playlist))
        .filter(|p| {
            let unchanged = known.is_some_and(|k| {
                k.playlists
                    .get(&p.id)
                    .is_some_and(|modified| modified.is_some() && *modified == p.last_modified)
            });
            if unchanged {
                unchanged_playlists.insert(p.id);
            }
            !unchanged
        })
        .collect();
    let total = to_load.len();
    for (done, playlist) in to_load.into_iter().enumerate() {
        progress(ImportProgress::PlaylistTracks {
            done,
            total,
            title: playlist.title.clone(),
        });
        playlist.tracks = source.playlist_tracks(playlist).await?;
    }
    for playlist in own_playlists
        .iter_mut()
        .chain(liked_playlists.iter_mut().map(|l| &mut l.playlist))
        .filter(|p| unchanged_playlists.contains(&p.id))
    {
        // Listed tracks may be stubs or incomplete; the stored list is used instead.
        playlist.tracks.clear();
    }
    info!(
        likes = likes.len(),
        likes_complete,
        playlists = own_playlists.len() + liked_playlists.len(),
        loaded = total,
        "fetched the SoundCloud account"
    );
    Ok(AccountSnapshot {
        account,
        likes,
        likes_complete,
        own_playlists,
        liked_playlists,
        unchanged_playlists,
    })
}

/// Whether the newest likes cover everything new: they reach back to a like the library
/// already has, and the account's like count matches (otherwise something older was
/// unliked, which only the whole history shows).
fn newest_are_enough(newest: &[ScTrackLike], known: &SyncState, likes_count: Option<u64>) -> bool {
    let Some(oldest) = newest.last() else {
        return false;
    };
    let reaches_known = known.likes.get(&oldest.track.id) == Some(&oldest.liked_at);
    let new = newest
        .iter()
        .filter(|l| !known.likes.contains_key(&l.track.id))
        .count();
    let expected = (known.likes.len() + new) as u64;
    reaches_known && likes_count == Some(expected)
}

impl Library {
    /// The SoundCloud account this library belongs to, if one was imported.
    pub fn linked_account(&self) -> Result<Option<LinkedAccount>> {
        self.setting(&keys::SOUNDCLOUD_ACCOUNT)
    }

    /// Puts tracks found on SoundCloud (search, a pasted link, the feed) into the
    /// library: new ones are stored, stored ones not in the library yet are added.
    pub fn add_sc_tracks_to_library(&mut self, tracks: &[ScTrack]) -> Result<()> {
        let tracks: Vec<ScTrackData> = tracks
            .iter()
            .filter(|t| !t.stub)
            .map(sc_track_data)
            .collect();
        let ids: Vec<u64> = tracks.iter().map(|t| t.sc_track_id).collect();
        let stored = repo::sc_track_data(self.conn(), &ids)?;
        let mut seen = HashSet::new();
        let new: Vec<ScTrackData> = tracks
            .into_iter()
            .filter(|t| !stored.contains_key(&t.sc_track_id) && seen.insert(t.sc_track_id))
            .collect();
        if !new.is_empty() {
            self.execute(Command::UpsertScTracks { tracks: new })?;
        }
        self.add_to_library(&ids)?;
        Ok(())
    }

    /// What the library has, for a quick [`fetch_account`].
    pub fn sync_state(&self) -> Result<SyncState> {
        Ok(SyncState {
            likes: repo::liked_map(self.conn())?,
            playlists: repo::sc_playlist_data(self.conn())?
                .into_iter()
                .map(|(id, p)| (id, p.last_modified))
                .collect(),
        })
    }

    /// Saves what changed: new and updated tracks, likes and unlikes, and playlist
    /// mirrors. The first import links the library to the account; other accounts are
    /// refused after that.
    pub fn import(&mut self, snapshot: &AccountSnapshot) -> Result<ImportSummary> {
        let account = &snapshot.account;
        match self.linked_account()? {
            Some(linked) if linked.sc_user_id != account.id => {
                return Err(Error::OtherAccount {
                    linked: linked.username,
                    attempted: account.username.clone(),
                });
            }
            Some(_) => {}
            None => self.set_setting(
                &keys::SOUNDCLOUD_ACCOUNT,
                Some(&LinkedAccount {
                    sc_user_id: account.id,
                    username: account.username.clone(),
                    permalink_url: account.permalink_url.clone(),
                }),
            )?,
        }
        let mut summary = ImportSummary {
            account: account.username.clone(),
            ..ImportSummary::default()
        };

        (summary.new_tracks, summary.updated_tracks) =
            self.save_sc_tracks(tracks_to_save(snapshot), false)?;

        // Likes: new or re-dated ones, and (with the whole history) the unlikes.
        let liked = repo::liked_map(self.conn())?;
        let mut seen = HashSet::new();
        let likes: Vec<ScLikeData> = snapshot
            .likes
            .iter()
            .filter(|l| seen.insert(l.track.id))
            .filter(|l| liked.get(&l.track.id) != Some(&l.liked_at))
            .map(|l| ScLikeData {
                sc_track_id: l.track.id,
                liked_at: l.liked_at.clone(),
            })
            .collect();
        summary.new_likes = likes
            .iter()
            .filter(|l| !liked.contains_key(&l.sc_track_id))
            .count() as u64;
        let unliked: Vec<u64> = if snapshot.likes_complete {
            let mut gone: Vec<u64> = liked
                .keys()
                .filter(|id| !seen.contains(id))
                .copied()
                .collect();
            gone.sort_unstable();
            gone
        } else {
            Vec::new()
        };
        summary.unliked = unliked.len() as u64;
        if !likes.is_empty() || !unliked.is_empty() {
            self.execute(Command::SetScLikes {
                likes,
                unliked,
                complete: false,
            })?;
        }

        // Playlists: new or changed mirrors, and removed ones.
        let stored = repo::sc_playlist_data(self.conn())?;
        let mut playlists = playlists_to_save(snapshot);
        for playlist in &mut playlists {
            if snapshot
                .unchanged_playlists
                .contains(&playlist.sc_playlist_id)
                && let Some(old) = stored.get(&playlist.sc_playlist_id)
            {
                playlist.sc_track_ids = old.sc_track_ids.clone();
            }
        }
        summary.playlists = playlists.len() as u64;
        let listed: HashSet<u64> = playlists.iter().map(|p| p.sc_playlist_id).collect();
        let changed: Vec<ScPlaylistData> = playlists
            .into_iter()
            .filter(|p| match stored.get(&p.sc_playlist_id) {
                None => {
                    summary.new_playlists += 1;
                    true
                }
                Some(old) => {
                    let differs = old != p;
                    summary.updated_playlists += differs as u64;
                    differs
                }
            })
            .collect();
        let mut removed: Vec<u64> = stored
            .keys()
            .filter(|id| !listed.contains(id))
            .copied()
            .collect();
        removed.sort_unstable();
        summary.removed_playlists = removed.len() as u64;
        if !changed.is_empty() || !removed.is_empty() {
            self.execute(Command::SetScPlaylists {
                playlists: changed,
                removed,
                complete: false,
            })?;
        }

        summary.likes = self.like_count()?;
        summary.tracks = self.track_count(None, TrackScope::All, &Default::default())?;
        Ok(summary)
    }
}

impl Library {
    /// Saves the tracks that are new or whose SoundCloud data changed; new ones go into
    /// the library unless they're only `for_feed`. Returns how many are new and how many
    /// were updated.
    pub(crate) fn save_sc_tracks(
        &mut self,
        tracks: Vec<ScTrackData>,
        for_feed: bool,
    ) -> Result<(u64, u64)> {
        let ids: Vec<u64> = tracks.iter().map(|t| t.sc_track_id).collect();
        let stored = repo::sc_track_data(self.conn(), &ids)?;
        let (mut new, mut updated) = (0, 0);
        let changed: Vec<ScTrackData> = tracks
            .into_iter()
            .filter(|t| match stored.get(&t.sc_track_id) {
                None => {
                    new += 1;
                    true
                }
                // A stub only says "unavailable"; the stored data stays as it was.
                Some(old) if !t.available => old.available,
                Some(old) => {
                    let differs = old != t;
                    updated += differs as u64;
                    differs
                }
            })
            .collect();
        if !changed.is_empty() {
            self.execute(if for_feed {
                Command::UpsertFeedTracks { tracks: changed }
            } else {
                Command::UpsertScTracks { tracks: changed }
            })?;
        }
        Ok((new, updated))
    }
}

/// Every track of the snapshot once, in the order to add them: playlist-only tracks
/// first, then likes from oldest to newest, so the newest like is the newest track.
fn tracks_to_save(snapshot: &AccountSnapshot) -> Vec<ScTrackData> {
    let playlist_tracks: Vec<&ScTrack> = snapshot
        .own_playlists
        .iter()
        .chain(snapshot.liked_playlists.iter().map(|l| &l.playlist))
        .flat_map(|p| p.tracks.iter())
        .collect();
    let liked_tracks: Vec<&ScTrack> = snapshot.likes.iter().rev().map(|l| &l.track).collect();

    // The fullest copy of each track (a playlist may only have a stub).
    let mut best: HashMap<u64, &ScTrack> = HashMap::new();
    for &track in playlist_tracks.iter().chain(&liked_tracks) {
        let entry = best.entry(track.id).or_insert(track);
        if entry.stub && !track.stub {
            *entry = track;
        }
    }
    let liked: HashSet<u64> = liked_tracks.iter().map(|t| t.id).collect();
    let mut added = HashSet::new();
    playlist_tracks
        .iter()
        .filter(|t| !liked.contains(&t.id))
        .chain(&liked_tracks)
        .filter(|t| added.insert(t.id))
        .map(|t| sc_track_data(best[&t.id]))
        .collect()
}

fn playlists_to_save(snapshot: &AccountSnapshot) -> Vec<ScPlaylistData> {
    let own = snapshot
        .own_playlists
        .iter()
        .enumerate()
        .map(|(i, p)| playlist_data(p, true, None, i));
    let liked = snapshot
        .liked_playlists
        .iter()
        .enumerate()
        .map(|(i, l)| playlist_data(&l.playlist, false, l.liked_at.clone(), i));
    let mut playlists: Vec<ScPlaylistData> = Vec::new();
    for playlist in own.chain(liked) {
        // Liking your own playlist lists it twice; keep one mirror.
        match playlists
            .iter_mut()
            .find(|p| p.sc_playlist_id == playlist.sc_playlist_id)
        {
            Some(existing) => {
                existing.is_liked |= playlist.is_liked;
                existing.liked_at = existing.liked_at.take().or(playlist.liked_at);
            }
            None => playlists.push(playlist),
        }
    }
    playlists
}

fn playlist_data(
    playlist: &ScPlaylist,
    is_own: bool,
    liked_at: Option<String>,
    sort: usize,
) -> ScPlaylistData {
    ScPlaylistData {
        sc_playlist_id: playlist.id,
        title: playlist.title.clone(),
        owner: playlist.owner.as_ref().map(|u| u.username.clone()),
        artwork_url: playlist.artwork_url.clone(),
        permalink_url: playlist.permalink_url.clone(),
        set_type: playlist.set_type.clone(),
        secret_token: playlist.secret_token().map(str::to_string),
        is_private: playlist.public == Some(false),
        is_own,
        is_liked: !is_own,
        liked_at,
        track_count: playlist.track_count,
        last_modified: playlist.last_modified.clone(),
        sort: sort as i64,
        sc_track_ids: playlist.tracks.iter().map(|t| t.id).collect(),
    }
}

/// The library's copy of SoundCloud's data for a track.
pub fn sc_track_data(track: &ScTrack) -> ScTrackData {
    if track.stub {
        return ScTrackData {
            sc_track_id: track.id,
            available: false,
            ..ScTrackData::default()
        };
    }
    let uploader = track.uploader.as_ref();
    ScTrackData {
        sc_track_id: track.id,
        available: true,
        permalink_url: track.permalink_url.clone(),
        user_id: uploader.map(|u| u.id),
        user_name: uploader.map(|u| u.username.clone()),
        title: Some(track.title.clone()),
        artist: Some(track.artist.clone()).filter(|a| !a.is_empty()),
        artwork_url: track
            .artwork_url
            .clone()
            .or_else(|| uploader.and_then(|u| u.avatar_url.clone())),
        waveform_url: track.waveform_url.clone(),
        genre: track.genre.clone(),
        tag_list: track.tag_list.clone(),
        bpm: None,
        label_name: track.label_name.clone(),
        release_year: track
            .release_date
            .as_deref()
            .and_then(|d| d.get(..4))
            .and_then(|y| y.parse().ok()),
        duration_ms: Some(track.duration_ms).filter(|&d| d > 0),
        policy: None,
        streamable: None,
        downloadable: Some(track.download == OriginalDownload::Available),
        purchase_url: track.purchase_url.clone(),
        purchase_title: track.purchase_title.clone(),
        playability: Some(playability_name(track.playability).to_string()),
    }
}

fn playability_name(playability: Playability) -> &'static str {
    match playability {
        Playability::Full => "full",
        Playability::Preview => "preview",
        Playability::Blocked => "blocked",
        Playability::Drm => "drm",
        Playability::Unknown => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn like(id: u64, at: &str) -> ScTrackLike {
        let raw: scdj_soundcloud::models::Track =
            serde_json::from_value(serde_json::json!({ "id": id, "title": "t" })).unwrap();
        ScTrackLike {
            liked_at: Some(at.into()),
            track: raw.into(),
        }
    }

    fn known(likes: &[(u64, &str)]) -> SyncState {
        SyncState {
            likes: likes
                .iter()
                .map(|(id, at)| (*id, Some(at.to_string())))
                .collect(),
            playlists: HashMap::new(),
        }
    }

    #[test]
    fn the_newest_likes_are_enough_when_they_reach_known_ones_and_the_count_fits() {
        let known = known(&[(1, "a"), (2, "b")]);
        let newest = [like(3, "c"), like(2, "b")];
        assert!(newest_are_enough(&newest, &known, Some(3)));
        // Something older was unliked: the count is lower than expected.
        assert!(!newest_are_enough(&newest, &known, Some(2)));
        // Count unknown: be thorough.
        assert!(!newest_are_enough(&newest, &known, None));
        // Many new likes: the page doesn't reach a known one.
        assert!(!newest_are_enough(
            &[like(5, "e"), like(4, "d")],
            &known,
            Some(4)
        ));
        // Re-liked (new date): not the same like.
        assert!(!newest_are_enough(
            &[like(3, "c"), like(2, "z")],
            &known,
            Some(3)
        ));
    }

    #[test]
    fn describes_what_changed() {
        let summary = ImportSummary {
            new_likes: 2,
            updated_playlists: 1,
            ..ImportSummary::default()
        };
        assert_eq!(summary.changes(), "2 new likes, 1 playlist changed");
        assert_eq!(ImportSummary::default().changes(), "");
    }
}

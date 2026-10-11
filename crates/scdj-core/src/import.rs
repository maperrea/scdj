//! Importing a SoundCloud account into the library (PLAN.md Phase 2, importers): the
//! whole like history and the own and liked playlists with their tracks.
//!
//! Two steps, so the library is never locked while waiting for SoundCloud:
//! 1. [`fetch_account`] downloads everything through a [`SoundCloudSource`] (async).
//! 2. [`Library::import`] saves it in a few commands (one transaction each).
//!
//! Imports are complete snapshots: likes that are gone are marked unliked, and mirrors
//! of playlists that are gone are removed. The user's own data is never touched.

use std::collections::{HashMap, HashSet};

use scdj_soundcloud::{
    OriginalDownload, Playability, ScPlaylist, ScPlaylistLike, ScTrack, ScTrackLike, ScUser,
    SoundCloudSource,
};
use serde::Serialize;
use tracing::info;

use crate::command::Command;
use crate::error::{Error, Result};
use crate::library::Library;
use crate::model::{LinkedAccount, ScLikeData, ScPlaylistData, ScTrackData};
use crate::settings::keys;

/// How far [`fetch_account`] got.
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
    Saving,
}

/// Everything an import saves, as fetched from SoundCloud.
#[derive(Debug, Clone)]
pub struct AccountSnapshot {
    pub account: ScUser,
    /// Newest first.
    pub likes: Vec<ScTrackLike>,
    /// With all their tracks loaded.
    pub own_playlists: Vec<ScPlaylist>,
    /// With all their tracks loaded.
    pub liked_playlists: Vec<ScPlaylistLike>,
}

/// What an import changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub account: String,
    pub likes: u64,
    pub new_likes: u64,
    pub unliked: u64,
    pub playlists: u64,
    /// Tracks in the library after the import, and how many of them are new.
    pub tracks: u64,
    pub new_tracks: u64,
}

/// Downloads `account`'s likes and playlists (with every playlist's tracks).
pub async fn fetch_account(
    source: &dyn SoundCloudSource,
    account: ScUser,
    progress: &(dyn Fn(ImportProgress) + Send + Sync),
) -> Result<AccountSnapshot> {
    progress(ImportProgress::Likes);
    let likes = source.track_likes(account.id, None).await?;
    progress(ImportProgress::Playlists);
    let mut own_playlists = source.user_playlists(account.id).await?;
    let mut liked_playlists = source.playlist_likes(account.id).await?;

    let total = own_playlists.len() + liked_playlists.len();
    let all = own_playlists
        .iter_mut()
        .chain(liked_playlists.iter_mut().map(|l| &mut l.playlist));
    for (done, playlist) in all.enumerate() {
        progress(ImportProgress::PlaylistTracks {
            done,
            total,
            title: playlist.title.clone(),
        });
        playlist.tracks = source.playlist_tracks(playlist).await?;
    }
    info!(
        likes = likes.len(),
        playlists = total,
        "fetched the SoundCloud account"
    );
    Ok(AccountSnapshot {
        account,
        likes,
        own_playlists,
        liked_playlists,
    })
}

impl Library {
    /// The SoundCloud account this library belongs to, if one was imported.
    pub fn linked_account(&self) -> Result<Option<LinkedAccount>> {
        self.setting(&keys::SOUNDCLOUD_ACCOUNT)
    }

    /// Saves a fetched account: its tracks, likes, and playlist mirrors. The first import
    /// links the library to the account; other accounts are refused after that.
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
        let tracks_before = self.track_count(None)?;
        let likes_before = self.like_count()?;

        let tracks = tracks_to_save(snapshot);
        if !tracks.is_empty() {
            self.execute(Command::UpsertScTracks { tracks })?;
        }
        let likes: Vec<ScLikeData> = snapshot
            .likes
            .iter()
            .map(|like| ScLikeData {
                sc_track_id: like.track.id,
                liked_at: like.liked_at.clone(),
            })
            .collect();
        let likes_outcome = self.execute(Command::SetScLikes {
            likes,
            complete: true,
        })?;
        let playlists = playlists_to_save(snapshot);
        let playlist_count = playlists.len() as u64;
        self.execute(Command::SetScPlaylists {
            playlists,
            complete: true,
        })?;

        let tracks_after = self.track_count(None)?;
        let likes_after = self.like_count()?;
        // `SetScLikes` touched every like plus the newly unliked ones.
        let unliked = (likes_outcome.ids.len() - snapshot.likes.len()) as u64;
        Ok(ImportSummary {
            account: account.username.clone(),
            likes: likes_after,
            new_likes: (likes_after + unliked).saturating_sub(likes_before),
            unliked,
            playlists: playlist_count,
            tracks: tracks_after,
            new_tracks: tracks_after.saturating_sub(tracks_before),
        })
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

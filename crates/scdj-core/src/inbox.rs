//! The inbox (PLAN.md Phase 2): new tracks from the accounts the user follows, each with
//! a "seen" state.
//!
//! Where they come from depends on how the library's account is connected:
//! - **Signed in** ([`InboxMode::Feed`]): the feed, i.e. what the followed accounts
//!   posted and reposted, back to the newest item already in the inbox.
//! - **Profile mode** ([`InboxMode::Followings`]): the newest uploads of the followed
//!   accounts, a few accounts per sync in rotation, so polling stays slow.
//!
//! Like the importer it works in two steps, so the library isn't locked while waiting for
//! SoundCloud: [`fetch_inbox`] (async), then [`Library::import_inbox`], which writes only
//! what's new.

use std::collections::HashSet;

use scdj_soundcloud::{ScFeedEntry, ScPlaylist, ScTrack, ScUser, SoundCloudSource};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::command::Command;
use crate::error::Result;
use crate::import::{ImportProgress, sc_track_data};
use crate::library::Library;
use crate::model::{FeedItemData, FeedSource, InboxEntry, Track};
use crate::repo;
use crate::settings::keys;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Items older than this never come into the inbox (it fills with the last 90 days the
/// first time).
pub const MAX_AGE_DAYS: i64 = 90;
/// Feed items read at most per fetch: on the first one, and when catching up.
const FIRST_FEED_ITEMS: usize = 200;
const MAX_FEED_ITEMS: usize = 500;
/// Playlists in the feed with more tracks than this are left out: releases (singles,
/// EPs, albums) are short; long ones are mostly collections of older tracks.
const MAX_PLAYLIST_TRACKS: u64 = 30;
/// Profile mode: followed accounts checked per fetch, and uploads looked at per account.
pub const ACCOUNTS_PER_FETCH: usize = 10;
const UPLOADS_PER_ACCOUNT: usize = 10;
/// Profile mode: how often the list of followed accounts is loaded again (at most).
const FOLLOWINGS_MAX_AGE_MS: i64 = 6 * 60 * 60 * 1000;

/// Where the inbox's tracks come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboxMode {
    /// The signed-in account's feed (needs a session for the library's account).
    Feed,
    /// Uploads of the accounts the library's account follows (public data only).
    Followings,
}

impl InboxMode {
    /// The feed if signed in as the library's account, else profile mode.
    pub fn for_account(signed_in_as_account: bool) -> Self {
        if signed_in_as_account {
            Self::Feed
        } else {
            Self::Followings
        }
    }
}

/// Profile mode's place in the rotation through the followed accounts (a device
/// setting: polling belongs to the machine that does it).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowingsPoll {
    /// The followed accounts (SoundCloud user ids), as last loaded.
    pub followings: Vec<u64>,
    /// When they were loaded (Unix ms).
    pub listed_at: i64,
    /// The next account to check.
    pub next: usize,
}

/// What the library knows, for [`fetch_inbox`].
#[derive(Debug, Clone, Default)]
pub struct InboxState {
    /// When the newest inbox item was posted (SoundCloud's time).
    pub newest: Option<String>,
    pub poll: FollowingsPoll,
}

/// A track for the inbox.
#[derive(Debug, Clone)]
pub struct InboxItem {
    pub track: ScTrack,
    pub source: FeedSource,
    /// When it was posted or reposted (ISO 8601).
    pub posted_at: Option<String>,
    /// Who posted or reposted it.
    pub by: Option<String>,
}

/// What [`fetch_inbox`] got.
#[derive(Debug, Clone, Default)]
pub struct InboxSnapshot {
    /// Newest first.
    pub items: Vec<InboxItem>,
    /// Profile mode: the rotation's new place, to save.
    pub poll: Option<FollowingsPoll>,
}

/// What [`Library::import_inbox`] changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxSummary {
    /// Tracks that came into the inbox.
    pub new_items: u64,
    /// Tracks in the inbox not seen yet, after the import.
    pub unseen: u64,
    /// Tracks new to the library, and tracks with new SoundCloud data.
    pub new_tracks: u64,
    pub updated_tracks: u64,
}

/// Fetches what's new for `account`'s inbox (`now`: Unix ms).
pub async fn fetch_inbox(
    source: &dyn SoundCloudSource,
    account: &ScUser,
    mode: InboxMode,
    known: &InboxState,
    now: i64,
    progress: &(dyn Fn(ImportProgress) + Send + Sync),
) -> Result<InboxSnapshot> {
    progress(ImportProgress::Inbox);
    let oldest = iso_utc(now - MAX_AGE_DAYS * DAY_MS);
    let snapshot = match mode {
        InboxMode::Feed => fetch_feed(source, known, &oldest).await?,
        InboxMode::Followings => fetch_uploads(source, account, known, &oldest, now).await?,
    };
    info!(
        ?mode,
        items = snapshot.items.len(),
        "fetched the inbox from SoundCloud"
    );
    Ok(snapshot)
}

/// The feed back to the newest item already in the inbox (at most [`MAX_AGE_DAYS`]).
async fn fetch_feed(
    source: &dyn SoundCloudSource,
    known: &InboxState,
    oldest: &str,
) -> Result<InboxSnapshot> {
    let (since, max) = match &known.newest {
        Some(newest) if newest.as_str() > oldest => (newest.as_str(), MAX_FEED_ITEMS),
        Some(_) => (oldest, MAX_FEED_ITEMS),
        None => (oldest, FIRST_FEED_ITEMS),
    };
    let mut items = Vec::new();
    for item in source.feed(Some(since), max).await? {
        let source_kind = if item.repost {
            FeedSource::Repost
        } else {
            FeedSource::Following
        };
        let tracks = match item.entry {
            ScFeedEntry::Track(track) => vec![track],
            ScFeedEntry::Playlist(playlist) if playlist.track_count <= MAX_PLAYLIST_TRACKS => {
                playlist_tracks(source, playlist).await?
            }
            ScFeedEntry::Playlist(_) => continue,
        };
        for track in tracks.into_iter().filter(|t| !t.stub) {
            items.push(InboxItem {
                track,
                source: source_kind,
                posted_at: item.created_at.clone(),
                by: item.by.as_ref().map(|u| u.username.clone()),
            });
        }
    }
    Ok(InboxSnapshot { items, poll: None })
}

/// A feed playlist's tracks; loaded only if the feed listed some as stubs or not at all.
async fn playlist_tracks(
    source: &dyn SoundCloudSource,
    playlist: ScPlaylist,
) -> Result<Vec<ScTrack>> {
    let complete = playlist.tracks.len() as u64 >= playlist.track_count
        && playlist.tracks.iter().all(|t| !t.stub);
    if complete {
        Ok(playlist.tracks)
    } else {
        Ok(source.playlist_tracks(&playlist).await?)
    }
}

/// The newest uploads of the next few followed accounts in the rotation.
async fn fetch_uploads(
    source: &dyn SoundCloudSource,
    account: &ScUser,
    known: &InboxState,
    oldest: &str,
    now: i64,
) -> Result<InboxSnapshot> {
    let mut poll = known.poll.clone();
    if poll.next >= poll.followings.len() {
        // A round is done (or none started): start over, with a fresh list now and then.
        if now - poll.listed_at >= FOLLOWINGS_MAX_AGE_MS {
            poll.followings = source
                .followings(account.id)
                .await?
                .iter()
                .map(|u| u.id)
                .collect();
            poll.listed_at = now;
        }
        poll.next = 0;
    }
    let batch: Vec<u64> = poll
        .followings
        .iter()
        .skip(poll.next)
        .take(ACCOUNTS_PER_FETCH)
        .copied()
        .collect();
    let mut items = Vec::new();
    for user_id in &batch {
        let uploads = match source
            .user_tracks(*user_id, Some(UPLOADS_PER_ACCOUNT))
            .await
        {
            Ok(uploads) => uploads,
            Err(e) if e.is_network() => return Err(e.into()),
            // E.g. an account deleted since: skip it.
            Err(e) => {
                warn!(user_id, error = %e, "could not load an account's uploads");
                continue;
            }
        };
        for track in uploads.into_iter().filter(|t| !t.stub) {
            let posted_at = track.display_date.clone().or(track.created_at.clone());
            if posted_at.as_deref().is_none_or(|p| p < oldest) {
                continue;
            }
            items.push(InboxItem {
                by: track.uploader.as_ref().map(|u| u.username.clone()),
                track,
                source: FeedSource::Following,
                posted_at,
            });
        }
    }
    poll.next += batch.len();
    items.sort_by(|a, b| b.posted_at.cmp(&a.posted_at));
    Ok(InboxSnapshot {
        items,
        poll: Some(poll),
    })
}

impl Library {
    /// What the library knows, for [`fetch_inbox`].
    pub fn inbox_state(&self) -> Result<InboxState> {
        Ok(InboxState {
            newest: repo::newest_feed_item(self.conn())?,
            poll: self
                .setting(&keys::INBOX_FOLLOWINGS_POLL)?
                .unwrap_or_default(),
        })
    }

    /// Saves what's new: the tracks, the inbox items not there yet, and profile mode's
    /// place in the rotation.
    pub fn import_inbox(&mut self, snapshot: &InboxSnapshot) -> Result<InboxSummary> {
        let mut summary = InboxSummary::default();

        // Oldest first, so the newest track is also the newest in the library.
        let mut seen_tracks = HashSet::new();
        let tracks = snapshot
            .items
            .iter()
            .rev()
            .filter(|i| seen_tracks.insert(i.track.id))
            .map(|i| sc_track_data(&i.track))
            .collect();
        (summary.new_tracks, summary.updated_tracks) = self.save_sc_tracks(tracks)?;

        let stored = repo::feed_item_keys(self.conn())?;
        let in_inbox: HashSet<u64> = stored.iter().map(|(id, _)| *id).collect();
        let mut added = HashSet::new();
        let items: Vec<FeedItemData> = snapshot
            .items
            .iter()
            .rev()
            .filter(|i| !stored.contains(&(i.track.id, i.source)))
            .filter(|i| added.insert((i.track.id, i.source)))
            .map(|i| FeedItemData {
                sc_track_id: i.track.id,
                source: i.source,
                sc_created_at: i.posted_at.clone(),
                by: i.by.clone(),
            })
            .collect();
        summary.new_items = items
            .iter()
            .map(|i| i.sc_track_id)
            .filter(|id| !in_inbox.contains(id))
            .collect::<HashSet<_>>()
            .len() as u64;
        if !items.is_empty() {
            self.execute(Command::AddFeedItems { items })?;
        }

        if let Some(poll) = &snapshot.poll {
            self.set_setting(&keys::INBOX_FOLLOWINGS_POLL, Some(poll))?;
        }
        summary.unseen = self.inbox_unseen_count()?;
        Ok(summary)
    }

    /// The inbox, most recently posted first: only what's not seen yet, or (with
    /// `unseen_only == false`) everything; at most `limit` tracks.
    pub fn inbox(&self, unseen_only: bool, limit: u64) -> Result<Vec<(Track, InboxEntry)>> {
        repo::list_inbox(self.conn(), unseen_only, limit)
    }

    /// Number of inbox tracks not seen yet.
    pub fn inbox_unseen_count(&self) -> Result<u64> {
        repo::count_unseen_inbox(self.conn())
    }

    /// Marks inbox tracks (SoundCloud ids) seen, or new again. Tracks that aren't in the
    /// inbox or already are that way are left out (nothing is written for them).
    pub fn set_inbox_seen(&mut self, sc_track_ids: &[u64], seen: bool) -> Result<()> {
        let stored = repo::feed_seen(self.conn())?;
        let mut changing = HashSet::new();
        let sc_track_ids: Vec<u64> = sc_track_ids
            .iter()
            .filter(|id| stored.get(id).is_some_and(|&s| s != seen))
            .filter(|id| changing.insert(**id))
            .copied()
            .collect();
        if !sc_track_ids.is_empty() {
            self.execute(Command::SetFeedSeen { sc_track_ids, seen })?;
        }
        Ok(())
    }
}

/// Unix milliseconds as an ISO 8601 UTC time like SoundCloud's (`2026-10-11T13:05:09Z`),
/// so the two compare as text.
pub fn iso_utc(unix_ms: i64) -> String {
    let secs = unix_ms.div_euclid(1000);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days since 1970-01-01 to a calendar date (Howard Hinnant's civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_times_like_soundcloud() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400_000), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_791_723_909_000), "2026-10-11T13:05:09Z");
        assert_eq!(iso_utc(-1_000), "1969-12-31T23:59:59Z");
    }
}

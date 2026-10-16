//! `scdj import`: saves an account's likes and playlists into the library, and fills its
//! feed with what's new.

use anyhow::Result;
use scdj_core::feed::{FeedMode, fetch_feed};
use scdj_core::hlc::wall_clock_ms;
use scdj_core::import::{ImportProgress, fetch_account, fetch_changes};
use scdj_core::{Library, TrackScope};
use scdj_soundcloud::{Client, ScUser, SoundCloudSource};

pub async fn import(
    client: &Client,
    library: &mut Library,
    user: ScUser,
    quick: bool,
    json: bool,
) -> Result<()> {
    if let Some(path) = Library::configured_path() {
        eprintln!(
            "Importing {} into {}",
            crate::describe(&user),
            path.display()
        );
    }
    let progress = |progress: ImportProgress| match progress {
        ImportProgress::Likes => eprintln!("Fetching likes…"),
        ImportProgress::Playlists => eprintln!("Fetching playlists…"),
        ImportProgress::PlaylistTracks { done, total, title } => {
            eprintln!("Loading playlist {}/{total}: {title}", done + 1)
        }
        ImportProgress::Feed => eprintln!("Fetching the feed…"),
        ImportProgress::Saving => {}
    };
    let snapshot = if quick {
        let known = library.sync_state()?;
        fetch_changes(client, user.clone(), &known, &progress).await?
    } else {
        fetch_account(client, user.clone(), &progress).await?
    };
    eprintln!("Saving…");
    let mut summary = library.import(&snapshot)?;

    // The feed comes from the feed when logged in as this account, otherwise from the
    // uploads of the accounts it follows. A failure there keeps the import.
    let signed_in_as_user =
        client.is_signed_in() && client.me().await.is_ok_and(|me| me.id == user.id);
    let mode = FeedMode::for_account(signed_in_as_user);
    let known = library.feed_state()?;
    match fetch_feed(
        client,
        &user,
        mode,
        &known,
        wall_clock_ms() as i64,
        &progress,
    )
    .await
    {
        Ok(feed) => {
            let feed = library.import_feed(&feed)?;
            summary.add_feed(
                &feed,
                library.track_count(None, TrackScope::All, &Default::default())?,
            );
        }
        Err(e) => eprintln!("warning: could not update the feed: {e}"),
    }

    if json {
        crate::print_json(&summary)?;
    } else if !summary.changed() {
        println!(
            "{} is up to date: {} likes, {} playlists, {} tracks in the library, {} not seen yet in the feed.",
            summary.account, summary.likes, summary.playlists, summary.tracks, summary.feed_unseen
        );
    } else {
        println!(
            "Imported {}: {} likes ({} new, {} unliked), {} playlists ({} new, {} changed, {} removed); \
             {} tracks in the library ({} new, {} updated); feed: {} new, {} not seen yet.",
            summary.account,
            summary.likes,
            summary.new_likes,
            summary.unliked,
            summary.playlists,
            summary.new_playlists,
            summary.updated_playlists,
            summary.removed_playlists,
            summary.tracks,
            summary.new_tracks,
            summary.updated_tracks,
            summary.new_in_feed,
            summary.feed_unseen
        );
    }
    Ok(())
}

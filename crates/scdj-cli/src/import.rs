//! `scdj import`: saves an account's likes and playlists into the library, and fills its
//! feed with what's new.

use std::sync::Mutex;

use anyhow::Result;
use scdj_core::Library;
use scdj_core::import::{ImportProgress, sync_account};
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
    let signed_in = client.is_signed_in() && client.me().await.is_ok_and(|me| me.id == user.id);
    let progress = |progress: ImportProgress| eprintln!("{progress}");
    let library = Mutex::new(library);
    let summary = sync_account(client, &library, &user, quick, signed_in, &progress).await?;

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

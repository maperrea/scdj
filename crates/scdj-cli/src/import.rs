//! `scdj import`: saves an account's likes and playlists into the library.

use anyhow::Result;
use scdj_core::Library;
use scdj_core::import::{ImportProgress, fetch_account, fetch_changes};
use scdj_soundcloud::{Client, ScUser};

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
        ImportProgress::Saving => {}
    };
    let snapshot = if quick {
        let known = library.sync_state()?;
        fetch_changes(client, user, &known, &progress).await?
    } else {
        fetch_account(client, user, &progress).await?
    };
    eprintln!("Saving…");
    let summary = library.import(&snapshot)?;
    if json {
        crate::print_json(&summary)?;
    } else if !summary.changed() {
        println!(
            "{} is up to date: {} likes, {} playlists, {} tracks in the library.",
            summary.account, summary.likes, summary.playlists, summary.tracks
        );
    } else {
        println!(
            "Imported {}: {} likes ({} new, {} unliked), {} playlists ({} new, {} changed, {} removed); \
             {} tracks in the library ({} new, {} updated).",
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
            summary.updated_tracks
        );
    }
    Ok(())
}

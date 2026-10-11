//! `scdj import`: saves an account's likes and playlists into the library.

use anyhow::Result;
use scdj_core::Library;
use scdj_core::import::{ImportProgress, fetch_account};
use scdj_soundcloud::{Client, ScUser};

pub async fn import(
    client: &Client,
    library: &mut Library,
    user: ScUser,
    json: bool,
) -> Result<()> {
    if let Some(path) = Library::configured_path() {
        eprintln!(
            "Importing {} into {}",
            crate::describe(&user),
            path.display()
        );
    }
    let snapshot = fetch_account(client, user, &|progress| match progress {
        ImportProgress::Likes => eprintln!("Fetching likes…"),
        ImportProgress::Playlists => eprintln!("Fetching playlists…"),
        ImportProgress::PlaylistTracks { done, total, title } => {
            eprintln!("Loading playlist {}/{total}: {title}", done + 1)
        }
        ImportProgress::Saving => {}
    })
    .await?;
    eprintln!("Saving…");
    let summary = library.import(&snapshot)?;
    if json {
        crate::print_json(&summary)?;
    } else {
        println!(
            "Imported {}: {} likes ({} new, {} unliked), {} playlists; the library has {} tracks ({} new).",
            summary.account,
            summary.likes,
            summary.new_likes,
            summary.unliked,
            summary.playlists,
            summary.tracks,
            summary.new_tracks
        );
    }
    Ok(())
}

//! `scdj play`: plays one track on the speakers: the file saved for it in the library if
//! there is one, otherwise its stream (nothing is written to disk).

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use scdj_core::Library;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_player::{Playback, Volume, device_output};
use scdj_soundcloud::{Client, ScTrack, SoundCloudSource};

pub async fn play(client: &Arc<Client>, library: Option<&Library>, track_ref: &str) -> Result<()> {
    // A saved file plays without asking SoundCloud (a track id is enough).
    if let Ok(id) = track_ref.trim().parse::<u64>()
        && let Some(path) = saved_file(library, id)
        && let Some(playback) = open_saved(&path, &library_name(library, id))
    {
        return watch(&playback, None).await;
    }
    let track = load_track(client, track_ref).await?;
    if let Some(path) = saved_file(library, track.id)
        && let Some(playback) = open_saved(&path, &crate::track_name(&track))
    {
        let total = Some(Duration::from_millis(track.duration_ms)).filter(|d| !d.is_zero());
        return watch(&playback, total).await;
    }
    let source = {
        let client = client.clone();
        scdj_player::stream_source(move || client.clone(), &track).await?
    };
    eprintln!(
        "▶ {}  ({})",
        crate::track_name(&track),
        source.info.describe()
    );
    if source.info.snipped {
        eprintln!("  Only a 30-second preview is available for this track.");
    }
    let total = source.duration;
    let http = reqwest::Client::builder()
        .user_agent(scdj_soundcloud::client::DEFAULT_USER_AGENT)
        .build()?;
    let playback = scdj_player::play(http, source, device_output(Volume::default()))?;
    watch(&playback, total).await
}

/// The file saved for a track in the library, if it is still on disk.
fn saved_file(library: Option<&Library>, track_id: u64) -> Option<PathBuf> {
    let file = library?.track_file(track_id).ok()??;
    let path = PathBuf::from(file.path);
    path.is_file().then_some(path)
}

/// "Artist - Title" from the library, for a track only known by id.
fn library_name(library: Option<&Library>, track_id: u64) -> String {
    library
        .and_then(|l| l.track(&track_id_for_soundcloud(track_id)).ok().flatten())
        .map(|t| format!("{} - {}", t.artist(), t.title()))
        .unwrap_or_else(|| format!("track {track_id}"))
}

/// Starts playing a saved file; if it can't be played, says so and returns `None` (the
/// track is then streamed).
fn open_saved(path: &std::path::Path, name: &str) -> Option<Playback> {
    match scdj_player::play_file(path, device_output(Volume::default())) {
        Ok(playback) => {
            eprintln!("▶ {name}  (saved file {})", path.display());
            Some(playback)
        }
        Err(e) => {
            eprintln!("note: can't play the saved file ({e}); streaming instead.");
            None
        }
    }
}

/// Shows the progress until the playback ends or Ctrl+C.
async fn watch(playback: &Playback, total: Option<Duration>) -> Result<()> {
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    let mut ticker = tokio::time::interval(Duration::from_millis(250));
    loop {
        tokio::select! {
            _ = &mut ctrl_c => {
                eprintln!();
                playback.stop();
                return Ok(());
            }
            _ = ticker.tick() => {
                let total = playback.duration().or(total);
                eprint!(
                    "\r  {} / {}   (Ctrl+C to stop) ",
                    clock(playback.position()),
                    total.map(clock).unwrap_or_else(|| "?".into())
                );
                let _ = std::io::stderr().flush();
                if playback.is_finished() {
                    eprintln!();
                    if let Some(error) = playback.error() {
                        bail!("playback failed: {error}");
                    }
                    return Ok(());
                }
            }
        }
    }
}

/// A track URL or numeric id, fully loaded.
pub(crate) async fn load_track(client: &Client, track_ref: &str) -> Result<ScTrack> {
    let track_ref = track_ref.trim();
    let track = match track_ref.parse::<u64>() {
        Ok(id) => client.track(id).await?,
        Err(_) => client
            .resolve_track(track_ref)
            .await
            .context("give a track URL (https://soundcloud.com/artist/track) or a track id")?,
    };
    if track.stub {
        // Some responses only carry a stub; fetch the full track.
        return Ok(client.track(track.id).await?);
    }
    Ok(track)
}

fn clock(d: Duration) -> String {
    crate::duration(d.as_millis() as u64)
}

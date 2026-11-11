//! `scdj play`: plays one track on the speakers: the file saved for it in the library if
//! there is one, otherwise its stream (nothing is written to disk).

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use scdj_core::Library;
use scdj_core::ids::track_id_for_soundcloud;
use scdj_player::{Container, FreshStream, Playback, StreamKind, StreamRefresher, StreamSource};
use scdj_soundcloud::{Client, ScTrack, SoundCloudSource, StreamCodec, StreamInfo, StreamProtocol};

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
    let stream = client.stream(&track).await?;
    eprintln!(
        "▶ {}  ({})",
        crate::track_name(&track),
        describe_stream(&stream)
    );
    if stream.snipped {
        eprintln!("  Only a 30-second preview is available for this track.");
    }

    let mut source = StreamSource::new(
        stream.url.parse().context("invalid stream URL")?,
        stream_kind(&stream),
        stream_container(&stream),
    );
    source.bitrate = stream.bitrate.map(|kbps| kbps * 1000);
    source.expires_at = expiry(&stream);
    source.duration = (!stream.snipped && track.duration_ms > 0)
        .then(|| Duration::from_millis(track.duration_ms));
    // Signed URLs expire after about two hours: resolve the stream again when that happens.
    source.refresh = Some({
        let client = client.clone();
        let track_id = track.id;
        let snipped = stream.snipped;
        StreamRefresher::new(move || {
            let client = client.clone();
            async move {
                // The track is loaded again: its `track_authorization` expires too.
                let track = client.track(track_id).await.map_err(|e| e.to_string())?;
                let stream = client.stream(&track).await.map_err(|e| e.to_string())?;
                if stream.snipped && !snipped {
                    return Err("only a preview is available now".to_string());
                }
                Ok(FreshStream {
                    url: stream.url.parse().map_err(|_| "invalid stream URL")?,
                    expires_at: expiry(&stream),
                    kind: stream_kind(&stream),
                    container: stream_container(&stream),
                })
            }
        })
    });
    let http = reqwest::Client::builder()
        .user_agent(scdj_soundcloud::client::DEFAULT_USER_AGENT)
        .build()?;
    let playback = scdj_player::play(http, source)?;

    let total = if stream.snipped {
        None
    } else {
        Some(Duration::from_millis(track.duration_ms)).filter(|d| !d.is_zero())
    };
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
    match scdj_player::play_file(path, scdj_player::PlayOptions::default()) {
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

fn stream_kind(stream: &StreamInfo) -> StreamKind {
    match stream.protocol {
        StreamProtocol::Hls => StreamKind::Hls,
        StreamProtocol::Progressive => StreamKind::Progressive,
    }
}

fn stream_container(stream: &StreamInfo) -> Container {
    match stream.codec {
        StreamCodec::Aac => Container::Mp4,
        StreamCodec::Mp3 => Container::Mp3,
    }
}

fn expiry(stream: &StreamInfo) -> Option<SystemTime> {
    stream
        .expires_at
        .map(|secs| UNIX_EPOCH + Duration::from_secs(secs))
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

fn describe_stream(stream: &StreamInfo) -> String {
    let codec = match stream.codec {
        StreamCodec::Aac => "AAC",
        StreamCodec::Mp3 => "MP3",
    };
    let bitrate = stream
        .bitrate
        .map(|b| format!(" {b} kbps"))
        .unwrap_or_default();
    let protocol = match stream.protocol {
        StreamProtocol::Hls => "HLS",
        StreamProtocol::Progressive => "progressive",
    };
    format!("{codec}{bitrate}, {protocol}")
}

fn clock(d: Duration) -> String {
    crate::duration(d.as_millis() as u64)
}

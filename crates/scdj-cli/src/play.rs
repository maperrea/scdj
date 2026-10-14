//! `scdj play`: streams one track to the speakers. Nothing is written to disk.

use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use scdj_player::{Container, FreshStream, StreamKind, StreamRefresher, StreamSource};
use scdj_soundcloud::{Client, ScTrack, SoundCloudSource, StreamCodec, StreamInfo, StreamProtocol};

pub async fn play(client: &Arc<Client>, track_ref: &str) -> Result<()> {
    let track = load_track(client, track_ref).await?;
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

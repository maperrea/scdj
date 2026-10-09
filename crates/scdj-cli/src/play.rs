//! `scdj play`: streams one track to the speakers. Nothing is written to disk.

use std::io::Write;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use scdj_player::{Container, StreamKind, StreamSource};
use scdj_soundcloud::{Client, StreamCodec, StreamInfo, StreamProtocol, Track};

pub async fn play(client: &Client, track_ref: &str) -> Result<()> {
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

    let source = StreamSource {
        url: stream.url.parse().context("invalid stream URL")?,
        kind: match stream.protocol {
            StreamProtocol::Hls => StreamKind::Hls,
            StreamProtocol::Progressive => StreamKind::Progressive,
        },
        container: match stream.codec {
            StreamCodec::Aac => Container::Mp4,
            StreamCodec::Mp3 => Container::Mp3,
        },
    };
    let http = reqwest::Client::builder()
        .user_agent(scdj_soundcloud::client::DEFAULT_USER_AGENT)
        .build()?;
    let playback = scdj_player::play(http, source)?;

    let total = if stream.snipped {
        None
    } else {
        Some(Duration::from_millis(track.duration_ms())).filter(|d| !d.is_zero())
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

/// A track URL or numeric id, fully loaded (including its streams).
pub(crate) async fn load_track(client: &Client, track_ref: &str) -> Result<Track> {
    let track_ref = track_ref.trim();
    let track = match track_ref.parse::<u64>() {
        Ok(id) => client.track(id).await?,
        Err(_) => client
            .resolve_track(track_ref)
            .await
            .context("give a track URL (https://soundcloud.com/artist/track) or a track id")?,
    };
    if track.is_stub() || track.media.is_none() {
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

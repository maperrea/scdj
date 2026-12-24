//! `scdj download`: saves a track as a file (the original if the uploader enabled
//! downloads, else SoundCloud's own non-DRM stream) and links it to the track in the library.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use scdj_acquire::{AudioProvider, Availability, ORIGINAL_PROVIDER, ProviderChain};
use scdj_core::{Command, Library, TrackFileInfo};
use scdj_soundcloud::Client;

pub async fn download(
    client: &Arc<Client>,
    library: Option<&mut Library>,
    track_ref: &str,
    out_dir: &Path,
) -> Result<()> {
    let track = crate::play::load_track(client, track_ref).await?;
    let http = reqwest::Client::builder()
        .user_agent(scdj_soundcloud::client::DEFAULT_USER_AGENT)
        .build()?;
    let provider = ProviderChain::soundcloud(client.clone(), http);

    if let Availability::Unavailable(reason) = provider.availability(&track) {
        if let Some(link) = track.purchase_url.as_deref().filter(|l| !l.is_empty()) {
            let label = track
                .purchase_title
                .as_deref()
                .unwrap_or("Buy / download link");
            eprintln!("{label}: {link}");
        }
        let hint = if client.is_signed_in() {
            ""
        } else {
            " (run `scdj login`)"
        };
        bail!(
            "can't download {}: {reason}{hint}",
            crate::track_name(&track)
        );
    }

    eprintln!("⬇ {}", crate::track_name(&track));
    let progress = |done: u64, total: Option<u64>| {
        match total {
            Some(total) => eprint!("\r  {} / {}   ", megabytes(done), megabytes(total)),
            None => eprint!("\r  {}   ", megabytes(done)),
        }
        let _ = std::io::stderr().flush();
    };
    let fetched = provider.fetch(&track, out_dir, &progress).await?;
    eprintln!();

    let format = fetched.format.extension().unwrap_or("audio").to_string();
    let quality = match fetched.lossless {
        Some(true) => ", lossless",
        Some(false) => ", lossy",
        None => "",
    };
    println!("{}", fetched.path.display());
    if fetched.provider == ORIGINAL_PROVIDER {
        eprintln!(
            "Saved the original file ({}{quality}, {}).",
            format.to_uppercase(),
            megabytes(fetched.size)
        );
    } else {
        let detail = match (fetched.codec, fetched.bitrate_kbps) {
            (Some(codec), Some(kbps)) => format!("{codec} {kbps} kbps, "),
            (Some(codec), None) => format!("{codec}, "),
            _ => String::new(),
        };
        eprintln!(
            "Saved SoundCloud's stream ({}, {detail}lossy, {}).",
            format.to_uppercase(),
            megabytes(fetched.size)
        );
    }

    match library {
        // The file is saved at this point, so a failure to link it is only a warning.
        Some(library) => {
            if let Err(e) = link_file(library, &track, &fetched, format) {
                eprintln!(
                    "warning: the file was saved but could not be linked to the track in your library: {e:#}"
                );
            }
        }
        None => {
            eprintln!("note: the library could not be opened; the file is not linked to the track.")
        }
    }
    Ok(())
}

/// Stores the track if the library doesn't have it yet and links the file to it.
fn link_file(
    library: &mut Library,
    track: &scdj_soundcloud::ScTrack,
    fetched: &scdj_acquire::FetchedAudio,
    format: String,
) -> Result<()> {
    // A lossy path string would link to a file that doesn't exist.
    let Some(path) = std::path::absolute(&fetched.path)
        .unwrap_or_else(|_| fetched.path.clone())
        .to_str()
        .map(str::to_string)
    else {
        bail!("the file path is not valid UTF-8");
    };
    let internal = scdj_core::ids::track_id_for_soundcloud(track.id);
    if library.track(&internal)?.is_none() && !track.stub {
        library.add_sc_tracks_to_library(std::slice::from_ref(track))?;
    }
    library.execute(Command::SetTrackFile {
        sc_track_id: track.id,
        file: TrackFileInfo {
            path,
            format,
            lossless: fetched.lossless,
            size: fetched.size,
            content_hash: fetched.content_hash.clone(),
            source: fetched.provider.to_string(),
            bitrate_kbps: fetched.bitrate_kbps,
        },
    })?;
    eprintln!("Linked to the track in your library.");
    Ok(())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

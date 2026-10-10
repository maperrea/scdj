//! `scdj download`: saves the original file of a track whose uploader enabled downloads.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use scdj_acquire::{AudioProvider, Availability, SoundCloudDownloadProvider};
use scdj_soundcloud::Client;

pub async fn download(client: &Arc<Client>, track_ref: &str, out_dir: &Path) -> Result<()> {
    let track = crate::play::load_track(client, track_ref).await?;
    let http = reqwest::Client::builder()
        .user_agent(scdj_soundcloud::client::DEFAULT_USER_AGENT)
        .build()?;
    let provider = SoundCloudDownloadProvider::new(client.clone(), http);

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

    let quality = match fetched.format.is_lossless() {
        Some(true) => ", lossless",
        Some(false) => ", lossy",
        None => "",
    };
    println!("{}", fetched.path.display());
    eprintln!(
        "Saved the original file ({}{quality}, {}).",
        format!("{:?}", fetched.format).to_uppercase(),
        megabytes(fetched.size)
    );
    Ok(())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

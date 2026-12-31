//! The audio of a YouTube video, fetched with [yt-dlp](https://github.com/yt-dlp/yt-dlp).
//!
//! YouTube changes how its streams are served all the time and yt-dlp keeps up with that, so
//! ScDJ runs the installed program instead of copying what it does. The AAC stream is saved
//! like SoundCloud's: remuxed into a plain `.m4a`, never re-encoded.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use scdj_soundcloud::StreamCodec;
use scdj_youtube::YtVideo;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;

use crate::file::stem;
use crate::provider::{AudioProvider, Availability, Error, FetchedAudio, Progress, Result};
use crate::stream::save_blocking;

/// The [`AudioProvider::id`] of [`YouTubeProvider`].
pub const YOUTUBE_PROVIDER: &str = "youtube";

/// The name of the file yt-dlp writes in its temporary folder.
const PART_NAME: &str = "audio.m4a";

/// Saves a video's best AAC stream as `.m4a`.
pub struct YouTubeProvider {
    yt_dlp: PathBuf,
}

impl Default for YouTubeProvider {
    /// With the `yt-dlp` found in `PATH`.
    fn default() -> Self {
        Self::with_program("yt-dlp")
    }
}

impl YouTubeProvider {
    pub fn with_program(yt_dlp: impl Into<PathBuf>) -> Self {
        Self {
            yt_dlp: yt_dlp.into(),
        }
    }

    /// Lets yt-dlp write the stream to `target`; resolves to its bitrate in kbps.
    async fn run(
        &self,
        video: &YtVideo,
        target: &Path,
        progress: Progress<'_>,
    ) -> Result<Option<u32>> {
        let mut child = Command::new(&self.yt_dlp)
            // The user's own options could change the format or the file.
            .args(["--ignore-config", "--no-playlist", "--fixup", "never"])
            .args(["--format", "bestaudio[ext=m4a]"])
            .args(["--quiet", "--progress", "--newline", "--progress-template"])
            .arg("download:progress %(progress.downloaded_bytes)s %(progress.total_bytes)s")
            .args(["--print", "before_dl:bitrate %(abr)s"])
            .arg("--output")
            .arg(target)
            .arg("--")
            .arg(video.url())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // A cancelled download is dropped.
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => {
                    Error::Unavailable("saving from YouTube needs yt-dlp, install it first".into())
                }
                _ => e.into(),
            })?;
        let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
        let mut errors = child.stderr.take().expect("piped");

        let mut bitrate = None;
        let read_output = async {
            while let Some(line) = lines.next_line().await? {
                let mut words = line.split_whitespace();
                match words.next() {
                    Some("progress") => {
                        if let Some(done) = words.next().and_then(|n| n.parse().ok()) {
                            progress(done, words.next().and_then(|n| n.parse().ok()));
                        }
                    }
                    Some("bitrate") => {
                        let kbps = words.next().and_then(|n| n.parse::<f64>().ok());
                        bitrate = kbps.map(|kbps| kbps.round() as u32);
                    }
                    _ => {}
                }
            }
            Ok::<_, std::io::Error>(())
        };
        // Both at once: yt-dlp would block on a full pipe that nobody reads.
        let mut stderr = Vec::new();
        tokio::try_join!(read_output, errors.read_to_end(&mut stderr))?;
        if child.wait().await?.success() {
            Ok(bitrate)
        } else {
            Err(Error::YouTube(reason(&String::from_utf8_lossy(&stderr))))
        }
    }
}

/// `Channel - Title`, or just the title where it names the channel already (`Artist - Song`).
fn file_name(video: &YtVideo) -> String {
    let named = video
        .title
        .to_lowercase()
        .starts_with(&video.channel.to_lowercase());
    let artist = if named { "" } else { &video.channel };
    stem(artist, &video.title).unwrap_or_else(|| format!("youtube-{}", video.id))
}

/// The last error yt-dlp printed (`ERROR: [youtube] <id>: Video unavailable`).
fn reason(stderr: &str) -> String {
    stderr
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("ERROR: "))
        .unwrap_or("yt-dlp stopped without saying why")
        .to_string()
}

#[async_trait]
impl AudioProvider<YtVideo> for YouTubeProvider {
    fn id(&self) -> &'static str {
        YOUTUBE_PROVIDER
    }

    fn availability(&self, video: &YtVideo) -> Availability {
        // A live stream has no end to wait for.
        if video.duration_ms.is_none() {
            return Availability::Unavailable("live streams can't be saved".into());
        }
        Availability::Available
    }

    async fn fetch(
        &self,
        video: &YtVideo,
        dest_dir: &Path,
        progress: Progress<'_>,
    ) -> Result<FetchedAudio> {
        if let Availability::Unavailable(reason) = self.availability(video) {
            return Err(Error::Unavailable(reason));
        }
        let temp = tempfile::tempdir()?;
        let part = temp.path().join(PART_NAME);
        let bitrate_kbps = self.run(video, &part, progress).await?;
        let bytes = tokio::fs::read(&part).await?;
        let stem = file_name(video);
        let fetched =
            save_blocking(YOUTUBE_PROVIDER, dest_dir, stem, StreamCodec::Aac, bytes).await?;
        Ok(FetchedAudio {
            lossless: Some(false),
            bitrate_kbps,
            codec: Some("AAC"),
            ..fetched
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_artist_once() {
        let name = |channel: &str, title: &str| {
            file_name(&YtVideo {
                id: "abc".into(),
                title: title.into(),
                channel: channel.into(),
                duration_ms: None,
                thumbnail_url: None,
            })
        };
        assert_eq!(name("Band", "Song"), "Band - Song");
        assert_eq!(name("Band", "BAND - Song"), "BAND - Song");
        assert_eq!(name("", "Song"), "Song");
        assert_eq!(name("", ""), "youtube-abc");
    }

    #[test]
    fn takes_the_last_error_of_yt_dlp() {
        let stderr = "WARNING: old version\nERROR: [youtube] x: Video unavailable\n";
        assert_eq!(reason(stderr), "[youtube] x: Video unavailable");
        assert!(reason("").contains("yt-dlp"));
    }
}

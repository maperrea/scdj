//! Saving from YouTube, with a script in place of yt-dlp.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use scdj_acquire::{AudioFileFormat, AudioProvider, Availability, Error, YouTubeProvider};
use scdj_youtube::YtVideo;

fn video() -> YtVideo {
    YtVideo {
        id: "abc".into(),
        title: "Song / Live".into(),
        channel: "Band".into(),
        duration_ms: Some(1000),
        thumbnail_url: None,
    }
}

/// A provider that runs `script` as yt-dlp.
fn provider(dir: &Path, script: &str) -> YouTubeProvider {
    let program = dir.join("fake-yt-dlp");
    std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    YouTubeProvider::with_program(program)
}

fn tone() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/audio/tone.m4a")
}

#[tokio::test]
async fn saves_the_stream_with_its_name_quality_and_progress() {
    let tmp = tempfile::tempdir().unwrap();
    // The file to write follows `--output`, the video comes last.
    let script = format!(
        r#"echo "bitrate 129.6"
echo "progress 5 10"
echo "progress 10 NA"
while [ "$1" != "--output" ]; do shift; done
[ "$4" = "https://www.youtube.com/watch?v=abc" ] || exit 1
cp "{}" "$2""#,
        tone().display()
    );
    let seen = Mutex::new(Vec::new());
    let dest = tmp.path().join("music");
    let fetched = provider(tmp.path(), &script)
        .fetch(&video(), &dest, &|done, total| {
            seen.lock().unwrap().push((done, total));
        })
        .await
        .unwrap();
    assert_eq!(fetched.path, dest.join("Band - Song _ Live.m4a"));
    assert_eq!(fetched.format, AudioFileFormat::M4a);
    assert_eq!(fetched.provider, "youtube");
    assert_eq!(fetched.lossless, Some(false));
    assert_eq!(fetched.bitrate_kbps, Some(130));
    assert_eq!(*seen.lock().unwrap(), [(5, Some(10)), (10, None)]);
    assert_eq!(
        std::fs::read(&fetched.path).unwrap(),
        std::fs::read(tone()).unwrap()
    );
}

#[tokio::test]
async fn failures_say_why_and_leave_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("music");
    let refused = provider(tmp.path(), "echo 'ERROR: Video unavailable' >&2; exit 1");
    let error = refused
        .fetch(&video(), &dest, &|_, _| {})
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "YouTube download failed: Video unavailable"
    );

    let missing = YouTubeProvider::with_program(tmp.path().join("missing"));
    let error = missing
        .fetch(&video(), &dest, &|_, _| {})
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Unavailable(_)), "{error}");
    assert!(!dest.exists());
}

#[test]
fn live_streams_are_refused() {
    let live = YtVideo {
        duration_ms: None,
        ..video()
    };
    let availability = YouTubeProvider::default().availability(&live);
    assert!(matches!(availability, Availability::Unavailable(_)));
}

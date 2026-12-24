//! Playing local files (`tone.m4a` is the HLS fixture remuxed into a plain MP4).

mod common;

use std::path::Path;
use std::time::Duration;

use common::{Fake, finished, fixture_path};
use scdj_player::{Error, Playback, play_file};

fn start(path: &Path) -> Result<(Playback, Fake), Error> {
    let fake = Fake::default();
    Ok((play_file(path, fake.output())?, fake))
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_files_to_the_end_and_seeks_in_them() {
    for name in ["tone.mp3", "tone.m4a"] {
        let (playback, fake) = start(&fixture_path(name)).unwrap();
        finished(&playback).await;
        assert_eq!(playback.error(), None, "{name}");
        fake.assert_tone(3.0, 0.2);
        let duration = playback.duration().unwrap().as_secs_f64();
        assert!((duration - 3.0).abs() < 0.2, "{name}: {duration}");

        playback.seek(Duration::from_secs(2)).unwrap();
        finished(&playback).await;
        assert_eq!(playback.error(), None, "{name}");
        // Only what comes after the seek target is left (the output was flushed).
        fake.assert_tone(1.0, 0.1);
        assert!(playback.position() >= Duration::from_millis(1900), "{name}");

        playback.seek(Duration::ZERO).unwrap();
        finished(&playback).await;
        fake.assert_tone(3.0, 0.2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unplayable_files_fail_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let flac = dir.path().join("a.flac");
    std::fs::write(&flac, b"fLaC").unwrap();
    assert!(matches!(start(&flac), Err(Error::Unsupported(_))));
    assert!(matches!(
        start(&dir.path().join("missing.mp3")),
        Err(Error::File(_))
    ));
    // Right extension, not audio.
    let fake = dir.path().join("b.m4a");
    std::fs::write(&fake, b"this is not an mp4 file at all, really").unwrap();
    assert!(start(&fake).is_err());
}

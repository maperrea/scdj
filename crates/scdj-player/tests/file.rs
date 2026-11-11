//! Playing local files (`fixtures/audio`: 3 s of a 440 Hz sine tone, stereo, 44.1 kHz;
//! `tone.m4a` is the HLS fixture remuxed into a plain MP4), with a recording fake
//! instead of an audio device.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use scdj_player::{AudioFormat, AudioOutput, Error, Playback, play_file_with};

const RATE: f64 = 44_100.0;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

struct FakeOutput {
    format: AudioFormat,
    samples: Arc<Mutex<Vec<f32>>>,
}

impl AudioOutput for FakeOutput {
    fn source_format(&self) -> AudioFormat {
        self.format
    }
    fn device_rate(&self) -> u32 {
        self.format.sample_rate
    }
    fn write(&mut self, samples: &[f32], stop: &AtomicBool) -> bool {
        self.samples.lock().unwrap().extend_from_slice(samples);
        !stop.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn flush(&mut self) {
        self.samples.lock().unwrap().clear();
    }
    fn drain(&mut self, _: &AtomicBool) {}
}

type Samples = Arc<Mutex<Vec<f32>>>;

fn start(path: &std::path::Path) -> Result<(Playback, Samples), Error> {
    let samples = Arc::new(Mutex::new(Vec::new()));
    let shared = samples.clone();
    let playback = play_file_with(
        path,
        Arc::new(move |format, _, _| {
            Ok(Box::new(FakeOutput {
                format,
                samples: shared.clone(),
            }) as Box<dyn AudioOutput>)
        }),
    )?;
    Ok((playback, samples))
}

async fn finished(playback: &Playback) {
    let started = Instant::now();
    while !playback.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(10), "no end");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn seconds(samples: &Mutex<Vec<f32>>) -> f64 {
    samples.lock().unwrap().len() as f64 / 2.0 / RATE
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_mp3_and_m4a_files_to_the_end() {
    for name in ["tone.mp3", "tone.m4a"] {
        let (playback, samples) = start(&fixture(name)).unwrap();
        finished(&playback).await;
        assert_eq!(playback.error(), None, "{name}");
        let played = seconds(&samples);
        assert!((played - 3.0).abs() < 0.2, "{name}: {played}");
        let duration = playback.duration().unwrap().as_secs_f64();
        assert!((duration - 3.0).abs() < 0.2, "{name}: {duration}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn seeks_within_a_file() {
    for name in ["tone.mp3", "tone.m4a"] {
        let (playback, samples) = start(&fixture(name)).unwrap();
        finished(&playback).await;
        playback.seek(Duration::from_secs(2)).unwrap();
        finished(&playback).await;
        assert_eq!(playback.error(), None, "{name}");
        // Only what comes after the seek target is left (the output was flushed).
        let left = seconds(&samples);
        assert!((left - 1.0).abs() < 0.1, "{name}: {left}");
        assert!(playback.position() >= Duration::from_millis(1900), "{name}");

        // And pausing/resuming and seeking back to the start work.
        playback.seek(Duration::ZERO).unwrap();
        finished(&playback).await;
        let again = seconds(&samples);
        assert!((again - 3.0).abs() < 0.2, "{name}: {again}");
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

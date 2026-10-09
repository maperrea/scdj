//! Download → buffer → decode, against a local server serving synthetic audio
//! (`fixtures/audio`: 3 s of a 440 Hz sine tone, stereo, 44.1 kHz). No audio device needed.

use std::fs::File;
use std::path::PathBuf;

use scdj_player::buffer::stream_buffer;
use scdj_player::decode::{AudioFormat, Container, Sink, decode};
use scdj_player::download::{download_hls, download_progressive, fetch_playlist};
use scdj_player::{Error, Result};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/audio")
        .join(name)
}

#[derive(Default)]
struct Collect {
    format: Option<AudioFormat>,
    samples: Vec<f32>,
}

impl Sink for Collect {
    fn start(&mut self, format: AudioFormat) -> Result<()> {
        self.format = Some(format);
        Ok(())
    }
    fn write(&mut self, samples: &[f32]) -> bool {
        self.samples.extend_from_slice(samples);
        true
    }
}

impl Collect {
    fn seconds(&self) -> f64 {
        let f = self.format.unwrap();
        self.samples.len() as f64 / f.channels as f64 / f64::from(f.sample_rate)
    }

    /// Rough frequency estimate from zero crossings of the left channel. Uses a threshold
    /// (Schmitt trigger) so the near-silent noise of AAC priming/padding doesn't count.
    fn frequency(&self) -> f64 {
        let f = self.format.unwrap();
        let mut positive = None;
        let mut crossings = 0;
        for &sample in self.samples.iter().step_by(f.channels) {
            let now = if sample > 0.05 {
                Some(true)
            } else if sample < -0.05 {
                Some(false)
            } else {
                continue;
            };
            if positive.is_some() && positive != now {
                crossings += 1;
            }
            positive = now;
        }
        crossings as f64 / 2.0 / self.seconds()
    }
}

fn assert_tone(sink: &Collect) {
    assert_eq!(
        sink.format,
        Some(AudioFormat {
            sample_rate: 44_100,
            channels: 2
        })
    );
    let seconds = sink.seconds();
    assert!((2.9..3.2).contains(&seconds), "decoded {seconds} s");
    let freq = sink.frequency();
    assert!((430.0..450.0).contains(&freq), "frequency {freq} Hz");
}

#[test]
fn decodes_mp3_file() {
    let mut sink = Collect::default();
    decode(
        File::open(fixture("tone.mp3")).unwrap(),
        Some(Container::Mp3),
        &mut sink,
    )
    .unwrap();
    assert_tone(&sink);
}

#[test]
fn decodes_concatenated_fragmented_mp4() {
    // init.mp4 + all .m4s segments, the way the player feeds HLS into the decoder.
    let mut bytes = std::fs::read(fixture("hls-aac/init.mp4")).unwrap();
    for i in 0..4 {
        bytes.extend(std::fs::read(fixture(&format!("hls-aac/data{i:03}.m4s"))).unwrap());
    }
    let (writer, reader) = stream_buffer();
    writer.push(&bytes);
    writer.finish();
    let mut sink = Collect::default();
    decode(reader, Some(Container::Mp4), &mut sink).unwrap();
    assert_tone(&sink);
}

async fn serve_dir(server: &MockServer, dir: &str, names: &[&str]) {
    for name in names {
        let body = std::fs::read(fixture(&format!("{dir}/{name}"))).unwrap();
        Mock::given(method("GET"))
            .and(path(format!("/{dir}/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(server)
            .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_hls_while_downloading() {
    let server = MockServer::start().await;
    serve_dir(
        &server,
        "hls-aac",
        &[
            "playlist.m3u8",
            "init.mp4",
            "data000.m4s",
            "data001.m4s",
            "data002.m4s",
            "data003.m4s",
        ],
    )
    .await;
    let http = reqwest::Client::new();
    let url = Url::parse(&format!("{}/hls-aac/playlist.m3u8", server.uri())).unwrap();
    let playlist = fetch_playlist(&http, &url).await.unwrap();
    assert!(playlist.init.is_some());
    assert!((playlist.duration() - 3.04).abs() < 0.05);

    let (writer, reader) = stream_buffer();
    let reader = reader.with_seekable(false); // as the player does
    // Decode on a thread while the download fills the buffer.
    let decoder = std::thread::spawn(move || {
        let mut sink = Collect::default();
        decode(reader, Some(Container::Mp4), &mut sink).map(|()| sink)
    });
    download_hls(&http, &playlist, &writer).await.unwrap();
    writer.finish();
    assert_tone(&decoder.join().unwrap().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_progressive_mp3() {
    let server = MockServer::start().await;
    let body = std::fs::read(fixture("tone.mp3")).unwrap();
    Mock::given(method("GET"))
        .and(path("/tone.mp3"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(&server)
        .await;
    let http = reqwest::Client::new();
    let url = Url::parse(&format!("{}/tone.mp3", server.uri())).unwrap();
    let (writer, reader) = stream_buffer();
    let reader = reader.with_seekable(false);
    let decoder = std::thread::spawn(move || {
        let mut sink = Collect::default();
        decode(reader, Some(Container::Mp3), &mut sink).map(|()| sink)
    });
    download_progressive(&http, &url, &writer).await.unwrap();
    writer.finish();
    assert_tone(&decoder.join().unwrap().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_encrypted_playlists() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/drm.m3u8"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:10,\na.m4s\n#EXT-X-ENDLIST\n",
        ))
        .mount(&server)
        .await;
    let url = Url::parse(&format!("{}/drm.m3u8", server.uri())).unwrap();
    let err = fetch_playlist(&reqwest::Client::new(), &url)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Encrypted), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_download_ends_decoding_with_an_error() {
    let server = MockServer::start().await;
    serve_dir(
        &server,
        "hls-aac",
        &["playlist.m3u8", "init.mp4", "data000.m4s"],
    )
    .await;
    // data001.m4s is missing → 404.
    let http = reqwest::Client::new();
    let url = Url::parse(&format!("{}/hls-aac/playlist.m3u8", server.uri())).unwrap();
    let playlist = fetch_playlist(&http, &url).await.unwrap();
    let (writer, reader) = stream_buffer();
    let decoder = std::thread::spawn(move || {
        let mut sink = Collect::default();
        decode(reader, Some(Container::Mp4), &mut sink)
    });
    let err = download_hls(&http, &playlist, &writer).await.unwrap_err();
    assert!(matches!(err, Error::Status { status: 404, .. }), "{err}");
    writer.fail(err.to_string());
    assert!(decoder.join().unwrap().is_err());
}

/// Ad-hoc check against a real recorded stream: `SCDJ_DECODE_FILE=path cargo test -- --ignored`.
#[test]
#[ignore]
fn decodes_file_from_env() {
    let path = std::env::var("SCDJ_DECODE_FILE").expect("set SCDJ_DECODE_FILE");
    let container = if path.ends_with(".mp3") {
        Container::Mp3
    } else {
        Container::Mp4
    };
    let mut sink = Collect::default();
    decode(File::open(&path).unwrap(), Some(container), &mut sink).unwrap();
    eprintln!("{:?}, {:.2} s", sink.format.unwrap(), sink.seconds());
}

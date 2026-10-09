//! Decoding with symphonia: AAC in (fragmented) MP4, and MP3.

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use tracing::warn;

use crate::error::{Error, Result};

/// Container format, used as a hint for probing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// MP4, including fragmented MP4 (HLS with `init.mp4` + `.m4s` segments).
    Mp4,
    Mp3,
}

impl Container {
    fn extension(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mp3 => "mp3",
        }
    }
}

/// Format of the decoded audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: usize,
}

/// Receives decoded audio.
pub trait Sink {
    /// Called once, before the first samples.
    fn start(&mut self, format: AudioFormat) -> Result<()>;
    /// Interleaved `f32` samples. Return `false` to stop decoding.
    fn write(&mut self, samples: &[f32]) -> bool;
}

/// Decodes `source` to the end, feeding `sink`. Corrupt packets are skipped.
pub fn decode<S: MediaSource + 'static>(
    source: S,
    container: Option<Container>,
    sink: &mut impl Sink,
) -> Result<()> {
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    if let Some(container) = container {
        hint.with_extension(container.extension());
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(map_error)?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Error::NoAudioTrack)?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(Error::NoAudioTrack)?
        .clone();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())?;

    let mut started = false;
    let mut samples: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // Some readers report the end of the stream as an unexpected EOF.
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(e) => return Err(map_error(e)),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buffer) => {
                if !started {
                    let spec = buffer.spec();
                    sink.start(AudioFormat {
                        sample_rate: spec.rate(),
                        channels: spec.channels().count(),
                    })?;
                    started = true;
                }
                buffer.copy_to_vec_interleaved(&mut samples);
                if !sink.write(&samples) {
                    return Err(Error::Stopped);
                }
            }
            Err(SymphoniaError::DecodeError(message)) => {
                warn!(message, "skipping a corrupt packet");
            }
            Err(e) => return Err(map_error(e)),
        }
    }
    if !started {
        return Err(Error::NoAudioTrack);
    }
    Ok(())
}

/// A cancelled buffer shows up as an interrupted read: that's a stop, not a failure.
fn map_error(error: SymphoniaError) -> Error {
    match error {
        SymphoniaError::IoError(e) if e.kind() == std::io::ErrorKind::Interrupted => Error::Stopped,
        other => Error::Decode(other),
    }
}

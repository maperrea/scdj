//! Choosing a track's audio stream.
//!
//! Each track lists several *transcodings* (format × protocol). As of Phase 0 (Oct 2026)
//! SoundCloud offers:
//! - `aac_160k` / `aac_96k` over HLS: fragmented MP4 (`init.mp4` + ~10 s `.m4s` segments)
//! - `mp3_*` (128 kbps) as one progressive file and over HLS (plain `.mp3` segments)
//! - `abr_sq`: an adaptive master playlist (not used)
//! - for signed-in accounts also `hq` transcodings (`aac_256k`, `aac_1_0`, `abr_hq`; the
//!   Go+ tier)
//! - on some tracks, AAC only as `cbc-encrypted-hls` / `ctr-encrypted-hls`: DRM-protected,
//!   never used. Those tracks still list plain MP3 (and `hq` AAC) streams that answer 404.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::models::{Track, Transcoding};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamProtocol {
    Hls,
    Progressive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamCodec {
    /// AAC-LC in (fragmented) MP4.
    Aac,
    Mp3,
}

/// A transcoding ScDJ can play.
#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    pub transcoding: &'a Transcoding,
    pub protocol: StreamProtocol,
    pub codec: StreamCodec,
    /// kbps, from the preset name (e.g. `aac_160k`), if present.
    pub bitrate: Option<u32>,
}

/// A resolved, short-lived stream URL.
#[derive(Debug, Clone, Serialize)]
pub struct StreamInfo {
    pub url: String,
    pub protocol: StreamProtocol,
    pub codec: StreamCodec,
    pub preset: String,
    pub bitrate: Option<u32>,
    /// Only a 30-second preview (e.g. SoundCloud Go+ content).
    pub snipped: bool,
    /// Unix time when the URL stops working, if the URL says.
    pub expires_at: Option<u64>,
}

impl StreamInfo {
    pub fn expiry(&self) -> Option<SystemTime> {
        self.expires_at
            .map(|secs| UNIX_EPOCH + Duration::from_secs(secs))
    }

    /// e.g. "AAC 160 kbps, HLS".
    pub fn describe(&self) -> String {
        let codec = match self.codec {
            StreamCodec::Aac => "AAC",
            StreamCodec::Mp3 => "MP3",
        };
        let bitrate = self
            .bitrate
            .map(|b| format!(" {b} kbps"))
            .unwrap_or_default();
        let protocol = match self.protocol {
            StreamProtocol::Hls => "HLS",
            StreamProtocol::Progressive => "progressive",
        };
        format!("{codec}{bitrate}, {protocol}")
    }

    /// Whether `renewed` serves the same audio data under a new URL, so that data from
    /// both can be mixed.
    pub fn same_stream(&self, renewed: &StreamInfo) -> bool {
        self.codec == renewed.codec
            && self.protocol == renewed.protocol
            && self.preset == renewed.preset
            && self.snipped == renewed.snipped
    }
}

/// The track's playable transcodings, best first. Encrypted (DRM) transcodings and
/// adaptive master playlists are never included.
pub fn playable_transcodings(track: &Track) -> Vec<Candidate<'_>> {
    let Some(media) = &track.media else {
        return Vec::new();
    };
    let mut candidates: Vec<Candidate<'_>> = media
        .transcodings
        .iter()
        .filter_map(|transcoding| {
            let format = transcoding.format.as_ref()?;
            let protocol = protocol_of(transcoding)?;
            let mime = format.mime_type.as_deref()?;
            let base_type = mime.split(';').next().unwrap_or_default().trim();
            let codec = match base_type {
                "audio/mp4" if mime.contains("mp4a") => StreamCodec::Aac,
                "audio/mpeg" => StreamCodec::Mp3,
                _ => return None, // audio/mpegurl (adaptive master), anything unknown
            };
            Some(Candidate {
                transcoding,
                protocol,
                codec,
                bitrate: transcoding.preset.as_deref().and_then(preset_bitrate),
            })
        })
        .collect();
    candidates.sort_by_key(|c| {
        let rank = match (c.codec, c.protocol) {
            (StreamCodec::Aac, StreamProtocol::Hls) => 0,
            (StreamCodec::Aac, StreamProtocol::Progressive) => 1,
            (StreamCodec::Mp3, StreamProtocol::Progressive) => 2,
            (StreamCodec::Mp3, StreamProtocol::Hls) => 3,
        };
        (rank, std::cmp::Reverse(c.bitrate.unwrap_or(0)))
    });
    candidates
}

/// The protocol of a plain (unencrypted) transcoding; `None` for anything encrypted.
/// Like yt-dlp: a missing protocol means HLS if the URL says so, otherwise progressive.
fn protocol_of(transcoding: &Transcoding) -> Option<StreamProtocol> {
    let protocol = transcoding
        .format
        .as_ref()
        .and_then(|f| f.protocol.as_deref());
    if protocol.is_some_and(|p| p.contains("encrypted"))
        || transcoding.url.contains("/encrypted-hls")
    {
        return None; // cbc-/ctr-encrypted-hls (DRM) and AES-encrypted HLS
    }
    match protocol {
        Some("hls") => Some(StreamProtocol::Hls),
        Some("progressive") => Some(StreamProtocol::Progressive),
        None if transcoding.url.contains("/hls") => Some(StreamProtocol::Hls),
        None => Some(StreamProtocol::Progressive),
        Some(_) => None, // unknown
    }
}

/// Whether a stream is only a 30-second preview. Besides the `snipped` flag, previews
/// can be recognized from their URLs (as yt-dlp does).
pub fn is_preview(transcoding: &Transcoding, stream_url: &str) -> bool {
    transcoding.snipped == Some(true)
        || transcoding.url.contains("/preview/")
        || stream_url.contains("/preview/0/30/")
        || stream_url.contains("/playlist/0/30/")
}

/// True if the track lists any encrypted (DRM) transcodings, which ScDJ skips.
pub fn has_encrypted_transcodings(track: &Track) -> bool {
    track.media.as_ref().is_some_and(|media| {
        media.transcodings.iter().any(|t| {
            t.format
                .as_ref()
                .and_then(|f| f.protocol.as_deref())
                .is_some_and(|p| p.contains("encrypted"))
        })
    })
}

/// Whether the track is very likely only available DRM-protected, judged from its
/// transcodings alone (no request): standard-quality AAC is offered only encrypted.
/// Such tracks also list plain MP3 streams, but those answer 404 (seen on every track
/// with this pattern in a sample of 61 popular tracks, Oct 2026). For signed-in
/// accounts they can also list a plain high-quality AAC (`aac_1_0`, quality `hq`, the
/// Go+ tier), which answers 404 as well, so `hq` transcodings don't count. Only playing
/// it tells for sure ([`Error::NoPlayableStream`](crate::Error::NoPlayableStream)).
pub fn likely_drm_only(track: &Track) -> bool {
    has_encrypted_transcodings(track)
        && !playable_transcodings(track)
            .iter()
            .any(|c| c.codec == StreamCodec::Aac && c.transcoding.quality.as_deref() != Some("hq"))
}

/// `aac_160k` → 160. MP3 presets (`mp3_0_1`) carry no bitrate; SoundCloud serves 128 kbps.
fn preset_bitrate(preset: &str) -> Option<u32> {
    let digits = preset.rsplit('_').next()?.strip_suffix('k')?;
    digits.parse().ok()
}

/// The `expires` query parameter (Unix time) of a signed stream URL.
pub(crate) fn url_expiry(url: &str) -> Option<u64> {
    let url = url::Url::parse(url).ok()?;
    url.query_pairs()
        .find(|(key, _)| key == "expires" || key == "Expires")
        .and_then(|(_, value)| value.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Media, TranscodingFormat};

    fn tc(preset: &str, protocol: &str, mime: &str) -> Transcoding {
        Transcoding {
            url: format!("https://api/{preset}/{protocol}"),
            preset: Some(preset.into()),
            format: Some(TranscodingFormat {
                protocol: Some(protocol.into()),
                mime_type: Some(mime.into()),
            }),
            ..Default::default()
        }
    }

    fn track(transcodings: Vec<Transcoding>) -> Track {
        Track {
            media: Some(Media { transcodings }),
            ..Default::default()
        }
    }

    const AAC: &str = "audio/mp4; codecs=\"mp4a.40.2\"";

    #[test]
    fn prefers_aac_hls_by_bitrate_then_mp3_progressive() {
        let t = track(vec![
            tc("mp3_0_1", "hls", "audio/mpeg"),
            tc("abr_sq", "hls", "audio/mpegurl"),
            tc("aac_96k", "hls", AAC),
            tc("mp3_0_1", "progressive", "audio/mpeg"),
            tc("aac_160k", "hls", AAC),
        ]);
        let order: Vec<_> = playable_transcodings(&t)
            .iter()
            .map(|c| {
                format!(
                    "{}/{:?}",
                    c.transcoding.preset.as_deref().unwrap(),
                    c.protocol
                )
            })
            .collect();
        assert_eq!(
            order,
            [
                "aac_160k/Hls",
                "aac_96k/Hls",
                "mp3_0_1/Progressive",
                "mp3_0_1/Hls"
            ]
        );
    }

    #[test]
    fn never_picks_encrypted_streams() {
        let t = track(vec![
            tc("aac_160k", "cbc-encrypted-hls", AAC),
            tc("aac_160k", "ctr-encrypted-hls", AAC),
            tc("abr_sq", "ctr-encrypted-hls", "audio/mpegurl"),
            tc("mp3_1_0", "progressive", "audio/mpeg"),
        ]);
        let candidates = playable_transcodings(&t);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].codec, StreamCodec::Mp3);
        assert!(has_encrypted_transcodings(&t));
    }

    #[test]
    fn missing_protocol_is_inferred_from_the_url() {
        let mut hls = tc("aac_160k", "hls", AAC);
        hls.format.as_mut().unwrap().protocol = None;
        hls.url = "https://api/media/1/abc/stream/hls".into();
        let mut progressive = tc("mp3_0_1", "progressive", "audio/mpeg");
        progressive.format.as_mut().unwrap().protocol = None;
        let mut aes = tc("aac_160k", "hls", AAC);
        aes.url = "https://api/media/1/abc/stream/encrypted-hls".into();
        assert_eq!(protocol_of(&hls), Some(StreamProtocol::Hls));
        assert_eq!(protocol_of(&progressive), Some(StreamProtocol::Progressive));
        assert_eq!(protocol_of(&aes), None);
    }

    #[test]
    fn recognizes_previews() {
        let full = tc("aac_160k", "hls", AAC);
        assert!(!is_preview(&full, "https://cdn/aac_160k/playlist.m3u8"));
        assert!(is_preview(
            &full,
            "https://cdn/x/playlist/0/30/playlist.m3u8"
        ));
        let mut snipped = full.clone();
        snipped.snipped = Some(true);
        assert!(is_preview(&snipped, "https://cdn/aac_160k/playlist.m3u8"));
        let mut preview_url = full;
        preview_url.url = "https://api/media/1/abc/preview/hls".into();
        assert!(is_preview(&preview_url, "https://cdn/x.m3u8"));
    }

    #[test]
    fn recognizes_drm_only_tracks() {
        // Label content: AAC only encrypted, plain MP3 listed (but 404 in practice).
        let drm = track(vec![
            tc("aac_160k", "cbc-encrypted-hls", AAC),
            tc("aac_160k", "ctr-encrypted-hls", AAC),
            tc("mp3_1_0", "hls", "audio/mpeg"),
            tc("mp3_1_0", "progressive", "audio/mpeg"),
        ]);
        assert!(likely_drm_only(&drm));
        // The same seen by a signed-in account: plus a plain `hq` AAC (404 in practice).
        let mut hq = tc("aac_1_0", "hls", AAC);
        hq.quality = Some("hq".into());
        let mut signed_in = drm.clone();
        signed_in
            .media
            .as_mut()
            .unwrap()
            .transcodings
            .push(hq.clone());
        assert!(likely_drm_only(&signed_in));
        // Encrypted variants next to a plain AAC stream: playable.
        let both = track(vec![
            tc("aac_160k", "ctr-encrypted-hls", AAC),
            tc("aac_160k", "hls", AAC),
        ]);
        assert!(!likely_drm_only(&both));
        let mut both_signed_in = both.clone();
        both_signed_in.media.as_mut().unwrap().transcodings.push(hq);
        assert!(!likely_drm_only(&both_signed_in));
        // No encryption at all.
        let plain = track(vec![
            tc("aac_96k", "hls", AAC),
            tc("mp3_0_1", "progressive", "audio/mpeg"),
        ]);
        assert!(!likely_drm_only(&plain));
        assert!(!likely_drm_only(&Track::default()));
    }

    #[test]
    fn tracks_without_media_have_no_streams() {
        assert!(playable_transcodings(&Track::default()).is_empty());
    }

    #[test]
    fn parses_bitrate_and_expiry() {
        assert_eq!(preset_bitrate("aac_160k"), Some(160));
        assert_eq!(preset_bitrate("mp3_0_1"), None);
        assert_eq!(
            url_expiry("https://x/playlist.m3u8?expires=1791568178&Policy=abc"),
            Some(1_791_568_178)
        );
        assert_eq!(url_expiry("https://x/a.mp3?Policy=abc"), None);
    }
}

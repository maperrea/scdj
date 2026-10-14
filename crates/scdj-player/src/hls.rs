//! HLS media playlists (the `.m3u8` files SoundCloud's stream URLs point to).

use m3u8_rs::{KeyMethod, Playlist};
use url::Url;

use crate::error::{Error, Result};

/// A media playlist: an optional initialisation segment (fragmented MP4) followed by
/// media segments that are played in order.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaPlaylist {
    /// `#EXT-X-MAP` init segment (`init.mp4`) for fragmented MP4 streams.
    pub init: Option<Url>,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub url: Url,
    /// Seconds.
    pub duration: f64,
}

impl MediaPlaylist {
    /// Total duration in seconds.
    pub fn duration(&self) -> f64 {
        self.segments.iter().map(|s| s.duration).sum()
    }

    /// The segment that contains `time` (seconds) and its start time. Times past the end
    /// give the last segment.
    pub fn segment_at(&self, time: f64) -> (usize, f64) {
        let mut start = 0.0;
        for (i, segment) in self.segments.iter().enumerate() {
            let end = start + segment.duration;
            if time < end || i + 1 == self.segments.len() {
                return (i, start);
            }
            start = end;
        }
        (0, 0.0)
    }
}

/// Parses a media playlist, resolving relative URIs against `base` (the playlist URL).
/// Encrypted playlists are rejected: they are DRM-protected and must not be played.
pub fn parse_media_playlist(base: &Url, text: &[u8]) -> Result<MediaPlaylist> {
    let playlist = match m3u8_rs::parse_playlist_res(text) {
        Ok(Playlist::MediaPlaylist(playlist)) => playlist,
        Ok(Playlist::MasterPlaylist(_)) => {
            return Err(Error::Playlist(
                "got a master playlist, expected a media playlist".into(),
            ));
        }
        Err(e) => return Err(Error::Playlist(format!("cannot parse: {e}"))),
    };

    let resolve = |uri: &str| {
        base.join(uri)
            .map_err(|e| Error::Playlist(format!("invalid segment URI {uri:?}: {e}")))
    };
    let mut init = None;
    let mut segments = Vec::with_capacity(playlist.segments.len());
    for segment in &playlist.segments {
        if let Some(key) = &segment.key
            && key.method != KeyMethod::None
        {
            return Err(Error::Encrypted);
        }
        if let Some(map) = &segment.map {
            if init.is_some() {
                return Err(Error::Playlist(
                    "several init segments are not supported".into(),
                ));
            }
            init = Some(resolve(&map.uri)?);
        }
        segments.push(Segment {
            url: resolve(&segment.uri)?,
            duration: f64::from(segment.duration),
        });
    }
    if segments.is_empty() {
        return Err(Error::Playlist("no segments".into()));
    }
    Ok(MediaPlaylist { init, segments })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://cdn.example/track/aac_160k/playlist.m3u8?expires=1").unwrap()
    }

    #[test]
    fn parses_fragmented_mp4_playlist() {
        let text = b"#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:0
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-MAP:URI=\"https://cdn.example/track/aac_160k/init.mp4?sig=a\"
#EXTINF:10.0078,
https://cdn.example/track/aac_160k/data000.m4s?sig=a
#EXTINF:0.70458,
data001.m4s?sig=b
#EXT-X-ENDLIST
";
        let playlist = parse_media_playlist(&base(), text).unwrap();
        assert_eq!(
            playlist.init.as_ref().unwrap().as_str(),
            "https://cdn.example/track/aac_160k/init.mp4?sig=a"
        );
        assert_eq!(playlist.segments.len(), 2);
        assert_eq!(
            playlist.segments[1].url.as_str(),
            "https://cdn.example/track/aac_160k/data001.m4s?sig=b"
        );
        assert!((playlist.duration() - 10.71238).abs() < 1e-3);
    }

    #[test]
    fn finds_the_segment_at_a_time() {
        let segment = |duration| Segment {
            url: base(),
            duration,
        };
        let playlist = MediaPlaylist {
            init: None,
            segments: vec![segment(10.0), segment(10.0), segment(0.5)],
        };
        assert_eq!(playlist.segment_at(0.0), (0, 0.0));
        assert_eq!(playlist.segment_at(4.2), (0, 0.0));
        assert_eq!(playlist.segment_at(15.0), (1, 10.0));
        // A boundary belongs to the segment that starts there.
        assert_eq!(playlist.segment_at(10.0), (1, 10.0));
        assert_eq!(playlist.segment_at(20.2), (2, 20.0));
        assert_eq!(playlist.segment_at(99.0), (2, 20.0));
    }

    #[test]
    fn parses_plain_mp3_playlist() {
        let text = b"#EXTM3U
#EXT-X-TARGETDURATION:10
#EXTINF:1.985,
https://cdn.example/media/0/31762/x.128.mp3
#EXTINF:2.977,
https://cdn.example/media/31762/79053/x.128.mp3
#EXT-X-ENDLIST
";
        let playlist = parse_media_playlist(&base(), text).unwrap();
        assert_eq!(playlist.init, None);
        assert_eq!(playlist.segments.len(), 2);
    }

    #[test]
    fn rejects_encrypted_playlists() {
        let text = b"#EXTM3U
#EXT-X-TARGETDURATION:10
#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://key\"
#EXTINF:10.0,
data000.m4s
#EXT-X-ENDLIST
";
        assert!(matches!(
            parse_media_playlist(&base(), text),
            Err(Error::Encrypted)
        ));
    }

    #[test]
    fn rejects_master_and_garbage() {
        let master = b"#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=160000
aac_160k/playlist.m3u8
";
        assert!(parse_media_playlist(&base(), master).is_err());
        assert!(parse_media_playlist(&base(), b"not a playlist").is_err());
    }
}

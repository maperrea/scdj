//! HLS media playlists (the `.m3u8` files SoundCloud's stream URLs point to). Anything
//! that declares encryption is refused: such streams are DRM-protected.

use m3u8_rs::Playlist;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HlsError {
    #[error("the stream is encrypted (DRM-protected)")]
    Encrypted,
    #[error("unusable HLS playlist: {0}")]
    Invalid(String),
}

fn invalid(message: impl Into<String>) -> HlsError {
    HlsError::Invalid(message.into())
}

/// An optional initialisation segment (fragmented MP4) followed by media segments that
/// are played in order.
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
    /// Parses a playlist, resolving relative URIs against `base` (the playlist's URL).
    pub fn parse(base: &Url, text: &[u8]) -> Result<Self, HlsError> {
        check_tags(&String::from_utf8_lossy(text))?;
        let playlist = match m3u8_rs::parse_playlist_res(text) {
            Ok(Playlist::MediaPlaylist(playlist)) => playlist,
            Ok(Playlist::MasterPlaylist(_)) => return Err(invalid("it is a master playlist")),
            Err(e) => return Err(invalid(format!("cannot parse it: {e}"))),
        };
        let resolve = |uri: &str| {
            base.join(uri)
                .map_err(|e| invalid(format!("invalid segment URI: {e}")))
        };
        let mut init = None;
        let mut segments = Vec::with_capacity(playlist.segments.len());
        for segment in &playlist.segments {
            if let Some(map) = &segment.map {
                if map.byte_range.is_some() {
                    return Err(invalid("byte ranges are not supported"));
                }
                if init.is_some() {
                    return Err(invalid("several init segments are not supported"));
                }
                init = Some(resolve(&map.uri)?);
            }
            segments.push(Segment {
                url: resolve(&segment.uri)?,
                duration: f64::from(segment.duration),
            });
        }
        if segments.is_empty() {
            return Err(invalid("it has no segments"));
        }
        Ok(Self { init, segments })
    }

    /// The URLs of all parts in order: the init segment, if any, then the media segments.
    pub fn urls(&self) -> Vec<Url> {
        let segments = self.segments.iter().map(|s| &s.url);
        self.init.iter().chain(segments).cloned().collect()
    }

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

    /// Whether `other` is cut into the same parts, so parts of both fit together.
    pub fn same_parts(&self, other: &MediaPlaylist) -> bool {
        self.init.is_some() == other.init.is_some()
            && self.segments.len() == other.segments.len()
            && self
                .segments
                .iter()
                .zip(&other.segments)
                .all(|(a, b)| (a.duration - b.duration).abs() < 0.01)
    }
}

/// Refuses key declarations other than `METHOD=NONE`, and byte ranges. This looks at the
/// raw lines because the parser silently drops tags it can't read, which must count as
/// encrypted.
fn check_tags(text: &str) -> Result<(), HlsError> {
    for line in text.split(['\r', '\n']) {
        let (name, attributes) = line.split_once(':').unwrap_or((line, ""));
        let name = name.trim().to_ascii_uppercase();
        if !name.starts_with("#EXT") {
            continue;
        }
        if name.contains("KEY") && !is_method_none(attributes) {
            return Err(HlsError::Encrypted);
        }
        if name == "#EXT-X-BYTERANGE" {
            return Err(invalid("byte ranges are not supported"));
        }
    }
    Ok(())
}

fn is_method_none(attributes: &str) -> bool {
    let mut quoted = false;
    let mut methods = attributes
        .split(|c| {
            quoted ^= c == '"';
            c == ',' && !quoted
        })
        .filter_map(|attribute| attribute.trim().strip_prefix("METHOD="))
        .peekable();
    methods.peek().is_some() && methods.all(|method| method == "NONE")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://cdn.example/track/aac_160k/playlist.m3u8?expires=1").unwrap()
    }

    /// A one-segment playlist with `tag` before the init segment.
    fn with_tag(tag: &str) -> Result<MediaPlaylist, HlsError> {
        let text = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:10\n{tag}\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:10.0,\ndata000.m4s\n#EXT-X-ENDLIST\n"
        );
        MediaPlaylist::parse(&base(), text.as_bytes())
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
        let playlist = MediaPlaylist::parse(&base(), text).unwrap();
        let urls: Vec<String> = playlist.urls().iter().map(Url::to_string).collect();
        assert_eq!(
            urls,
            [
                "https://cdn.example/track/aac_160k/init.mp4?sig=a",
                "https://cdn.example/track/aac_160k/data000.m4s?sig=a",
                "https://cdn.example/track/aac_160k/data001.m4s?sig=b"
            ]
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
        assert_eq!(playlist.segment_at(4.2), (0, 0.0));
        // A boundary belongs to the segment that starts there.
        assert_eq!(playlist.segment_at(10.0), (1, 10.0));
        assert_eq!(playlist.segment_at(20.2), (2, 20.0));
        assert_eq!(playlist.segment_at(99.0), (2, 20.0));
    }

    #[test]
    fn refuses_every_key_but_method_none() {
        for tag in [
            "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\"",
            "#EXT-X-KEY:METHOD=AES-128,URI=\"https://k/key\"",
            "#EXT-X-KEY:METHOD=\"SAMPLE-AES\",URI=\"skd://k\"",
            "#EXT-X-KEY:URI=\"skd://k\"",
            "#EXT-X-KEY:URI=\"x,METHOD=NONE\"",
            "#EXT-X-KEY:METHOD=NONE,METHOD=AES-128",
            "#EXT-X-KEY:METHOD=\"NONE\"",
            "#EXT-X-KEY",
            "#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\"",
            "  #ext-x-key:METHOD=AES-128",
        ] {
            assert_eq!(with_tag(tag), Err(HlsError::Encrypted), "{tag}");
        }
        for tag in ["#EXT-X-KEY:METHOD=NONE", "# a keyboard set"] {
            assert!(with_tag(tag).is_ok(), "{tag}");
        }
    }

    #[test]
    fn refuses_what_it_does_not_support() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=160000\naac_160k/playlist.m3u8\n";
        let map_range = "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"100@0\"\n#EXTINF:10.0,\ndata000.m4s\n#EXT-X-ENDLIST\n";
        let empty = "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-ENDLIST\n";
        for text in [master, map_range, empty, "not a playlist"] {
            let result = MediaPlaylist::parse(&base(), text.as_bytes());
            assert!(matches!(result, Err(HlsError::Invalid(_))), "{text}");
        }
        assert!(matches!(
            with_tag("#EXT-X-BYTERANGE:100@0"),
            Err(HlsError::Invalid(_))
        ));
    }
}

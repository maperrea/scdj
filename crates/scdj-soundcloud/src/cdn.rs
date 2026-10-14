//! What the artwork and waveform caches share: only HTTPS files on SoundCloud's CDN
//! (`*.sndcdn.com`) are fetched, so a cache can't be used to fetch anything else.

use url::Url;

/// An HTTPS URL on SoundCloud's CDN (in tests also the local mock server).
pub(crate) fn on_cdn(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    (url.scheme() == "https" && host.ends_with(".sndcdn.com"))
        || (cfg!(test) && host == "127.0.0.1")
}

/// The cache file's name for a CDN URL (its path segments joined with `_`), and the
/// extension, which must be one of `extensions`. `None` for anything else: other hosts,
/// unsafe path segments, other file types.
pub(crate) fn file_name(url: &str, extensions: &[&'static str]) -> Option<(String, &'static str)> {
    let parsed = Url::parse(url).ok()?;
    if !on_cdn(&parsed) {
        return None;
    }
    let segments: Vec<&str> = parsed.path_segments()?.collect();
    let safe = |s: &&str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if segments.is_empty() || !segments.iter().all(safe) {
        return None;
    }
    let name = segments.join("_");
    let ext = name.rsplit_once('.').map(|(_, ext)| ext)?;
    let ext = extensions.iter().copied().find(|e| *e == ext)?;
    Some((name, ext))
}

//! The data inside a results page: a JSON object assigned to `ytInitialData` in a script.

use serde_json::{Deserializer, Value};

use crate::{Error, Result, YtChannel, YtPlaylist, YtVideo};

pub(crate) fn initial_data(html: &str) -> Result<Value> {
    let (_, json) = html
        .split_once("var ytInitialData = ")
        .ok_or(Error::Layout)?;
    // The rest of the page follows the object, so only the first value is read.
    Deserializer::from_str(json)
        .into_iter()
        .next()
        .and_then(|value| value.ok())
        .ok_or(Error::Layout)
}

/// The results that `parse` recognizes; ads and other entries are left out.
pub(crate) fn results<T>(data: &Value, parse: fn(&Value) -> Option<T>) -> Result<Vec<T>> {
    let sections = data
        .pointer(
            "/contents/twoColumnSearchResultsRenderer/primaryContents/sectionListRenderer/contents",
        )
        .and_then(Value::as_array)
        .ok_or(Error::Layout)?;
    Ok(sections
        .iter()
        .filter_map(|section| section.pointer("/itemSectionRenderer/contents")?.as_array())
        .flatten()
        .filter_map(parse)
        .collect())
}

pub(crate) fn video(item: &Value) -> Option<YtVideo> {
    let video = item.get("videoRenderer")?;
    Some(YtVideo {
        id: text(video, "/videoId")?,
        title: text(video, "/title/runs/0/text")?,
        // The channels YouTube makes for artists are called "Artist - Topic".
        channel: text(video, "/ownerText/runs/0/text")
            .map(|name| name.trim_end_matches(" - Topic").to_string())
            .unwrap_or_default(),
        duration_ms: text(video, "/lengthText/simpleText").and_then(|t| duration_ms(&t)),
        thumbnail_url: image(video, "/thumbnail/thumbnails/0/url"),
    })
}

pub(crate) fn channel(item: &Value) -> Option<YtChannel> {
    let channel = item.get("channelRenderer")?;
    let id = text(channel, "/channelId")?;
    // `/@handle`, or `/channel/<id>` for channels without one.
    let path = text(
        channel,
        "/navigationEndpoint/browseEndpoint/canonicalBaseUrl",
    )
    .unwrap_or_else(|| format!("/channel/{id}"));
    Some(YtChannel {
        name: text(channel, "/title/simpleText")?,
        url: format!("https://www.youtube.com{path}"),
        // Despite its name, this field has the subscribers ("655K subscribers").
        subscribers: text(channel, "/videoCountText/simpleText").and_then(|t| count(&t)),
        avatar_url: image(channel, "/thumbnail/thumbnails/0/url"),
        id,
    })
}

pub(crate) fn playlist(item: &Value) -> Option<YtPlaylist> {
    let playlist = item.get("lockupViewModel")?;
    let about = playlist.pointer("/metadata/lockupMetadataViewModel")?;
    let cover = playlist
        .pointer("/contentImage/collectionThumbnailViewModel/primaryThumbnail/thumbnailViewModel");
    Some(YtPlaylist {
        id: text(playlist, "/contentId")?,
        title: text(about, "/title/content")?,
        channel: text(
            about,
            "/metadata/contentMetadataViewModel/metadataRows/0/metadataParts/0/text/content",
        ),
        // The badge on the cover: "54 videos".
        video_count: cover
            .and_then(|c| {
                text(
                    c,
                    "/overlays/0/thumbnailOverlayBadgeViewModel/thumbnailBadges/0/thumbnailBadgeViewModel/text",
                )
            })
            .and_then(|t| count(&t))
            .unwrap_or_default(),
        thumbnail_url: cover.and_then(|c| image(c, "/image/sources/0/url")),
    })
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    value.pointer(pointer)?.as_str().map(str::to_string)
}

/// An image URL; some come without the scheme (`//yt3.ggpht.com/…`).
fn image(value: &Value, pointer: &str) -> Option<String> {
    let url = text(value, pointer)?;
    Some(if url.starts_with("//") {
        format!("https:{url}")
    } else {
        url
    })
}

/// `3:45` or `1:02:45` in milliseconds.
fn duration_ms(text: &str) -> Option<u64> {
    let seconds = text.split(':').try_fold(0u64, |total, part| {
        Some(total * 60 + part.parse::<u64>().ok()?)
    })?;
    Some(seconds * 1000)
}

/// The number a text starts with: `1.59M subscribers`, `1,234 videos`.
fn count(text: &str) -> Option<u64> {
    let number = text.split_whitespace().next()?.replace(',', "");
    let (digits, factor) = match number.chars().last()? {
        'K' => (&number[..number.len() - 1], 1e3),
        'M' => (&number[..number.len() - 1], 1e6),
        'B' => (&number[..number.len() - 1], 1e9),
        _ => (number.as_str(), 1.0),
    };
    Some((digits.parse::<f64>().ok()? * factor).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_durations_and_counts() {
        assert_eq!(duration_ms("3:45"), Some(225_000));
        assert_eq!(duration_ms("1:02:45"), Some(3_765_000));
        assert_eq!(duration_ms("LIVE"), None);
        for (text, expected) in [
            ("809 subscribers", Some(809)),
            ("655K subscribers", Some(655_000)),
            ("1.59M subscribers", Some(1_590_000)),
            ("1,234 videos", Some(1234)),
            ("No videos", None),
            ("", None),
        ] {
            assert_eq!(count(text), expected, "{text}");
        }
    }
}

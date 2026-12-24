//! soundcloud.com links as people type and paste them.

use url::Url;

use crate::error::{Error, Result};

/// A soundcloud.com link in `query`, with `https://` added if it was left out.
pub fn soundcloud_link(query: &str) -> Option<String> {
    let lower = query.to_ascii_lowercase();
    let bare = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let bare = bare
        .strip_prefix("www.")
        .or_else(|| bare.strip_prefix("m."))
        .unwrap_or(bare);
    if query.contains(char::is_whitespace) || !bare.starts_with("soundcloud.com/") {
        return None;
    }
    let path = &query[query.len() - bare.len() + "soundcloud.com".len()..];
    Some(format!("https://soundcloud.com{path}"))
}

/// Turns a profile URL or bare permalink into a canonical profile URL.
///
/// Accepts `forss`, `soundcloud.com/forss`, `https://soundcloud.com/forss/likes`, and
/// `https://m.soundcloud.com/forss`. Anything else on another host is rejected.
pub fn profile_url(web_base: &Url, input: &str) -> Result<String> {
    let input = input.trim().trim_end_matches('/');
    let invalid = || Error::InvalidProfile(input.to_string());
    let is_permalink = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };

    if is_permalink(input) {
        return Ok(web_base.join(input)?.to_string());
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&with_scheme).map_err(|_| invalid())?;
    let host = url.host_str().ok_or_else(invalid)?;
    let soundcloud_host = matches!(
        host,
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com"
    ) || web_base.host_str() == Some(host);
    if !soundcloud_host {
        return Err(invalid());
    }
    let permalink = url
        .path_segments()
        .and_then(|mut segments| segments.next())
        .filter(|s| is_permalink(s))
        .ok_or_else(invalid)?;
    Ok(web_base.join(permalink)?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web() -> Url {
        Url::parse("https://soundcloud.com/").unwrap()
    }

    #[test]
    fn profile_url_accepts_common_forms() {
        for input in [
            "forss",
            "soundcloud.com/forss",
            "https://soundcloud.com/forss",
            "https://soundcloud.com/forss/",
            "https://soundcloud.com/forss/likes",
            "https://m.soundcloud.com/forss",
            "  https://www.soundcloud.com/forss?ref=x  ",
        ] {
            assert_eq!(
                profile_url(&web(), input).unwrap(),
                "https://soundcloud.com/forss",
                "{input}"
            );
        }
    }

    #[test]
    fn profile_url_rejects_other_input() {
        for input in [
            "",
            "https://example.com/forss",
            "https://soundcloud.com/",
            "not a url!",
        ] {
            assert!(profile_url(&web(), input).is_err(), "{input}");
        }
    }

    #[test]
    fn recognizes_soundcloud_links() {
        for (input, expected) in [
            (
                "https://soundcloud.com/forss/flickermood",
                "https://soundcloud.com/forss/flickermood",
            ),
            ("soundcloud.com/forss", "https://soundcloud.com/forss"),
            (
                "http://www.soundcloud.com/a/sets/b?si=1",
                "https://soundcloud.com/a/sets/b?si=1",
            ),
            (
                "https://m.soundcloud.com/Forss",
                "https://soundcloud.com/Forss",
            ),
        ] {
            assert_eq!(soundcloud_link(input).as_deref(), Some(expected), "{input}");
        }
        for input in [
            "hard techno",
            "forss",
            "soundcloud",
            "https://example.com/soundcloud.com/x",
        ] {
            assert_eq!(soundcloud_link(input), None, "{input}");
        }
    }
}

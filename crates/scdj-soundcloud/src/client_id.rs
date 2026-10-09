//! Discovery of the public `client_id` that soundcloud.com's own web app uses.
//!
//! The id is embedded in one of the JavaScript bundles referenced by the home page
//! (`<script crossorigin src="https://a-v2.sndcdn.com/assets/NN-hash.js">`), as
//! `client_id:"<32 alphanumeric chars>"`. SoundCloud rotates it from time to time,
//! so callers cache it and re-discover it when the API answers 401/403.

use std::sync::LazyLock;

use regex::Regex;

static SCRIPT_SRC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<script\b[^>]*\bsrc="([^"]+\.js)""#).unwrap());

static CLIENT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"client_id\s*:\s*"([0-9A-Za-z]{32})""#).unwrap());

/// All script URLs referenced by an HTML page, in document order.
pub fn script_urls(html: &str) -> Vec<String> {
    SCRIPT_SRC
        .captures_iter(html)
        .map(|c| c[1].to_string())
        .collect()
}

/// The first `client_id:"..."` found in a JavaScript bundle.
pub fn find_client_id(js: &str) -> Option<String> {
    CLIENT_ID.captures(js).map(|c| c[1].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_scripts_with_any_attribute_order() {
        let html = r#"
            <script src="https://dwt.soundcloud.com/tags.js" async></script>
            <script crossorigin src="https://a-v2.sndcdn.com/assets/59-ac0a49ce.js"></script>
            <script src="https://a-v2.sndcdn.com/assets/18-cee77f48.js" crossorigin></script>
            <script>inline()</script>
        "#;
        assert_eq!(
            script_urls(html),
            vec![
                "https://dwt.soundcloud.com/tags.js",
                "https://a-v2.sndcdn.com/assets/59-ac0a49ce.js",
                "https://a-v2.sndcdn.com/assets/18-cee77f48.js",
            ]
        );
    }

    #[test]
    fn extracts_client_id_from_bundle() {
        let js = r#"{errorsUrl:"https://web-errors.soundcloud.com",client_application_id:46941,client_id:"IysGhRTI7AdLDwRrKw5hy3UqwhvyW3Vw",client_is_expiring:!1}"#;
        assert_eq!(
            find_client_id(js).as_deref(),
            Some("IysGhRTI7AdLDwRrKw5hy3UqwhvyW3Vw")
        );
    }

    #[test]
    fn ignores_ids_of_the_wrong_length() {
        assert_eq!(find_client_id(r#"client_id:"tooshort""#), None);
        assert_eq!(find_client_id("no id here"), None);
    }
}

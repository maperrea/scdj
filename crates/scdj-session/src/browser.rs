//! Finds the SoundCloud login of a browser the user is already signed in with.
//!
//! Only the `oauth_token` cookie of soundcloud.com is read; nothing else from the
//! browser profile is touched. Supports Firefox and Firefox-based browsers (native and
//! Flatpak), whose cookie databases are plain SQLite. Chromium-based browsers encrypt
//! their cookies with a key from the system keychain and are not supported yet.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use tracing::debug;

use crate::{Result, SessionToken};

/// Firefox-family profile roots, relative to the home directory.
const FIREFOX_ROOTS: &[(&str, &str)] = &[
    ("Firefox", ".config/mozilla/firefox"),
    ("Firefox", ".mozilla/firefox"),
    (
        "Firefox (Flatpak)",
        ".var/app/org.mozilla.firefox/config/mozilla/firefox",
    ),
    (
        "Firefox (Flatpak)",
        ".var/app/org.mozilla.firefox/.mozilla/firefox",
    ),
    ("LibreWolf", ".librewolf"),
    ("LibreWolf", ".config/librewolf/librewolf"),
    (
        "LibreWolf (Flatpak)",
        ".var/app/io.gitlab.librewolf-community/.librewolf",
    ),
    ("Waterfox", ".waterfox"),
    (
        "Waterfox (Flatpak)",
        ".var/app/net.waterfox.waterfox/.waterfox",
    ),
    ("Floorp", ".floorp"),
    ("Zen", ".zen"),
    ("Cachy Browser", ".cachy"),
];

/// A browser profile with a cookie database.
#[derive(Debug, Clone)]
pub struct BrowserProfile {
    pub browser: &'static str,
    /// Profile name, e.g. `default-release`.
    pub profile: String,
    pub cookies_db: PathBuf,
    /// When the cookie database last changed (≈ when the profile was last used).
    pub modified: Option<SystemTime>,
}

/// A SoundCloud login found in a browser profile.
#[derive(Debug, Clone)]
pub struct FoundSession {
    pub browser: &'static str,
    pub profile: String,
    pub token: SessionToken,
}

/// All Firefox-family profiles under `home` that have a cookie database,
/// most recently used first.
pub fn firefox_profiles(home: &Path) -> Vec<BrowserProfile> {
    let mut profiles = Vec::new();
    for (browser, root) in FIREFOX_ROOTS {
        let Ok(entries) = std::fs::read_dir(home.join(root)) else {
            continue;
        };
        for entry in entries.flatten() {
            let cookies_db = entry.path().join("cookies.sqlite");
            if !cookies_db.is_file() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            // Profile directories are named `<random>.<name>`.
            let profile = dir_name
                .split_once('.')
                .map(|(_, name)| name.to_string())
                .unwrap_or(dir_name);
            let modified = std::fs::metadata(&cookies_db)
                .and_then(|m| m.modified())
                .ok();
            profiles.push(BrowserProfile {
                browser,
                profile,
                cookies_db,
                modified,
            });
        }
    }
    profiles.sort_by_key(|p| std::cmp::Reverse(p.modified));
    profiles
}

/// SoundCloud logins found in all supported browsers, most recently used profile
/// first, without duplicate tokens. Unreadable profiles are skipped.
pub fn find_soundcloud_sessions(home: &Path) -> Vec<FoundSession> {
    let mut sessions: Vec<FoundSession> = Vec::new();
    for profile in firefox_profiles(home) {
        match read_firefox_token(&profile.cookies_db) {
            Ok(Some(token)) if !sessions.iter().any(|s| s.token == token) => {
                sessions.push(FoundSession {
                    browser: profile.browser,
                    profile: profile.profile,
                    token,
                });
            }
            Ok(_) => {}
            Err(e) => {
                debug!(db = %profile.cookies_db.display(), error = %e, "could not read cookies")
            }
        }
    }
    sessions
}

/// The soundcloud.com `oauth_token` cookie of a Firefox cookie database, if present
/// and not expired.
///
/// The database is copied (with its write-ahead log) to a temporary directory first,
/// because a running Firefox keeps it locked.
pub fn read_firefox_token(cookies_db: &Path) -> Result<Option<SessionToken>> {
    let tmp = tempfile::tempdir()?;
    let copy = tmp.path().join("cookies.sqlite");
    std::fs::copy(cookies_db, &copy)?;
    let wal = with_suffix(cookies_db, "-wal");
    if wal.is_file() {
        std::fs::copy(&wal, with_suffix(&copy, "-wal"))?;
    }

    let conn = Connection::open(&copy)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default();
    let mut statement = conn.prepare(
        "SELECT value, expiry FROM moz_cookies
         WHERE name = 'oauth_token'
           AND (host = 'soundcloud.com' OR host = '.soundcloud.com' OR host LIKE '%.soundcloud.com')
         ORDER BY lastAccessed DESC",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let value: String = row.get(0)?;
        let expiry: Option<i64> = row.get(1)?;
        if expiry.is_some_and(|e| expiry_secs(e) < now) {
            continue;
        }
        if let Some(token) = SessionToken::new(value) {
            return Ok(Some(token));
        }
    }
    Ok(None)
}

/// Firefox stored cookie expiry in seconds, newer versions in milliseconds.
fn expiry_secs(expiry: i64) -> i64 {
    if expiry > 100_000_000_000 {
        expiry / 1000
    } else {
        expiry
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Creates `<home>/<root>/<dir>/cookies.sqlite` with the given cookies
    /// (`name`, `value`, `host`, `expiry`, `lastAccessed`).
    fn make_profile(home: &Path, root: &str, dir: &str, cookies: &[(&str, &str, &str, i64, i64)]) {
        let profile = home.join(root).join(dir);
        std::fs::create_dir_all(&profile).unwrap();
        let conn = Connection::open(profile.join("cookies.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '',
             name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER,
             creationTime INTEGER, isSecure INTEGER, isHttpOnly INTEGER)",
        )
        .unwrap();
        for (name, value, host, expiry, last) in cookies {
            conn.execute(
                "INSERT INTO moz_cookies (name, value, host, path, expiry, lastAccessed) VALUES (?1, ?2, ?3, '/', ?4, ?5)",
                (name, value, host, expiry, last),
            )
            .unwrap();
        }
    }

    const FUTURE: i64 = 4_000_000_000; // year 2096, in seconds

    #[test]
    fn finds_soundcloud_token_and_ignores_other_cookies() {
        let home = tempfile::tempdir().unwrap();
        make_profile(
            home.path(),
            ".config/mozilla/firefox",
            "abcd1234.default-release",
            &[
                ("oauth_token", "not-this-one", ".example.com", FUTURE, 5),
                ("sc_anonymous_id", "anon", ".soundcloud.com", FUTURE, 5),
                ("oauth_token", "2-111-token", ".soundcloud.com", FUTURE, 3),
            ],
        );
        let sessions = find_soundcloud_sessions(home.path());
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].browser, "Firefox");
        assert_eq!(sessions[0].profile, "default-release");
        assert_eq!(sessions[0].token.expose(), "2-111-token");
    }

    #[test]
    fn skips_expired_tokens_in_seconds_and_milliseconds() {
        let home = tempfile::tempdir().unwrap();
        make_profile(
            home.path(),
            ".mozilla/firefox",
            "x.default",
            &[
                (
                    "oauth_token",
                    "expired-secs",
                    ".soundcloud.com",
                    1_000_000_000,
                    9,
                ),
                (
                    "oauth_token",
                    "expired-ms",
                    ".soundcloud.com",
                    1_000_000_000_000,
                    8,
                ),
                (
                    "oauth_token",
                    "valid-ms",
                    ".soundcloud.com",
                    FUTURE * 1000,
                    7,
                ),
            ],
        );
        let sessions = find_soundcloud_sessions(home.path());
        assert_eq!(sessions[0].token.expose(), "valid-ms");
    }

    #[test]
    fn prefers_most_recently_accessed_cookie() {
        let home = tempfile::tempdir().unwrap();
        make_profile(
            home.path(),
            ".mozilla/firefox",
            "x.default",
            &[
                ("oauth_token", "older", ".soundcloud.com", FUTURE, 1),
                ("oauth_token", "newer", "soundcloud.com", FUTURE, 2),
            ],
        );
        let token = read_firefox_token(
            &home
                .path()
                .join(".mozilla/firefox/x.default/cookies.sqlite"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(token.expose(), "newer");
    }

    #[test]
    fn finds_flatpak_and_forks_and_deduplicates() {
        let home = tempfile::tempdir().unwrap();
        let cookie = [("oauth_token", "same-token", ".soundcloud.com", FUTURE, 1)];
        make_profile(
            home.path(),
            ".var/app/org.mozilla.firefox/.mozilla/firefox",
            "a.default",
            &cookie,
        );
        make_profile(home.path(), ".librewolf", "b.default", &cookie);
        make_profile(
            home.path(),
            ".waterfox",
            "c.default",
            &[("oauth_token", "other-token", ".soundcloud.com", FUTURE, 1)],
        );
        assert_eq!(firefox_profiles(home.path()).len(), 3);
        let mut tokens: Vec<_> = find_soundcloud_sessions(home.path())
            .into_iter()
            .map(|s| s.token.expose().to_string())
            .collect();
        tokens.sort();
        assert_eq!(tokens, ["other-token", "same-token"]);
    }

    #[test]
    fn no_browsers_means_no_sessions() {
        let home = tempfile::tempdir().unwrap();
        assert!(find_soundcloud_sessions(home.path()).is_empty());
    }

    #[test]
    fn broken_databases_are_skipped() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".mozilla/firefox/x.default");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cookies.sqlite"), "not a database").unwrap();
        assert!(find_soundcloud_sessions(home.path()).is_empty());
    }
}

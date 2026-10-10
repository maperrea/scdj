//! Finding a working SoundCloud login: first in the user's browsers, otherwise by opening
//! soundcloud.com and waiting until the user has logged in there.
//!
//! Checking whether a session works (asking SoundCloud who it belongs to) is up to the
//! caller, so this crate doesn't depend on the API client.

use std::collections::HashSet;
use std::future::Future;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::SessionToken;
use crate::browser::{FoundSession, find_soundcloud_sessions};

pub const SIGNIN_URL: &str = "https://soundcloud.com/signin";

#[derive(Debug, Clone)]
pub struct LoginOptions {
    /// Open soundcloud.com in the browser if no working login is found.
    pub open_browser: bool,
    /// How long to wait for a login in the browser.
    pub timeout: Duration,
    /// How often to look for a new login while waiting.
    pub poll_interval: Duration,
}

impl Default for LoginOptions {
    fn default() -> Self {
        Self {
            open_browser: true,
            timeout: Duration::from_secs(300),
            poll_interval: Duration::from_secs(3),
        }
    }
}

/// What the login flow is doing, for progress messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginEvent {
    /// Looking at the browsers' cookies.
    Searching,
    /// No working login found; soundcloud.com was opened in the browser.
    BrowserOpened,
    /// No working login found and the browser could not be opened.
    BrowserOpenFailed(String),
}

#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    #[error(
        "no logged-in SoundCloud session found in a supported browser (Firefox and Firefox-based browsers)"
    )]
    NotFound,
    #[error(
        "timed out waiting for a SoundCloud login. Only Firefox and Firefox-based browsers are supported so far"
    )]
    TimedOut,
}

/// Finds the accounts logged in in the user's browsers, opening soundcloud.com and
/// waiting for a login if there is none.
///
/// `check` asks SoundCloud about a session and returns the account's id and data, or
/// `None` if the session doesn't work (expired, logged out). Accounts are returned
/// without duplicates, most recently used browser profile first.
pub async fn find_logged_in_accounts<T, F, Fut>(
    home: &Path,
    options: &LoginOptions,
    mut check: F,
    on_event: impl Fn(LoginEvent),
) -> Result<Vec<(FoundSession, T)>, LoginError>
where
    F: FnMut(SessionToken) -> Fut,
    Fut: Future<Output = Option<(u64, T)>>,
{
    on_event(LoginEvent::Searching);
    let found = find_soundcloud_sessions(home);
    let mut accounts = check_all(&found, &mut check).await;
    if !accounts.is_empty() {
        return Ok(accounts);
    }
    if !options.open_browser {
        return Err(LoginError::NotFound);
    }

    let mut known: HashSet<SessionToken> = found.into_iter().map(|s| s.token).collect();
    match open::that_detached(SIGNIN_URL) {
        Ok(()) => on_event(LoginEvent::BrowserOpened),
        Err(e) => on_event(LoginEvent::BrowserOpenFailed(e.to_string())),
    }
    let deadline = Instant::now() + options.timeout;
    while accounts.is_empty() {
        if Instant::now() >= deadline {
            return Err(LoginError::TimedOut);
        }
        tokio::time::sleep(options.poll_interval).await;
        let new: Vec<FoundSession> = find_soundcloud_sessions(home)
            .into_iter()
            .filter(|s| !known.contains(&s.token))
            .collect();
        if new.is_empty() {
            continue;
        }
        accounts = check_all(&new, &mut check).await;
        // Don't try rejected sessions again.
        known.extend(new.into_iter().map(|s| s.token));
    }
    Ok(accounts)
}

async fn check_all<T, F, Fut>(sessions: &[FoundSession], check: &mut F) -> Vec<(FoundSession, T)>
where
    F: FnMut(SessionToken) -> Fut,
    Fut: Future<Output = Option<(u64, T)>>,
{
    let mut accounts: Vec<(FoundSession, T)> = Vec::new();
    let mut ids = HashSet::new();
    for session in sessions {
        if let Some((id, account)) = check(session.token.clone()).await
            && ids.insert(id)
        {
            accounts.push((session.clone(), account));
        }
    }
    accounts
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn firefox_profile(home: &Path, dir: &str, token: &str) {
        let profile = home.join(".mozilla/firefox").join(dir);
        std::fs::create_dir_all(&profile).unwrap();
        let conn = Connection::open(profile.join("cookies.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, name TEXT, value TEXT, host TEXT,
             expiry INTEGER, lastAccessed INTEGER)",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO moz_cookies (name, value, host, expiry, lastAccessed)
             VALUES ('oauth_token', ?1, '.soundcloud.com', 4000000000, 1)",
            [token],
        )
        .unwrap();
    }

    fn no_browser() -> LoginOptions {
        LoginOptions {
            open_browser: false,
            ..LoginOptions::default()
        }
    }

    #[tokio::test]
    async fn returns_working_accounts_without_duplicates() {
        let home = tempfile::tempdir().unwrap();
        firefox_profile(home.path(), "a.default", "token-a");
        firefox_profile(home.path(), "b.default", "token-b-same-account");
        firefox_profile(home.path(), "c.default", "expired");
        let accounts = find_logged_in_accounts(
            home.path(),
            &no_browser(),
            |token| async move {
                match token.expose() {
                    "expired" => None,
                    _ => Some((42, "account 42")),
                }
            },
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].1, "account 42");
    }

    #[tokio::test]
    async fn reports_when_nothing_works_and_no_browser_may_open() {
        let home = tempfile::tempdir().unwrap();
        firefox_profile(home.path(), "a.default", "expired");
        let events = std::sync::Mutex::new(Vec::new());
        let result = find_logged_in_accounts(
            home.path(),
            &no_browser(),
            |_| async { None::<(u64, ())> },
            |e| events.lock().unwrap().push(e),
        )
        .await;
        assert!(matches!(result, Err(LoginError::NotFound)));
        assert_eq!(*events.lock().unwrap(), [LoginEvent::Searching]);
    }
}
